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

//! Provider-database helpers and anonymous contributor pipeline ported from
//! `sff/lua/provider.py`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::http::{HttpClient, HttpRequest};
use crate::lua::{
    Provider, ProviderEntry, atomic_save_provider, is_valid_id, is_valid_key, load_provider_file,
    validate_provider_data,
};
use crate::resolve::AppInfoProvider;
use crate::settings::SettingsStore;

/// Remote provider database mirrors.
pub const PROVIDER_URLS: [&str; 2] = [
    "https://raw.githubusercontent.com/KoriaPolis/Steam-Depot/main/fallback_depotkeys.json",
    "https://pub-d3ba7941fdf24c2c84da530b93221e1c.r2.dev/fallback_depotkeys.json",
];
/// Anonymous key submission endpoint.
pub const SUBMIT_URL: &str = "https://stea-provider-api.steamidra.workers.dev/submit";
/// Fields accepted in contributor submissions.
pub const ALLOWED_FIELDS: [&str; 6] = ["id", "key", "name", "kind", "parent_appid", "parent_name"];
/// Entry kinds accepted in contributor submissions.
pub const ALLOWED_KINDS: [&str; 6] = ["game", "software", "dlc", "depot", "dlc_depot", "unknown"];
/// Root kinds never carry parent fields.
pub const ROOT_KINDS: [&str; 2] = ["game", "software"];
/// Maximum items per submission request.
pub const MAX_ITEMS_PER_REQUEST: usize = 1000;
/// Maximum serialized submission body size.
pub const MAX_BODY_BYTES: usize = 200_000;
/// Provider refresh interval (6 hours).
pub const PROVIDER_REFRESH_INTERVAL_SECONDS: u64 = 6 * 60 * 60;

fn provider_error_text(err: &crate::lua::ProviderError) -> String {
    match err {
        crate::lua::ProviderError::Format(reason) => reason.clone(),
        crate::lua::ProviderError::Io(io) => io.to_string(),
    }
}

/// Path of the provider database shipped beside the Lua package.
pub fn bundled_provider_path(lua_dir: &Path) -> PathBuf {
    lua_dir.join("fallback_depotkeys.json")
}

/// Persistent provider path inside a frozen one-dir build.
pub fn installed_provider_path(data_dir: &Path) -> PathBuf {
    data_dir
        .join("_internal")
        .join("sff")
        .join("lua")
        .join("fallback_depotkeys.json")
}

/// Writable cache directory for provider files.
pub fn cache_dir(data_dir: &Path, lua_dir: &Path, linux_frozen: bool) -> std::io::Result<PathBuf> {
    let dir = if linux_frozen {
        data_dir.join("provider_cache")
    } else {
        lua_dir.to_path_buf()
    };
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Cached provider path, seeding it from the bundled file on first use.
pub fn cache_path_seeded(
    data_dir: &Path,
    lua_dir: &Path,
    linux_frozen: bool,
) -> std::io::Result<PathBuf> {
    let dir = cache_dir(data_dir, lua_dir, linux_frozen)?;
    let dest = dir.join("fallback_depotkeys.json");
    let bundled = bundled_provider_path(lua_dir);
    if !dest.exists() && bundled.exists() && dest != bundled {
        let _ = std::fs::copy(&bundled, &dest);
    }
    Ok(dest)
}

/// Contributor state file path inside a cache directory.
pub fn state_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("contributor_state.json")
}

