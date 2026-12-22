// SteaMidra - Steam game setup and manifest tool (SFF)
// Copyright (c) 2025-2026 Midrag (https://github.com/Midrags)
//
// This file is part of SteaMidra.
//
// SteaMidra is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// SteaMidra is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with SteaMidra.  If not, see <https://www.gnu.org/licenses/>.

//! Local store metadata cache.
//!
//! Port of `sff/game_list_fallback.py`: loads/caches `games.json` plus the
//! appid-to-name and DLC name maps, provides token/substring search, tag
//! search, browse/sort with the Steam top-sellers chart, and enrichment of
//! store result dicts. Network goes through [`HttpClient`]; ordering of the
//! caches is sorted by appid rather than JSON insertion order.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserializer;
use serde::de::{MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value, json};

use crate::http::{HttpClient, HttpRequest};

/// Upstream `games.json` URL.
pub const GAMES_JSON_URL: &str =
    "https://raw.githubusercontent.com/SteamTools-Team/GameList/refs/heads/main/games.json";

/// Name-only sources: `(filename, [urls])`.
pub const NAME_JSON_URLS: [(&str, &str); 2] = [
    (
        "games_appid.json",
        "https://raw.githubusercontent.com/jsnli/steamappidlist/refs/heads/master/data/games_appid.json",
    ),
    (
        "software_appid.json",
        "https://raw.githubusercontent.com/jsnli/steamappidlist/refs/heads/master/data/software_appid.json",
    ),
];

/// DLC name source: `(filename, [urls])`.
pub const DLC_JSON_URLS: [(&str, &str); 1] = [(
    "dlc_appid.json",
    "https://cdn.jsdelivr.net/gh/jsnli/steamappidlist@master/data/dlc_appid.json",
)];

/// Cache freshness window in seconds.
pub const CACHE_TTL: u64 = 86_400;

const NON_GAME_NAME_KEYWORDS: [&str; 6] = [
    "soundtrack",
    "art book",
    "artbook",
    "ost",
    "music pack",
    "digital artbook",
];

/// Options for [`StoreMetadata::browse_games`].
#[derive(Debug, Clone, Copy)]
pub struct BrowseOptions<'a> {
    /// Number of entries to skip.
    pub offset: usize,
    /// Page size.
    pub per_page: usize,
    /// Sort mode: `updated`, `popular`, `name_asc`, `name_desc`, `oldest`, `newest`.
    pub sort_by: &'a str,
    /// Exclude NSFW entries.
    pub block_nsfw: bool,
}

impl Default for BrowseOptions<'_> {
    fn default() -> Self {
        BrowseOptions {
            offset: 0,
            per_page: 20,
            sort_by: "updated",
            block_nsfw: false,
        }
    }
}

/// Counts per metadata map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MetadataCounts {
    /// Entries in `games.json`.
    pub games: usize,
    /// App/software name entries.
    pub names: usize,
    /// DLC name entries.
    pub dlc_names: usize,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn mtime_secs(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Normalises `games.json` (dict keyed by appid or list of objects) into a
/// map of appid -> entry, dropping non-object values.
pub fn normalize_games_data(data: &Value) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    match data {
        Value::Object(map) => {
            for (key, value) in map {
                if value.is_object() {
                    out.insert(key.clone(), value.clone());
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                if let Some(object) = item.as_object()
                    && let Some(appid) = object.get("appid")
                    && truthy(appid)
                {
                    out.insert(appid_key(appid), item.clone());
                }
            }
        }
        _ => {}
    }
    out
}

fn appid_key(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => value.to_string(),
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Object(map) => !map.is_empty(),
        Value::Array(items) => !items.is_empty(),
    }
}