/// Provider files in load precedence order (bundled, installed, cache).
pub fn provider_file_candidates(
    data_dir: &Path,
    lua_dir: &Path,
    linux_frozen: bool,
) -> Vec<PathBuf> {
    let cache = cache_path_seeded(data_dir, lua_dir, linux_frozen).unwrap_or_else(|_| {
        cache_dir(data_dir, lua_dir, linux_frozen)
            .unwrap_or_else(|_| lua_dir.to_path_buf())
            .join("fallback_depotkeys.json")
    });
    let mut paths = Vec::new();
    for path in [
        bundled_provider_path(lua_dir),
        installed_provider_path(data_dir),
        cache,
    ] {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// Merges the existing candidate files in order; broken files are logged and
/// skipped.
pub fn load_provider(candidates: &[PathBuf], log: &dyn Fn(&str)) -> Provider {
    let mut merged = Provider::new();
    for path in candidates {
        if !path.exists() {
            continue;
        }
        match load_provider_file(path) {
            Ok(data) => merged.extend(data),
            Err(err) => log(&format!(
                "provider load failed for {}: {}",
                path.display(),
                provider_error_text(&err)
            )),
        }
    }
    merged
}

/// Local provider database candidates inside the data directory, in load
/// precedence order (legacy root file first, refreshed cache last).
pub fn local_provider_candidates(data_dir: &Path) -> Vec<PathBuf> {
    vec![
        data_dir.join("fallback_depotkeys.json"),
        data_dir
            .join("provider_cache")
            .join("fallback_depotkeys.json"),
    ]
}

/// Loads local provider keys (`depot_id -> key`) for MidraEveryDay-style Lua
/// building. Missing or broken files are skipped.
pub fn load_local_provider_keys(data_dir: &Path, log: &dyn Fn(&str)) -> BTreeMap<String, String> {
    let provider = load_provider(&local_provider_candidates(data_dir), log);
    strip_provider_metadata(&provider)
}

/// Downloads the provider database into `data_dir/provider_cache` and returns
/// the refreshed local keys. Mirrors Python's MidraEveryDay provider refresh.
pub fn refresh_local_provider_keys(
    http: &dyn HttpClient,
    data_dir: &Path,
    timeout_ms: u64,
    now: u64,
    log: &dyn Fn(&str),
) -> BTreeMap<String, String> {
    let dir = data_dir.join("provider_cache");
    if let Err(err) = std::fs::create_dir_all(&dir) {
        log(&format!("Provider cache directory failed: {err}"));
        return BTreeMap::new();
    }
    let targets = [dir.join("fallback_depotkeys.json")];
    let settings = SettingsStore::new(
        data_dir.join("settings.bin"),
        data_dir.join(".sff_encryption_key"),
    );
    let result =
        download_provider_update(http, &PROVIDER_URLS, timeout_ms, &targets, &settings, now);
    let ok = result.get("ok").and_then(Value::as_bool) == Some(true);
    if ok {
        let count = result.get("count").and_then(Value::as_u64).unwrap_or(0);
        log(&format!("Provider refreshed ({count} entries)"));
    } else {
        log("Provider refresh failed; continuing with local keys");
    }
    load_local_provider_keys(data_dir, log)
}

/// Collapses rich entries to `id -> lower-case key` for low-memory callers.
pub fn strip_provider_metadata(provider: &Provider) -> BTreeMap<String, String> {
    provider
        .iter()
        .filter_map(|(id, entry)| {
            let key = entry.key.trim().to_lowercase();
            (!key.is_empty()).then_some((id.clone(), key))
        })
        .collect()
}

fn clean_text(value: &str) -> String {
    let cleaned = value.replace(['\r', '\n'], " ");
    cleaned.trim().chars().take(160).collect()
}

fn value_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn parse_key_pairs(text: &str) -> Vec<(String, String)> {
    let Ok(pattern) =
        Regex::new(r#"addappid\s*\(\s*(\d+)\s*,\s*[01]\s*,\s*["']([0-9a-fA-F]{64})["']\s*\)"#)
    else {
        return Vec::new();
    };
    pattern
        .captures_iter(text)
        .filter_map(|caps| {
            let depot = caps.get(1)?.as_str().to_string();
            let key = caps.get(2)?.as_str().to_string();
            Some((depot, key))
        })
        .collect()
}

/// Adds valid `addappid(id, 1, "key")` pairs that are missing from the
/// provider map; returns the number of added entries.
pub fn update_cache_from_lua_bytes(
    provider: &mut Provider,
    lua_bytes: &[u8],
    app_id: &str,
    app_name: &str,
) -> usize {
    let text = String::from_utf8_lossy(lua_bytes);
    let pairs = parse_key_pairs(&text);
    if pairs.is_empty() {
        return 0;
    }
    let app_name = clean_text(app_name);
    let app_id = app_id.trim();
    let mut added = 0usize;
    for (depot_id, key) in pairs {
        if !is_valid_key(&key) {
            continue;
        }
        let existing = provider.get(&depot_id).cloned();
        if existing.as_ref().is_some_and(|entry| !entry.key.is_empty()) {
            continue;
        }
        let existing = existing.unwrap_or_default();
        let is_root = !app_id.is_empty() && app_id == depot_id && !app_name.is_empty();
        let existing_name = existing.name.trim().to_string();
        let existing_kind = existing.kind.trim().to_string();
        let mut entry = ProviderEntry {
            key: key.to_lowercase(),
            name: if !existing_name.is_empty() {
                existing_name
            } else if is_root {
                app_name.clone()
            } else {
                format!("Depot {depot_id}")
            },
            kind: if !existing_kind.is_empty() {
                existing_kind
            } else if is_root {
                "game".to_string()
            } else {
                "depot".to_string()
            },
            parent_appid: if is_root {
                String::new()
            } else if !existing.parent_appid.is_empty() {
                existing.parent_appid
            } else {
                app_id.to_string()
            },
            parent_name: if is_root {
                String::new()
            } else if !existing.parent_name.is_empty() {
                existing.parent_name
            } else {
                app_name.clone()
            },
        };
        if ROOT_KINDS.contains(&entry.kind.as_str()) {
            entry.parent_appid.clear();
            entry.parent_name.clear();
        }
        provider.insert(depot_id, entry);
        added += 1;
    }
    added
}

/// Writable targets for a provider database update.
pub fn writable_provider_update_targets(
    cache: &Path,
    bundled: &Path,
    installed: &Path,
) -> Vec<PathBuf> {
    let mut targets = vec![cache.to_path_buf()];
    for path in [bundled, installed] {
        if targets.iter().any(|existing| existing == path) {
            continue;
        }
        if path.exists() || path.parent().is_some_and(Path::is_dir) {
            targets.push(path.to_path_buf());
        }
    }
    targets
}

fn provider_epoch(value: Option<&rmpv::Value>) -> u64 {
    let text = match value {
        Some(rmpv::Value::String(text)) => text.as_str().map(str::to_string),
        Some(rmpv::Value::Integer(number)) => Some(number.to_string()),
        Some(rmpv::Value::F32(number)) => Some(number.to_string()),
        Some(rmpv::Value::F64(number)) => Some(number.to_string()),
        _ => None,
    };
    let Some(text) = text else {
        return 0;
    };
    text.parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
        .map(|value| value as u64)
        .unwrap_or(0)
}

/// Current provider refresh state from the persisted settings.
pub fn provider_update_state(settings: &SettingsStore, now: u64) -> Value {
    let last_attempt = provider_epoch(
        settings
            .get("provider_last_update_attempt")
            .ok()
            .flatten()
            .as_ref(),
    );
    let last_success = provider_epoch(
        settings
            .get("provider_last_update_success")
            .ok()
            .flatten()
            .as_ref(),
    );
    let last_error = settings
        .get("provider_last_update_error")
        .ok()
        .flatten()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_default();
    let next_due_at = if last_attempt != 0 {
        last_attempt + PROVIDER_REFRESH_INTERVAL_SECONDS
    } else {
        0
    };
    let due = if last_attempt == 0 {
        true
    } else {
        let age = i128::from(now) - i128::from(last_attempt);
        age >= i128::from(PROVIDER_REFRESH_INTERVAL_SECONDS)
    };
    json!({
        "last_attempt_at": last_attempt,
        "last_success_at": last_success,
        "last_error": last_error,
        "next_due_at": next_due_at,
        "due": due,
        "interval_seconds": PROVIDER_REFRESH_INTERVAL_SECONDS,
    })
}

/// True when the provider database is due for a refresh.
pub fn provider_update_due(settings: &SettingsStore, now: u64) -> bool {
    provider_update_state(settings, now)["due"]
        .as_bool()
        .unwrap_or(false)
}

fn set_setting_string(settings: &SettingsStore, key: &str, value: String) {
    let _ = settings.set(key, rmpv::Value::String(value.into()));
}

fn record_provider_update_attempt(
    settings: &SettingsStore,
    mut result: Map<String, Value>,
    attempted_at: u64,
) -> Value {
    let ok = result.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let error = if ok {
        String::new()
    } else {
        result
            .get("errors")
            .and_then(Value::as_array)
            .map(|errors| {
                errors
                    .iter()
                    .map(|entry| entry.as_str().map(str::to_string).unwrap_or_default())
                    .filter(|entry| !entry.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .unwrap_or_default()
    };
    set_setting_string(
        settings,
        "provider_last_update_attempt",
        attempted_at.to_string(),
    );
    set_setting_string(
        settings,
        "provider_last_update_check",
        attempted_at.to_string(),
    );
    if ok {
        set_setting_string(
            settings,
            "provider_last_update_success",
            attempted_at.to_string(),
        );
        set_setting_string(settings, "provider_last_update_error", String::new());
    } else {
        set_setting_string(
            settings,
            "provider_last_update_error",
            if error.is_empty() {
                "Provider update failed".to_string()
            } else {
                error
            },
        );
    }
    if let Value::Object(state) = provider_update_state(settings, attempted_at) {
        result.extend(state);
    }
    Value::Object(result)
}

/// Downloads a provider update from the first reachable mirror and saves it to
/// all writable targets, recording the attempt in settings.
pub fn download_provider_update(
    http: &dyn HttpClient,
    urls: &[&str],
    timeout_ms: u64,
    targets: &[PathBuf],
    settings: &SettingsStore,
    now: u64,
) -> Value {
    let mut errors: Vec<String> = Vec::new();
    for url in urls {
        let request = HttpRequest::get(*url).timeout_ms(timeout_ms);
        let response = match http.send(&request) {
            Ok(response) => response,
            Err(err) => {
                errors.push(format!("{url}: {err}"));
                continue;
            }
        };
        if response.status != 200 {
            errors.push(format!("{url}: HTTP {}", response.status));
            continue;
        }
        let data = match response
            .json()
            .ok_or_else(|| "invalid JSON".to_string())
            .and_then(|value| {
                validate_provider_data(&value).map_err(|err| provider_error_text(&err))
            }) {
            Ok(data) => data,
            Err(err) => {
                errors.push(format!("{url}: {err}"));
                continue;
            }
        };
        let mut saved_paths: Vec<String> = Vec::new();
        let mut save_errors: Vec<String> = Vec::new();
        for target in targets {
            match atomic_save_provider(&data, target) {
                Ok(()) => saved_paths.push(target.display().to_string()),
                Err(err) => save_errors.push(format!(
                    "{}: {}",
                    target.display(),
                    provider_error_text(&err)
                )),
            }
        }
        if saved_paths.is_empty() {
            errors.extend(save_errors);
            continue;
        }
        let result = json!({
            "ok": true,
            "url": url,
            "count": data.len(),
            "paths": saved_paths,
            "save_errors": save_errors,
            "errors": errors,
        });
        let Value::Object(map) = result else {
            return json!({"ok": false, "errors": ["internal result error"]});
        };
        return record_provider_update_attempt(settings, map, now);
    }
    let result = json!({"ok": false, "errors": errors});
    let Value::Object(map) = result else {
        return json!({"ok": false, "errors": []});
    };
    record_provider_update_attempt(settings, map, now)
}

const GATE_K1: [u8; 4] = [0x5E, 0x2A, 0x91, 0xC7];
const GATE_K2: [u8; 5] = [0x33, 0x8D, 0xA2, 0x11, 0x7F];
const GATE_K3: [u8; 5] = [0xA7, 0x4E, 0xD4, 0x19, 0x7C];
const GATE_P0: [u8; 4] = [26, 69, 230, 169];
const GATE_P1: [u8; 5] = [86, 233, 195, 126, 19];
const GATE_P2: [u8; 4] = [117, 49, 134, 132];
const GATE_P3: [u8; 5] = [56, 57, 179, 32, 206];
const GATE_P4: [u8; 7] = [101, 115, 111, 119, 66, 114, 120];

/// True when the text carries the third-party attribution banner.
pub fn filter_attributed_source(text: &str) -> bool {
    let f0: String = GATE_P0
        .iter()
        .enumerate()
        .map(|(i, b)| (b ^ GATE_K1[i % 4]) as char)
        .collect();
    let f1_rev: Vec<u8> = GATE_P1
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ GATE_K2[i % 5])
        .collect();
    let f1: String = f1_rev.iter().rev().map(|b| *b as char).collect();
    let f2: String = GATE_P2.iter().map(|b| (b - 17) as char).collect();
    let f3_rev: Vec<u8> = GATE_P3
        .iter()
        .rev()
        .enumerate()
        .map(|(i, b)| b ^ GATE_K3[i % 5])
        .collect();
    let f3: String = f3_rev.iter().map(|b| *b as char).collect();
    let f4: String = GATE_P4
        .iter()
        .enumerate()
        .map(|(i, b)| if i % 2 == 0 { *b } else { b - 3 } as char)
        .collect();
    let tag = format!("{f0}{f1}{f2}{f3}{f4}");
    text.to_lowercase().contains(&tag.to_lowercase())
}

/// One contributor submission item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubmitItem {
    /// Numeric item id.
    pub id: String,
    /// Lower-case 64-hex key.
    pub key: String,
    /// Display name.
    pub name: String,
    /// Entry kind.
    pub kind: String,
    /// Parent app id, omitted when absent.
    pub parent_appid: Option<String>,
    /// Parent app name, omitted when absent.
    pub parent_name: Option<String>,
}

impl SubmitItem {
    fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("id".to_string(), Value::String(self.id.clone()));
        map.insert("key".to_string(), Value::String(self.key.clone()));
        map.insert("name".to_string(), Value::String(self.name.clone()));
        map.insert("kind".to_string(), Value::String(self.kind.clone()));
        if let Some(parent) = &self.parent_appid {
            map.insert("parent_appid".to_string(), Value::String(parent.clone()));
        }
        if let Some(parent) = &self.parent_name {
            map.insert("parent_name".to_string(), Value::String(parent.clone()));
        }
        Value::Object(map)
    }

    fn strip_root_parents(&mut self) {
        if ROOT_KINDS.contains(&self.kind.as_str()) {
            self.parent_appid = None;
            self.parent_name = None;
        }
    }
}

/// Result of scanning local Lua files for submittable keys.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubmitCandidates {
    /// Clean, de-duplicated items.
    pub items: Vec<SubmitItem>,
    /// Valid item count.
    pub valid: usize,
    /// Invalid lines seen.
    pub invalid: usize,
    /// Duplicate `(id, key)` pairs skipped.
    pub duplicates: usize,
    /// Items already sent (by fingerprint).
    pub already_submitted: usize,
}

fn read_state(path: &Path) -> Map<String, Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

fn write_state(path: &Path, state: &Map<String, Value>) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(&Value::Object(state.clone()))
        .map_err(std::io::Error::other)?;
    std::fs::write(path, text)
}

fn sent_fingerprints(path: &Path) -> HashSet<String> {
    let state = read_state(path);
    state
        .get("sent_items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(|item| item.trim().to_lowercase())
                .filter(|item| !item.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn fingerprint(item: &SubmitItem) -> String {
    format!("{}:{}", item.id, item.key).to_lowercase()
}

fn mark_fingerprints_sent(path: &Path, items: &[SubmitItem]) {
    if items.is_empty() {
        return;
    }
    let mut state = read_state(path);
    let mut sent: HashSet<String> = state
        .get("sent_items")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| entry.as_str())
                .map(|entry| entry.trim().to_lowercase())
                .filter(|entry| !entry.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let before = sent.len();
    for item in items {
        let fp = fingerprint(item);
        if fp != ":" {
            sent.insert(fp);
        }
    }
    if sent.len() == before {
        return;
    }
    let mut sorted: Vec<String> = sent.into_iter().collect();
    sorted.sort();
    state.insert(
        "sent_items".to_string(),
        Value::Array(sorted.into_iter().map(Value::String).collect()),
    );
    let _ = write_state(path, &state);
}

/// Clears submitted-key tracking while keeping the last-run timestamp.
pub fn reset_contributor_state(path: &Path) -> std::io::Result<()> {
    let mut state = read_state(path);
    state.remove("sent_items");
    write_state(path, &state)
}

fn scan_lua_text(
    text: &str,
    report: &mut SubmitCandidates,
    seen: &mut HashSet<(String, String)>,
    sent: &HashSet<String>,
    parent_appid: &mut String,
    parent_name: &mut String,
) {
    if filter_attributed_source(text) {
        return;
    }
    let Ok(plain_re) = Regex::new(r#"(?i)addappid\s*\(\s*(\d+)\s*\)\s*(?:--\s*(.*))?$"#) else {
        return;
    };
    let Ok(keyed_re) = Regex::new(
        r#"(?i)addappid\s*\(\s*(\d+)\s*,\s*[01]\s*,\s*["']([0-9a-fA-F]{64})["']\s*\)\s*(?:--\s*(.*))?$"#,
    ) else {
        return;
    };
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("--") {
            continue;
        }
        if let Some(caps) = plain_re.captures(line)
            && parent_appid.is_empty()
        {
            *parent_appid = caps
                .get(1)
                .map(|m| m.as_str().to_string())
                .unwrap_or_default();
            *parent_name = clean_text(caps.get(2).map_or("", |m| m.as_str()));
            continue;
        }
        let Some(caps) = keyed_re.captures(line) else {
            continue;
        };
        let depot_id = caps
            .get(1)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();
        let key = caps
            .get(2)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default();
        let comment = clean_text(caps.get(3).map_or("", |m| m.as_str()));
        let is_root = !parent_appid.is_empty() && depot_id == *parent_appid;
        let name = if is_root {
            if !comment.is_empty() {
                comment
            } else if !parent_name.is_empty() {
                parent_name.clone()
            } else {
                format!("App {depot_id}")
            }
        } else if !comment.is_empty() {
            comment
        } else {
            format!("Depot {depot_id}")
        };
        let mut item = SubmitItem {
            id: depot_id.clone(),
            key: key.to_lowercase(),
            name,
            kind: if is_root { "game" } else { "depot" }.to_string(),
            parent_appid: if is_root || parent_appid.is_empty() {
                None
            } else {
                Some(parent_appid.clone())
            },
            parent_name: if is_root || parent_name.is_empty() {
                None
            } else {
                Some(parent_name.clone())
            },
        };
        item.strip_root_parents();
        if !is_valid_id(&item.id) || !is_valid_key(&item.key) {
            report.invalid += 1;
            continue;
        }
        let key_pair = (item.id.clone(), item.key.clone());
        if seen.contains(&key_pair) {
            report.duplicates += 1;
            continue;
        }
        if sent.contains(&fingerprint(&item)) {
            report.already_submitted += 1;
            continue;
        }
        seen.insert(key_pair);
        report.items.push(item);
    }
}

fn scan_lua_file(
    path: &Path,
    report: &mut SubmitCandidates,
    seen: &mut HashSet<(String, String)>,
    sent: &HashSet<String>,
) {
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let mut parent_appid = String::new();
    let mut parent_name = String::new();
    scan_lua_text(
        &text,
        report,
        seen,
        sent,
        &mut parent_appid,
        &mut parent_name,
    );
}

fn sorted_lua_files(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("lua"))
        })
        .collect();
    files.sort();
    files
}

/// Scans local Lua folders for clean, unsubmitted provider keys.
pub fn collect_submit_candidates(
    steam_path: Option<&Path>,
    saved_lua_root: &Path,
    state_file: &Path,
) -> SubmitCandidates {
    let mut report = SubmitCandidates::default();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let sent = sent_fingerprints(state_file);
    for path in sorted_lua_files(saved_lua_root) {
        scan_lua_file(&path, &mut report, &mut seen, &sent);
    }
    if let Some(steam_path) = steam_path {
        for root in [
            steam_path.join("config").join("stplug-in"),
            steam_path.join("config").join("lua"),
        ] {
            for path in sorted_lua_files(&root) {
                scan_lua_file(&path, &mut report, &mut seen, &sent);
            }
        }
    }
    report.valid = report.items.len();
    report
}

fn generic_depot_name(value: &str, item_id: &str) -> bool {
    let text = value.trim().to_lowercase();
    text.is_empty() || text == format!("depot {item_id}") || text == item_id
}

/// Fills missing submission metadata from Steam appinfo for known parents.
pub fn enrich_submit_items_with_steam_appinfo(
    items: &mut [SubmitItem],
    provider: &Provider,
    info: &dyn AppInfoProvider,
    max_parents: usize,
) -> Value {
    let mut all_parents: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for item in items.iter() {
        if let Some(parent) = &item.parent_appid {
            let parent = parent.trim();
            if !parent.is_empty() && !seen.contains(parent) && is_valid_id(parent) {
                seen.insert(parent.to_string());
                all_parents.push(parent.to_string());
            }
        }
    }
    for item in items.iter_mut() {
        if ROOT_KINDS.contains(&item.kind.as_str()) {
            item.strip_root_parents();
            continue;
        }
        if item.parent_appid.as_deref().is_none_or(str::is_empty)
            && let Some(entry) = provider.get(&item.id)
        {
            if ROOT_KINDS.contains(&entry.kind.as_str()) {
                item.kind = entry.kind.clone();
                item.strip_root_parents();
                continue;
            }
            if !entry.parent_appid.is_empty() {
                let parent = entry.parent_appid.trim().to_string();
                if !seen.contains(&parent) && is_valid_id(&parent) {
                    seen.insert(parent.clone());
                    all_parents.push(parent.clone());
                }
                item.parent_appid = Some(parent);
            }
        }
    }
    let parent_ids: Vec<String> = all_parents.iter().take(max_parents).cloned().collect();
    let mut stats = json!({
        "enabled": true,
        "parents_checked": 0,
        "items_enriched": 0,
        "errors": 0,
        "error_samples": [],
        "limited": all_parents.len() > parent_ids.len(),
    });
    if parent_ids.is_empty() || items.is_empty() {
        return stats;
    }
    let mut by_id: HashMap<String, usize> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        if is_valid_id(&item.id) {
            by_id.insert(item.id.clone(), index);
        }
    }
    let mut parents_checked = 0u64;
    let mut items_enriched = 0u64;
    for parent in &parent_ids {
        let Ok(parent_num) = parent.parse::<u64>() else {
            continue;
        };
        let Some(info_value) = info.app_info(parent_num) else {
            continue;
        };
        parents_checked += 1;
        let Some(info_obj) = info_value.as_object() else {
            continue;
        };
        let common = info_obj
            .get("common")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let parent_name = clean_text(&value_text(common.get("name")));
        let depots = info_obj
            .get("depots")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (depot_id, depot_data) in depots {
            let Some(depot_obj) = depot_data.as_object() else {
                continue;
            };
            let Some(&index) = by_id.get(&depot_id) else {
                continue;
            };
            let item = &mut items[index];
            let mut changed = false;
            let depot_name = clean_text(&value_text(depot_obj.get("name")));
            if generic_depot_name(&item.name, &depot_id) && !depot_name.is_empty() {
                item.name = depot_name;
                changed = true;
            }
            if item.parent_appid.as_deref().is_none_or(str::is_empty) {
                item.parent_appid = Some(parent.clone());
                changed = true;
            }
            if !parent_name.is_empty() && item.parent_name.as_deref().is_none_or(str::is_empty) {
                item.parent_name = Some(parent_name.clone());
                changed = true;
            }
            if depot_id == *parent && matches!(item.kind.as_str(), "game" | "software") {
                item.parent_appid = None;
                item.parent_name = None;
            } else {
                let dlc_text = value_text(depot_obj.get("dlcappid"));
                let target_kind = if dlc_text.trim().bytes().all(|b| b.is_ascii_digit())
                    && !dlc_text.trim().is_empty()
                {
                    "dlc_depot"
                } else {
                    "depot"
                };
                if matches!(item.kind.as_str(), "" | "unknown" | "depot")
                    && item.kind != target_kind
                {
                    item.kind = target_kind.to_string();
                    changed = true;
                }
            }
            if changed {
                items_enriched += 1;
            }
        }
    }
    stats["parents_checked"] = json!(parents_checked);
    stats["items_enriched"] = json!(items_enriched);
    stats
}