/// Normalises appid -> name maps (dicts of strings/`{"name"}` objects or
/// lists of objects/pairs), keeping numeric keys with non-empty names.
pub fn normalize_name_data(data: &Value) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut push = |appid: &Value, name: Option<&Value>| {
        let key = appid_key(appid);
        let Some(name) = name.and_then(Value::as_str) else {
            return;
        };
        let digits = appid
            .as_str()
            .map(|text| !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit()))
            .unwrap_or_else(|| key.chars().all(|ch| ch.is_ascii_digit()));
        if digits && !name.is_empty() {
            out.insert(key, name.to_string());
        }
    };
    match data {
        Value::Object(map) => {
            for (appid, value) in map {
                let key = Value::String(appid.clone());
                match value {
                    Value::String(name) => push(&key, Some(&Value::String(name.clone()))),
                    Value::Object(object) => {
                        let name = object.get("name").cloned();
                        push(&key, name.as_ref());
                    }
                    _ => {}
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                match item {
                    Value::Object(object) => {
                        let Some(appid) = object
                            .get("appid")
                            .or_else(|| object.get("app_id"))
                            .or_else(|| object.get("id"))
                        else {
                            continue;
                        };
                        if !truthy(appid) {
                            continue;
                        }
                        let name = object.get("name");
                        push(appid, name);
                    }
                    Value::Array(pair) if pair.len() >= 2 => {
                        let appid = Value::String(appid_key(&pair[0]));
                        push(&appid, pair.get(1));
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    out
}

fn atomic_json_write(path: &Path, data: &Value) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut text = data.to_string();
    text.push('\n');
    let _ = std::fs::write(path, text);
}

/// Lowercase, strip non-alphanumerics into spaces, collapse whitespace.
pub fn normalize_text(text: &str) -> String {
    let mut chars = String::with_capacity(text.len());
    for ch in text.to_lowercase().chars() {
        if ch.is_alphanumeric() {
            chars.push(ch);
        } else {
            chars.push(' ');
        }
    }
    chars.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Tokenises `text` using [`normalize_text`].
pub fn normalized_tokens(text: &str) -> Vec<String> {
    normalize_text(text)
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + i64::from(m <= 2), m, d)
}

/// Parses an ISO-8601 UTC timestamp (`2021-06-01T12:30:00Z` or with an
/// explicit offset) into Unix seconds.
pub fn parse_iso_utc(text: &str) -> Option<i64> {
    let cleaned = text.trim();
    let (date_part, rest) = cleaned.split_once('T')?;
    let mut date_iter = date_part.split('-');
    let year: i64 = date_iter.next()?.parse().ok()?;
    let month: i64 = date_iter.next()?.parse().ok()?;
    let day: i64 = date_iter.next()?.parse().ok()?;
    let (time_part, offset_secs) = if let Some(stripped) = rest.strip_suffix('Z') {
        (stripped, 0)
    } else if let Some((time, offset)) = rest.rsplit_once(['+', '-']) {
        let base: i64 = parse_time_of_day(time)?;
        let sign = if rest[..time.len() + 1].ends_with('+') {
            1
        } else {
            -1
        };
        let mut offset_iter = offset.split(':');
        let hours: i64 = offset_iter.next()?.parse().ok()?;
        let minutes: i64 = offset_iter.next().unwrap_or("0").parse().ok()?;
        return Some(
            days_from_civil(year, month, day) * 86_400 + base
                - sign * (hours * 3600 + minutes * 60),
        );
    } else {
        (rest, 0)
    };
    Some(days_from_civil(year, month, day) * 86_400 + parse_time_of_day(time_part)? + offset_secs)
}

fn parse_time_of_day(text: &str) -> Option<i64> {
    let mut parts = text.split(':');
    let hours: i64 = parts.next()?.parse().ok()?;
    let minutes: i64 = parts.next()?.parse().ok()?;
    let seconds_raw = parts.next().unwrap_or("0");
    let seconds: i64 = seconds_raw.split('.').next().unwrap_or("0").parse().ok()?;
    Some(hours * 3600 + minutes * 60 + seconds)
}

/// Formats Unix seconds as `YYYY-MM-DDTHH:MM:SS+00:00` (Python
/// `datetime.isoformat()` with UTC).
pub fn format_iso_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hours = rem / 3600;
    let minutes = (rem % 3600) / 60;
    let seconds = rem % 60;
    format!("{year:04}-{month:02}-{day:02}T{hours:02}:{minutes:02}:{seconds:02}+00:00")
}

/// Compact in-memory game entry built from `games.json`.
#[derive(Debug, Clone, Default)]
struct GameRecord {
    app_id: String,
    name: String,
    kind: String,
    last_modified: f64,
    updated_date: String,
    header_image: String,
    drm: bool,
    tags: Vec<String>,
    nsfw: bool,
    dlc: BTreeMap<String, Value>,
    updated_ts: f64,
    is_game: bool,
}

impl GameRecord {
    fn from_value(app_id: &str, info: &Value) -> Option<GameRecord> {
        if !info.is_object() {
            return None;
        }
        let name = info
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let kind = info
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let last_modified = match info.get("last_modified") {
            Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
            Some(Value::String(text)) => text.trim().parse::<f64>().unwrap_or(0.0),
            _ => 0.0,
        };
        let updated_date = info
            .get("updated_date")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let header_image = info
            .get("header_image")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let drm = info.get("drm").is_some_and(truthy);
        let tags = info
            .get("tags")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let nsfw = info.get("nsfw").is_some_and(truthy);
        let dlc = match info.get("dlc") {
            Some(Value::Object(map)) => map
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
            _ => BTreeMap::new(),
        };
        let mut record = GameRecord {
            app_id: app_id.to_string(),
            name,
            kind,
            last_modified,
            updated_date,
            header_image,
            drm,
            tags,
            nsfw,
            dlc,
            updated_ts: 0.0,
            is_game: false,
        };
        record.refresh_derived();
        Some(record)
    }

    fn refresh_derived(&mut self) {
        self.updated_ts = if self.last_modified != 0.0 {
            self.last_modified
        } else {
            parse_iso_utc(&self.updated_date)
                .map(|secs| secs as f64)
                .unwrap_or(0.0)
        };
        let kind_lower = self.kind.to_lowercase();
        let allowed_kind = matches!(kind_lower.trim(), "game" | "demo" | "");
        let name_lower = self.name.to_lowercase();
        self.is_game = allowed_kind
            && !NON_GAME_NAME_KEYWORDS
                .iter()
                .any(|keyword| name_lower.contains(keyword));
    }

    fn merge_from(&mut self, other: &GameRecord) {
        if !other.name.is_empty() {
            self.name = other.name.clone();
        }
        if !other.kind.is_empty() {
            self.kind = other.kind.clone();
        }
        if other.last_modified != 0.0 {
            self.last_modified = other.last_modified;
        }
        if !other.updated_date.is_empty() {
            self.updated_date = other.updated_date.clone();
        }
        if !other.header_image.is_empty() {
            self.header_image = other.header_image.clone();
        }
        if other.drm {
            self.drm = true;
        }
        if !other.tags.is_empty() {
            self.tags = other.tags.clone();
        }
        if other.nsfw {
            self.nsfw = true;
        }
        if !other.dlc.is_empty() {
            self.dlc = other.dlc.clone();
        }
        self.refresh_derived();
    }

    fn app_id_value(&self) -> Value {
        self.app_id
            .parse::<i64>()
            .map(Value::from)
            .unwrap_or_else(|_| Value::String(self.app_id.clone()))
    }

    fn app_id_i64(&self) -> i64 {
        self.app_id.parse::<i64>().unwrap_or(0)
    }

    fn tags_value(&self) -> Value {
        Value::Array(
            self.tags
                .iter()
                .cloned()
                .map(Value::String)
                .collect::<Vec<_>>(),
        )
    }

    fn dlc_value(&self) -> Value {
        Value::Object(
            self.dlc
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        )
    }

    fn info_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("appid".to_string(), self.app_id_value());
        if !self.name.is_empty() {
            map.insert("name".to_string(), Value::String(self.name.clone()));
        }
        if !self.kind.is_empty() {
            map.insert("type".to_string(), Value::String(self.kind.clone()));
        }
        if self.last_modified != 0.0 {
            map.insert(
                "last_modified".to_string(),
                number_value(self.last_modified),
            );
        }
        if !self.updated_date.is_empty() {
            map.insert(
                "updated_date".to_string(),
                Value::String(self.updated_date.clone()),
            );
        }
        if !self.header_image.is_empty() {
            map.insert(
                "header_image".to_string(),
                Value::String(self.header_image.clone()),
            );
        }
        if self.drm {
            map.insert("drm".to_string(), Value::Bool(true));
        }
        if !self.tags.is_empty() {
            map.insert("tags".to_string(), self.tags_value());
        }
        if self.nsfw {
            map.insert("nsfw".to_string(), Value::Bool(true));
        }
        if !self.dlc.is_empty() {
            map.insert("dlc".to_string(), self.dlc_value());
        }
        Value::Object(map)
    }

    fn cache_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("appid".to_string(), self.app_id_value());
        if !self.name.is_empty() {
            map.insert("name".to_string(), Value::String(self.name.clone()));
        }
        if !self.kind.is_empty() {
            map.insert("type".to_string(), Value::String(self.kind.clone()));
        }
        if self.last_modified != 0.0 {
            map.insert(
                "last_modified".to_string(),
                number_value(self.last_modified),
            );
        }
        if !self.updated_date.is_empty() {
            map.insert(
                "updated_date".to_string(),
                Value::String(self.updated_date.clone()),
            );
        }
        if !self.header_image.is_empty() {
            map.insert(
                "header_image".to_string(),
                Value::String(self.header_image.clone()),
            );
        }
        if self.drm {
            map.insert("drm".to_string(), Value::Bool(true));
        }
        if !self.tags.is_empty() {
            map.insert("tags".to_string(), self.tags_value());
        }
        if self.nsfw {
            map.insert("nsfw".to_string(), Value::Bool(true));
        }
        if !self.dlc.is_empty() {
            map.insert("dlc".to_string(), self.dlc_value());
        }
        Value::Object(map)
    }

    fn search_value(&self) -> Value {
        json!({
            "app_id": self.app_id_i64(),
            "name": self.name,
            "drm": self.drm,
            "tags": self.tags_value(),
            "nsfw": self.nsfw,
            "header_image": self.header_image,
            "dlc": self.dlc_value(),
            "source": "games_json",
        })
    }

    fn tag_value(&self) -> Value {
        let name = if self.name.is_empty() {
            format!("App {}", self.app_id)
        } else {
            self.name.clone()
        };
        json!({
            "app_id": self.app_id_i64(),
            "name": name,
            "last_updated": self.updated_date,
            "status": "",
            "size": 0,
            "image_url": self.header_image,
            "drm": self.drm,
            "tags": self.tags_value(),
            "nsfw": self.nsfw,
            "dlc": self.dlc_value(),
            "source": "games_json",
        })
    }

    fn browse_value(&self) -> Value {
        let last_updated = if self.updated_ts > 0.0 {
            format_iso_utc(self.updated_ts as i64)
        } else {
            String::new()
        };
        json!({
            "app_id": self.app_id_i64(),
            "name": self.name,
            "last_updated": last_updated,
            "status": "",
            "size": 0,
            "image_url": self.header_image,
            "drm": self.drm,
            "tags": self.tags_value(),
            "nsfw": self.nsfw,
            "dlc": self.dlc_value(),
            "source": "games_json",
        })
    }
}

fn number_value(value: f64) -> Value {
    if value.fract() == 0.0 && value >= 0.0 && value <= i64::MAX as f64 {
        Value::from(value as i64)
    } else {
        Value::from(value)
    }
}

struct GamesArrayVisitor;

impl<'de> Visitor<'de> for GamesArrayVisitor {
    type Value = Vec<GameRecord>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON array of game entries")
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut records = Vec::new();
        while let Some(item) = seq.next_element::<Value>()? {
            let Some(object) = item.as_object() else {
                continue;
            };
            let Some(appid) = object.get("appid") else {
                continue;
            };
            if !truthy(appid) {
                continue;
            }
            let key = appid_key(appid);
            if let Some(record) = GameRecord::from_value(&key, &item) {
                records.push(record);
            }
        }
        Ok(records)
    }
}

struct NameMapVisitor;

impl<'de> Visitor<'de> for NameMapVisitor {
    type Value = BTreeMap<u64, String>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON object mapping app ids to names")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut out = BTreeMap::new();
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value::<Value>()?;
            let Ok(app_id) = key.parse::<u64>() else {
                continue;
            };
            let name = match value {
                Value::String(name) => Some(name),
                Value::Object(object) => object
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                _ => None,
            };
            if let Some(name) = name.filter(|name| !name.is_empty()) {
                out.insert(app_id, name);
            }
        }
        Ok(out)
    }
}

fn parse_name_map_text(text: &str) -> Option<BTreeMap<u64, String>> {
    let trimmed = text.trim_start();
    if trimmed.starts_with('{') {
        let mut deserializer = serde_json::Deserializer::from_str(text);
        let parsed = deserializer.deserialize_map(NameMapVisitor).ok()?;
        let _ = deserializer.end();
        Some(parsed)
    } else if trimmed.starts_with('[') {
        let data: Value = serde_json::from_str(text).ok()?;
        Some(
            normalize_name_data(&data)
                .into_iter()
                .filter_map(|(key, name)| key.parse::<u64>().ok().map(|id| (id, name)))
                .collect(),
        )
    } else {
        None
    }
}

fn parse_games_text(text: &str) -> Option<Vec<GameRecord>> {
    let trimmed = text.trim_start();
    if trimmed.starts_with('[') {
        let mut deserializer = serde_json::Deserializer::from_str(text);
        let mut records = deserializer.deserialize_seq(GamesArrayVisitor).ok()?;
        let _ = deserializer.end();
        records.sort_by(|left, right| left.app_id.cmp(&right.app_id));
        Some(records)
    } else if trimmed.starts_with('{') {
        let data: Value = serde_json::from_str(text).ok()?;
        let cleaned = normalize_games_data(&data);
        Some(
            cleaned
                .iter()
                .filter_map(|(app_id, info)| GameRecord::from_value(app_id, info))
                .collect(),
        )
    } else {
        None
    }
}