fn submission_body(tool_version: &str, items: &[SubmitItem]) -> Value {
    json!({
        "tool_version": tool_version,
        "type": "tool_keys",
        "items": items.iter().map(SubmitItem::to_json).collect::<Vec<_>>(),
    })
}

/// Splits submission items into request-sized chunks.
///
/// The Python encoder counts pretty-spaced JSON separators; this port measures
/// compact JSON, so the byte budget is slightly conservative at boundaries.
pub fn chunk_submit_items(items: &[SubmitItem], tool_version: &str) -> Vec<Vec<SubmitItem>> {
    let empty_body_len = serde_json::to_vec(&submission_body(tool_version, &[]))
        .map(|bytes| bytes.len())
        .unwrap_or(0);
    let mut chunks: Vec<Vec<SubmitItem>> = Vec::new();
    let mut current: Vec<SubmitItem> = Vec::new();
    let mut current_len = empty_body_len;
    for item in items {
        let mut clean = item.clone();
        clean.strip_root_parents();
        let item_len = serde_json::to_vec(&clean.to_json())
            .map(|bytes| bytes.len())
            .unwrap_or(0);
        let comma = usize::from(!current.is_empty());
        let candidate_len = current_len + item_len + comma;
        let too_many = current.len() + 1 > MAX_ITEMS_PER_REQUEST;
        let too_big = candidate_len > MAX_BODY_BYTES;
        if !current.is_empty() && (too_many || too_big) {
            chunks.push(current);
            current = vec![clean];
            current_len = empty_body_len + item_len;
        } else {
            current.push(clean);
            current_len = candidate_len;
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

fn preview(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// Submits chunks to the provider API, recording sent fingerprints in state.
pub fn submit_items(
    http: &dyn HttpClient,
    items: &[SubmitItem],
    tool_version: &str,
    state_file: &Path,
) -> Value {
    let chunks = chunk_submit_items(items, tool_version);
    let mut accepted = 0usize;
    let mut duplicate = false;
    let mut submission_ids: Vec<String> = Vec::new();
    for chunk in &chunks {
        let body = match serde_json::to_string(&submission_body(tool_version, chunk)) {
            Ok(body) => body,
            Err(err) => return json!({"ok": false, "error": err.to_string()}),
        };
        let request = HttpRequest::post_json(SUBMIT_URL, body).timeout_ms(30_000);
        let response = match http.send(&request) {
            Ok(response) => response,
            Err(err) => return json!({"ok": false, "error": err.to_string()}),
        };
        let text = String::from_utf8_lossy(&response.body).into_owned();
        if response.status == 409 {
            let data = response.json().unwrap_or(Value::Null);
            let is_duplicate = data.get("duplicate").and_then(Value::as_bool) == Some(true)
                || data.get("error").and_then(Value::as_str) == Some("duplicate_submission");
            if is_duplicate {
                duplicate = true;
                mark_fingerprints_sent(state_file, chunk);
                continue;
            }
            return json!({
                "ok": false,
                "error": format!("HTTP 409: {}", preview(&text, 300)),
            });
        }
        if response.status >= 400 {
            return json!({
                "ok": false,
                "error": format!("HTTP {}: {}", response.status, preview(&text, 300)),
            });
        }
        accepted += chunk.len();
        mark_fingerprints_sent(state_file, chunk);
        if let Some(data) = response.json() {
            let sid_value = data
                .get("id")
                .filter(|value| !value.is_null())
                .or_else(|| data.get("submission_id").filter(|value| !value.is_null()));
            let sid = match sid_value {
                Some(Value::String(value)) => value.clone(),
                Some(Value::Number(value)) => value.to_string(),
                _ => String::new(),
            };
            if !sid.is_empty() {
                submission_ids.push(sid);
            }
        }
    }
    json!({
        "ok": true,
        "accepted": accepted,
        "already_submitted": duplicate && accepted == 0,
        "submission_ids": submission_ids,
        "chunks": chunks.len(),
    })
}

/// Reads the contributor state file into a JSON object, defaulting to empty.
pub fn read_contributor_state(state_file: &Path) -> Value {
    Value::Object(read_state(state_file))
}

/// Writes the contributor state JSON object with pretty indentation.
pub fn write_contributor_state(state_file: &Path, state: &Value) -> std::io::Result<()> {
    let Some(map) = state.as_object() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "state must be an object",
        ));
    };
    write_state(state_file, map)
}

/// True when 3 hours have passed since the last contributor run.
pub fn contributor_due(state_file: &Path, now: f64) -> bool {
    let state = read_state(state_file);
    let last = match state.get("last_submit_at") {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        Some(Value::String(text)) => text.parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    };
    now - last >= 3.0 * 60.0 * 60.0
}

/// Records the last contributor run timestamp.
pub fn mark_contributor_run(state_file: &Path, now: f64) -> std::io::Result<()> {
    let mut state = read_state(state_file);
    let number = serde_json::Number::from_f64(now).unwrap_or_else(|| 0.into());
    state.insert("last_submit_at".to_string(), Value::Number(number));
    write_state(state_file, &state)
}