fn write_games_json(path: &Path, records: &[GameRecord]) {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    let Ok(mut file) = std::fs::File::create(&tmp) else {
        return;
    };
    let _ = file.write_all(b"[\n");
    for (index, record) in records.iter().enumerate() {
        if index > 0 {
            let _ = file.write_all(b",\n");
        }
        let _ = serde_json::to_writer(&mut file, &record.cache_value());
    }
    let _ = file.write_all(b"\n]\n");
    drop(file);
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::rename(&tmp, path);
    }
}

fn merge_records_into(map: &mut BTreeMap<String, GameRecord>, record: GameRecord) {
    match map.get_mut(&record.app_id) {
        Some(existing) => existing.merge_from(&record),
        None => {
            map.insert(record.app_id.clone(), record);
        }
    }
}

fn merge_preserving_rich(
    existing: Vec<GameRecord>,
    new: Vec<GameRecord>,
    cache_dir: &Path,
    bundled: Option<&Path>,
) -> Vec<GameRecord> {
    let mut merged: BTreeMap<String, GameRecord> = BTreeMap::new();
    let mut dirs: Vec<&Path> = Vec::new();
    if let Some(bundled_dir) = bundled {
        dirs.push(bundled_dir);
    }
    dirs.push(cache_dir);
    for dir in dirs {
        let path = dir.join("games.json");
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Some(records) = parse_games_text(&text)
        {
            for record in records {
                merge_records_into(&mut merged, record);
            }
        }
    }
    for record in existing {
        merge_records_into(&mut merged, record);
    }
    for record in new {
        merge_records_into(&mut merged, record);
    }
    merged.into_values().collect()
}

fn name_matches_tokens(name: &str, tokens: &[String]) -> bool {
    let normalized = normalize_text(name);
    tokens.iter().all(|token| {
        normalized
            .split_whitespace()
            .any(|word| word == token.as_str())
    })
}

/// Lazy metadata cache with compact game entries and TTL bookkeeping.
#[derive(Debug, Default)]
pub struct StoreMetadata {
    games: Vec<GameRecord>,
    games_cache_time: u64,
    name_cache: BTreeMap<u64, String>,
    dlc_name_cache: BTreeMap<u64, String>,
    name_cache_time: u64,
    name_mtime: u64,
    loaded: bool,
    popular_ranks: BTreeMap<String, usize>,
    popular_rank_time: u64,
}

/// Loads only the cached app/software name map without parsing `games.json`.
pub fn load_cached_name_map(cache_dir: &Path, bundled: Option<&Path>) -> BTreeMap<String, String> {
    let mut names = BTreeMap::new();
    let mut dirs = vec![cache_dir.to_path_buf()];
    if let Some(bundled_dir) = bundled {
        dirs.push(bundled_dir.to_path_buf());
    }
    for (fname, _) in NAME_JSON_URLS {
        for dir in &dirs {
            let path = dir.join(fname);
            if let Ok(text) = std::fs::read_to_string(&path)
                && let Ok(data) = serde_json::from_str::<Value>(&text)
            {
                names.extend(normalize_name_data(&data));
            }
        }
    }
    names
}

impl StoreMetadata {
    /// Creates an empty cache.
    pub fn new() -> StoreMetadata {
        StoreMetadata::default()
    }

    /// Number of entries in each map.
    pub fn metadata_counts(&self) -> MetadataCounts {
        MetadataCounts {
            games: self.games.len(),
            names: self.name_cache.len(),
            dlc_names: self.dlc_name_cache.len(),
        }
    }

    /// Whether `games.json` data is present.
    pub fn has_fallback_data(&self) -> bool {
        !self.games.is_empty()
    }

    fn record(&self, app_id: &str) -> Option<&GameRecord> {
        self.games
            .binary_search_by(|record| record.app_id.as_str().cmp(app_id))
            .ok()
            .map(|index| &self.games[index])
    }

    fn load_cached_games_json(&mut self, cache_dir: &Path, bundled: Option<&Path>) -> bool {
        let mut dirs = vec![cache_dir.to_path_buf()];
        if let Some(bundled_dir) = bundled {
            dirs.push(bundled_dir.to_path_buf());
        }
        for dir in dirs {
            let path = dir.join("games.json");
            if !path.exists() {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Some(records) = parse_games_text(&text) else {
                continue;
            };
            if records.is_empty() {
                continue;
            }
            self.games = records;
            self.games_cache_time = mtime_secs(&path);
            self.loaded = true;
            return true;
        }
        false
    }

    fn load_name_source(
        fname: &str,
        urls: &[&str],
        force: bool,
        cache_dir: &Path,
        bundled: Option<&Path>,
        http: &dyn HttpClient,
        now: u64,
    ) -> (BTreeMap<u64, String>, u64) {
        let path = cache_dir.join(fname);
        let mut cached = BTreeMap::new();
        let mut cached_mtime = 0;
        if path.exists()
            && let Ok(text) = std::fs::read_to_string(&path)
            && let Some(parsed) = parse_name_map_text(&text)
        {
            cached = parsed;
            cached_mtime = mtime_secs(&path);
        }
        if cached.is_empty()
            && let Some(bundled_dir) = bundled
        {
            let seed = bundled_dir.join(fname);
            if seed.exists()
                && let Ok(text) = std::fs::read_to_string(&seed)
                && let Some(parsed) = parse_name_map_text(&text)
            {
                cached = parsed;
                cached_mtime = mtime_secs(&seed);
            }
        }
        let should_refresh =
            force || cached.is_empty() || now.saturating_sub(cached_mtime) >= CACHE_TTL;
        if !should_refresh {
            return (cached, cached_mtime);
        }
        for url in urls {
            let request = HttpRequest::get(*url)
                .header("User-Agent", "SteaMidra/6.3.2")
                .timeout_ms(20_000);
            let Ok(response) = http.send(&request) else {
                continue;
            };
            if !response.is_success() {
                continue;
            }
            let Ok(text) = String::from_utf8(response.body) else {
                continue;
            };
            let Some(normalized) = parse_name_map_text(&text) else {
                continue;
            };
            if !normalized.is_empty() {
                let written = Value::Object(
                    normalized
                        .iter()
                        .map(|(key, value)| (key.to_string(), Value::String(value.clone())))
                        .collect(),
                );
                atomic_json_write(&path, &written);
                let mtime = if path.exists() {
                    mtime_secs(&path)
                } else {
                    now
                };
                return (normalized, mtime);
            }
        }
        (cached, cached_mtime)
    }

    fn load_name_cache(
        &mut self,
        http: &dyn HttpClient,
        cache_dir: &Path,
        bundled: Option<&Path>,
        now: u64,
        force: bool,
    ) {
        if !force
            && self.name_cache_time != 0
            && now.saturating_sub(self.name_cache_time) < CACHE_TTL
        {
            return;
        }
        self.name_cache.clear();
        self.dlc_name_cache.clear();
        let mut latest_mtime = 0;
        for (fname, url) in NAME_JSON_URLS {
            let (normalized, mtime) =
                Self::load_name_source(fname, &[url], force, cache_dir, bundled, http, now);
            self.name_cache.extend(normalized);
            latest_mtime = latest_mtime.max(mtime);
        }
        for (fname, url) in DLC_JSON_URLS {
            let (normalized, mtime) =
                Self::load_name_source(fname, &[url], force, cache_dir, bundled, http, now);
            self.dlc_name_cache.extend(normalized);
            latest_mtime = latest_mtime.max(mtime);
        }
        self.name_mtime = latest_mtime;
        self.name_cache_time = now;
    }

    fn load_games_json(
        &mut self,
        http: &dyn HttpClient,
        cache_dir: &Path,
        bundled: Option<&Path>,
        now: u64,
        force: bool,
    ) -> bool {
        if !force
            && self.games_cache_time != 0
            && now.saturating_sub(self.games_cache_time) < CACHE_TTL
        {
            return !self.games.is_empty();
        }
        if !force
            && self.games.is_empty()
            && self.load_cached_games_json(cache_dir, bundled)
            && now.saturating_sub(self.games_cache_time) < CACHE_TTL
        {
            return true;
        }
        let request = HttpRequest::get(GAMES_JSON_URL)
            .header("User-Agent", "SteaMidra/6.0.0")
            .timeout_ms(30_000);
        let fetched = http
            .send(&request)
            .ok()
            .filter(|response| response.is_success())
            .and_then(|response| String::from_utf8(response.body).ok())
            .and_then(|text| parse_games_text(&text));
        match fetched {
            Some(entries) if !entries.is_empty() => {
                let existing = std::mem::take(&mut self.games);
                let merged = merge_preserving_rich(existing, entries, cache_dir, bundled);
                self.games = merged;
                write_games_json(&cache_dir.join("games.json"), &self.games);
                self.games_cache_time = now;
                self.loaded = true;
                true
            }
            Some(_) => {
                self.games.clear();
                self.games_cache_time = now;
                self.loaded = true;
                false
            }
            None => {
                if self.load_cached_games_json(cache_dir, bundled) {
                    self.games_cache_time = now;
                    true
                } else {
                    self.games_cache_time = now;
                    false
                }
            }
        }
    }

    /// Loads everything from disk only (writable cache then bundled copy).
    /// Returns whether game metadata is present.
    pub fn load_cached(&mut self, cache_dir: &Path, bundled: Option<&Path>) -> bool {
        if !self.games.is_empty() {
            return true;
        }
        if self.load_cached_games_json(cache_dir, bundled) {
            self.loaded = true;
            self.games_cache_time = unix_now();
        }
        let mut names = BTreeMap::new();
        let mut dlc_names = BTreeMap::new();
        let mut dirs = vec![cache_dir.to_path_buf()];
        if let Some(bundled_dir) = bundled {
            dirs.push(bundled_dir.to_path_buf());
        }
        for (fname, _) in NAME_JSON_URLS {
            for dir in &dirs {
                let path = dir.join(fname);
                if let Ok(text) = std::fs::read_to_string(&path)
                    && let Some(parsed) = parse_name_map_text(&text)
                {
                    names.extend(parsed);
                }
            }
        }
        for (fname, _) in DLC_JSON_URLS {
            for dir in &dirs {
                let path = dir.join(fname);
                if let Ok(text) = std::fs::read_to_string(&path)
                    && let Some(parsed) = parse_name_map_text(&text)
                {
                    dlc_names.extend(parsed);
                }
            }
        }
        self.name_cache = names;
        self.dlc_name_cache = dlc_names;
        self.name_cache_time = unix_now();
        !self.games.is_empty()
    }

    /// Ensures metadata is loaded, refreshing over HTTP when missing or
    /// stale. Returns whether any data is available.
    pub fn ensure_loaded(
        &mut self,
        http: &dyn HttpClient,
        cache_dir: &Path,
        bundled: Option<&Path>,
        now: u64,
        force: bool,
    ) -> bool {
        self.load_games_json(http, cache_dir, bundled, now, force);
        self.load_name_cache(http, cache_dir, bundled, now, force);
        self.loaded || !self.name_cache.is_empty() || !self.dlc_name_cache.is_empty()
    }

    /// Compact metadata entry for an app id.
    pub fn game_info(&self, app_id: i64) -> Option<Value> {
        self.record(&app_id.to_string()).map(GameRecord::info_value)
    }

    /// Name from `games.json`, then the app/software name map.
    pub fn app_name(&self, app_id: &str) -> String {
        if let Some(name) = self
            .record(app_id)
            .map(|record| record.name.as_str())
            .filter(|name| !name.is_empty())
        {
            return name.to_string();
        }
        app_id
            .parse::<u64>()
            .ok()
            .and_then(|id| self.name_cache.get(&id).cloned())
            .unwrap_or_default()
    }

    /// DLC name lookup.
    pub fn dlc_name(&self, app_id: &str) -> String {
        app_id
            .parse::<u64>()
            .ok()
            .and_then(|id| self.dlc_name_cache.get(&id).cloned())
            .unwrap_or_default()
    }

    /// DRM field (defaults to `false`).
    pub fn game_drm(&self, app_id: i64) -> Value {
        Value::Bool(
            self.record(&app_id.to_string())
                .is_some_and(|record| record.drm),
        )
    }

    /// Tags list (defaults to empty).
    pub fn game_tags(&self, app_id: i64) -> Value {
        self.record(&app_id.to_string())
            .map(GameRecord::tags_value)
            .unwrap_or_else(|| json!([]))
    }

    /// NSFW flag.
    pub fn is_nsfw(&self, app_id: i64) -> bool {
        self.record(&app_id.to_string())
            .is_some_and(|record| record.nsfw)
    }

    /// Header image URL (defaults to empty).
    pub fn game_header(&self, app_id: i64) -> String {
        self.record(&app_id.to_string())
            .map(|record| record.header_image.clone())
            .unwrap_or_default()
    }

    /// DLC map (defaults to empty object).
    pub fn game_dlc(&self, app_id: i64) -> Map<String, Value> {
        self.record(&app_id.to_string())
            .map(|record| {
                record
                    .dlc
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Token search over the name-only map with substring fallback.
    pub fn search_name_fallback(&self, query: &str, limit: usize) -> Vec<Value> {
        if self.name_cache.is_empty() {
            return Vec::new();
        }
        let tokens = normalized_tokens(query);
        if tokens.is_empty() {
            return Vec::new();
        }
        let mut results = Vec::new();
        for (app_id, name) in &self.name_cache {
            if name.is_empty() {
                continue;
            }
            if name_matches_tokens(name, &tokens) {
                results.push(json!({
                    "app_id": *app_id as i64,
                    "name": name,
                }));
                if results.len() >= limit {
                    break;
                }
            }
        }
        if results.is_empty() {
            let query_lower = query.trim().to_lowercase();
            for (app_id, name) in &self.name_cache {
                if name.is_empty() {
                    continue;
                }
                if name.to_lowercase().contains(&query_lower) {
                    results.push(json!({
                        "app_id": *app_id as i64,
                        "name": name,
                    }));
                    if results.len() >= limit {
                        break;
                    }
                }
            }
        }
        results
    }

    /// Token search over `games.json` with substring fallback.
    pub fn search_games_json(&self, query: &str, limit: usize) -> Vec<Value> {
        if self.games.is_empty() {
            return Vec::new();
        }
        let tokens = normalized_tokens(query);
        if tokens.is_empty() {
            return Vec::new();
        }
        let mut results = Vec::new();
        for record in &self.games {
            if record.name.is_empty() {
                continue;
            }
            if name_matches_tokens(&record.name, &tokens) {
                results.push(record.search_value());
                if results.len() >= limit {
                    break;
                }
            }
        }
        if results.is_empty() {
            let query_lower = query.trim().to_lowercase();
            for record in &self.games {
                if record.name.is_empty() {
                    continue;
                }
                if record.name.to_lowercase().contains(&query_lower) {
                    results.push(record.search_value());
                    if results.len() >= limit {
                        break;
                    }
                }
            }
        }
        results
    }

    /// Tag search: exact tag matches first, then name substring matches;
    /// sorted case-insensitively by name and paginated.
    pub fn search_games_by_tag(&self, tag: &str, offset: usize, per_page: usize) -> Value {
        if self.games.is_empty() || tag.is_empty() {
            return json!({"games": [], "total": 0});
        }
        let tag_lower = tag.trim().to_lowercase();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut matched: Vec<&GameRecord> = Vec::new();
        for record in &self.games {
            if !record.is_game {
                continue;
            }
            let matches_tag = record
                .tags
                .iter()
                .any(|entry| entry.to_lowercase() == tag_lower);
            if matches_tag && seen.insert(record.app_id.clone()) {
                matched.push(record);
            }
        }
        for record in &self.games {
            if !record.is_game || seen.contains(&record.app_id) {
                continue;
            }
            if record.name.to_lowercase().contains(&tag_lower) {
                seen.insert(record.app_id.clone());
                matched.push(record);
            }
        }
        matched.sort_by_key(|record| record.name.to_lowercase());
        let total = matched.len();
        let page: Vec<Value> = matched
            .into_iter()
            .skip(offset)
            .take(per_page)
            .map(GameRecord::tag_value)
            .collect();
        json!({
            "games": page,
            "total": total,
            "has_fallback_data": !self.games.is_empty(),
        })
    }

    /// Enriches a store result dict in place when metadata exists for its
    /// `app_id`.
    pub fn enrich_game_dict(&self, game: &mut Value) {
        let Some(app_id) = game.get("app_id").and_then(Value::as_i64) else {
            return;
        };
        let Some(record) = self.record(&app_id.to_string()) else {
            return;
        };
        let Some(object) = game.as_object_mut() else {
            return;
        };
        let header_image = record.header_image.clone();
        let existing_image = object
            .get("image_url")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let image_url = if existing_image.is_empty() {
            header_image.clone()
        } else {
            existing_image.clone()
        };
        let header = if header_image.is_empty() {
            existing_image
        } else {
            header_image
        };
        object.insert("drm".to_string(), Value::Bool(record.drm));
        object.insert("tags".to_string(), record.tags_value());
        object.insert("nsfw".to_string(), Value::Bool(record.nsfw));
        object.insert("image_url".to_string(), Value::String(image_url));
        object.insert("header_image".to_string(), Value::String(header));
        object.insert("dlc".to_string(), record.dlc_value());
    }

    /// Loads the Steam global top-sellers chart into an appid -> rank map,
    /// seeding from `topselling.json` and refreshing over HTTP when stale.
    pub fn load_popular_ranks(
        &mut self,
        http: &dyn HttpClient,
        cache_dir: &Path,
        now: u64,
        force: bool,
    ) -> &BTreeMap<String, usize> {
        if !force
            && !self.popular_ranks.is_empty()
            && now.saturating_sub(self.popular_rank_time) < CACHE_TTL
        {
            return &self.popular_ranks;
        }
        let path = cache_dir.join("topselling.json");
        if self.popular_ranks.is_empty()
            && path.exists()
            && let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text)
        {
            self.popular_ranks = map
                .into_iter()
                .filter_map(|(key, value)| value.as_u64().map(|rank| (key, rank as usize)))
                .collect();
            self.popular_rank_time = mtime_secs(&path);
        }
        if !force
            && !self.popular_ranks.is_empty()
            && now.saturating_sub(self.popular_rank_time) < CACHE_TTL
        {
            return &self.popular_ranks;
        }
        let regex = OnceLock::new();
        let Some(app_regex) = regex
            .get_or_init(|| regex::Regex::new(r"/app/(\d+)/").ok())
            .as_ref()
        else {
            return &self.popular_ranks;
        };
        let cap = 1000usize;
        let mut ranks: BTreeMap<String, usize> = BTreeMap::new();
        let mut start = 0usize;
        while ranks.len() < cap {
            let url = format!(
                "https://store.steampowered.com/search/results/?query=&start={start}&count=50&dynamic_data=&sort_by=_ASC&hwtype=0&supportedlang=english&snr=1_7_7_globaltopsellers_7&filter=globaltopsellers&infinite=1"
            );
            let request = HttpRequest::get(url)
                .header("User-Agent", "Mozilla/5.0")
                .timeout_ms(20_000);
            let Ok(response) = http.send(&request) else {
                break;
            };
            if !response.is_success() {
                break;
            }
            let Some(data) = response.json() else {
                break;
            };
            let html = data
                .get("results_html")
                .and_then(Value::as_str)
                .unwrap_or("");
            if html.is_empty() {
                break;
            }
            let mut new_count = 0;
            for captures in app_regex.captures_iter(html) {
                let Some(appid) = captures.get(1) else {
                    continue;
                };
                let key = appid.as_str().to_string();
                if !ranks.contains_key(&key) {
                    let next_rank = ranks.len();
                    ranks.insert(key, next_rank);
                    new_count += 1;
                }
            }
            let total = data
                .get("total_count")
                .and_then(|value| {
                    value
                        .as_u64()
                        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
                })
                .unwrap_or(0) as usize;
            if new_count == 0 {
                break;
            }
            start += 50;
            if total != 0 && start >= total {
                break;
            }
            if start >= cap * 2 {
                break;
            }
        }
        if !ranks.is_empty() {
            let written = Value::Object(
                ranks
                    .iter()
                    .map(|(key, rank)| (key.clone(), json!(rank)))
                    .collect(),
            );
            atomic_json_write(&path, &written);
            self.popular_ranks = ranks;
            self.popular_rank_time = now;
        }
        &self.popular_ranks
    }

    /// Returns one Store page from the local metadata cache. Sort modes:
    /// `updated`, `popular`, `name_asc`, `name_desc`, `oldest`, `newest`.
    pub fn browse_games(
        &mut self,
        http: &dyn HttpClient,
        cache_dir: &Path,
        now: u64,
        options: BrowseOptions<'_>,
    ) -> Value {
        let offset = options.offset;
        let per_page = options.per_page;
        let sort_by = options.sort_by;
        let block_nsfw = options.block_nsfw;
        if self.games.is_empty() {
            return json!({"games": [], "total": 0, "fallback": true});
        }
        let window = (offset + per_page).max(1);
        let sort_mode = if sort_by.is_empty() {
            "updated".to_string()
        } else {
            sort_by.to_lowercase()
        };
        let popular = if sort_mode == "popular" {
            self.load_popular_ranks(http, cache_dir, now, false).clone()
        } else {
            BTreeMap::new()
        };
        let eligible: Vec<&GameRecord> = self
            .games
            .iter()
            .filter(|record| {
                record.is_game
                    && !record.name.trim().is_empty()
                    && !(block_nsfw && record.nsfw)
                    && record.app_id.parse::<i64>().is_ok()
            })
            .collect();
        let total = eligible.len();
        let selected: Vec<&GameRecord> = match sort_mode.as_str() {
            "popular" if !popular.is_empty() => {
                let mut filtered: Vec<&GameRecord> = eligible
                    .into_iter()
                    .filter(|record| popular.contains_key(&record.app_id))
                    .collect();
                filtered.sort_by_key(|record| {
                    (
                        popular.get(&record.app_id).copied().unwrap_or(usize::MAX),
                        record.app_id_i64(),
                    )
                });
                filtered.truncate(window);
                filtered
            }
            "name_asc" => {
                let mut items = eligible;
                items.sort_by(|left, right| {
                    left.name
                        .to_lowercase()
                        .cmp(&right.name.to_lowercase())
                        .then(left.app_id_i64().cmp(&right.app_id_i64()))
                });
                items.truncate(window);
                items
            }
            "name_desc" => {
                let mut items = eligible;
                items.sort_by(|left, right| {
                    right
                        .name
                        .to_lowercase()
                        .cmp(&left.name.to_lowercase())
                        .then(right.app_id_i64().cmp(&left.app_id_i64()))
                });
                items.truncate(window);
                items
            }
            "oldest" => {
                let mut items = eligible;
                items.sort_by_key(|record| record.app_id_i64());
                items.truncate(window);
                items
            }
            "newest" => {
                let mut items = eligible;
                items.sort_by_key(|record| std::cmp::Reverse(record.app_id_i64()));
                items.truncate(window);
                items
            }
            _ => {
                let mut items = eligible;
                items.sort_by(|left, right| {
                    right
                        .updated_ts
                        .partial_cmp(&left.updated_ts)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then(right.app_id_i64().cmp(&left.app_id_i64()))
                });
                items.truncate(window);
                items
            }
        };
        let page: Vec<Value> = selected
            .into_iter()
            .skip(offset)
            .take(per_page)
            .map(GameRecord::browse_value)
            .collect();
        json!({
            "games": page,
            "total": total,
            "fallback": true,
        })
    }
}
