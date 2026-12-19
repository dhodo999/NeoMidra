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

//! Hubcap Manifest store browsing API client ported from
//! `sff/network/store_browser.py`.

use std::collections::HashMap;

use serde_json::Value;

use crate::http::{HttpClient, HttpRequest, HttpResponse};
use crate::settings::SettingsStore;

/// Base URL for the Hubcap manifest API.
pub const BASE_URL: &str = "https://hubcapmanifest.com/api/v1";
/// How long status responses stay cached (5 minutes).
pub const STATUS_CACHE_TTL: f64 = 300.0;
const STATUS_CACHE_MAX: usize = 500;

/// One store row returned by the Hubcap API.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameInfo {
    /// Steam app id (`0` when missing or non-numeric).
    pub app_id: u64,
    /// Display name.
    pub name: String,
    /// Last update date string.
    pub last_updated: String,
    /// `available` when a manifest exists, else empty.
    pub status: String,
    /// Manifest size in bytes.
    pub size: u64,
    /// Lower-case platform tags; empty means unknown/platform-agnostic.
    pub platforms: Vec<String>,
}

/// A page of library results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryPage {
    /// Games in this page.
    pub games: Vec<GameInfo>,
    /// Total result count.
    pub total: u64,
    /// Requested offset.
    pub offset: u64,
    /// Requested page limit.
    pub limit: u64,
}

impl Default for LibraryPage {
    fn default() -> LibraryPage {
        LibraryPage {
            games: Vec::new(),
            total: 0,
            offset: 0,
            limit: 100,
        }
    }
}

impl LibraryPage {
    /// Total page count (`1` when the limit is zero).
    pub fn total_pages(&self) -> u64 {
        if self.limit == 0 {
            return 1;
        }
        self.total.div_ceil(self.limit).max(1)
    }
}

/// Manifest availability status of one app.
#[derive(Debug, Clone, PartialEq)]
pub struct GameStatus {
    /// App id.
    pub app_id: u64,
    /// Status string (`unknown`/`available`/`error`, ...).
    pub status: String,
    /// Optional message.
    pub message: String,
    /// Timestamp when this entry was cached.
    pub cached_at: f64,
}

fn value_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn is_truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        _ => false,
    }
}

fn digits_only(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn as_int_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.trim().to_string(),
        Some(Value::Number(number)) => number.to_string(),
        _ => "0".to_string(),
    }
}

fn parse_app_id(value: Option<&Value>) -> u64 {
    let text = as_int_text(value);
    if digits_only(&text) {
        text.parse::<u64>().unwrap_or(0)
    } else {
        0
    }
}

fn parse_size(value: Option<&Value>) -> u64 {
    match value {
        Some(Value::Number(number)) => {
            if let Some(int) = number.as_u64() {
                int
            } else if let Some(float) = number.as_f64() {
                if float > 0.0 { float as u64 } else { 0 }
            } else {
                0
            }
        }
        Some(Value::String(text)) => text.trim().parse::<u64>().unwrap_or(0),
        Some(Value::Bool(true)) => 1,
        _ => 0,
    }
}

fn normalize_platform(value: &str) -> Option<&'static str> {
    let lower = value.trim().to_lowercase();
    match lower.as_str() {
        "win" | "win32" | "win64" | "windows" => Some("windows"),
        "mac" | "osx" | "os x" | "macosx" | "macos" => Some("macos"),
        "linux64" | "steamos" | "linux32" | "linux" => Some("linux"),
        _ => None,
    }
}

fn push_platform(out: &mut Vec<String>, value: &str) {
    if let Some(platform) = normalize_platform(value)
        && !out.iter().any(|existing| existing == platform)
    {
        out.push(platform.to_string());
    }
}

/// Extracts lowercase platform tags from a Hubcap row.
pub fn parse_platforms(item: &Value) -> Vec<String> {
    let Some(object) = item.as_object() else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for key in ["platforms", "platform", "oslist", "os_list", "os"] {
        let Some(value) = object.get(key) else {
            continue;
        };
        match value {
            Value::Array(entries) => {
                for entry in entries {
                    match entry {
                        Value::String(text) => push_platform(&mut out, text),
                        Value::Number(number) => push_platform(&mut out, &number.to_string()),
                        _ => {}
                    }
                }
            }
            Value::String(text) => {
                for piece in text.replace('|', ",").split(',') {
                    if !piece.trim().is_empty() {
                        push_platform(&mut out, piece);
                    }
                }
            }
            _ => {}
        }
    }
    let bool_keys: [(&str, &[&str]); 3] = [
        ("windows", &["windows", "Windows", "WINDOWS", "win"]),
        ("macos", &["macos", "macOS", "Mac", "mac", "osx"]),
        ("linux", &["linux", "Linux", "LINUX"]),
    ];
    for (platform, keys) in bool_keys {
        for key in keys {
            let enabled = match object.get(*key) {
                Some(Value::Bool(true)) => true,
                Some(Value::String(text)) => {
                    matches!(text.trim().to_lowercase().as_str(), "true" | "1" | "yes")
                }
                _ => false,
            };
            if enabled {
                if !out.iter().any(|existing| existing == platform) {
                    out.push(platform.to_string());
                }
                break;
            }
        }
    }
    out
}

fn game_from_row(item: &Value, include_size: bool) -> GameInfo {
    let gid = item
        .get("game_id")
        .or_else(|| item.get("appid"))
        .cloned()
        .unwrap_or_else(|| Value::String("0".to_string()));
    let gid_text = value_text(Some(&gid));
    let name = item
        .get("game_name")
        .or_else(|| item.get("name"))
        .map(|value| value_text(Some(value)))
        .unwrap_or_else(|| format!("App {gid_text}"));
    let uploaded = item
        .get("uploaded_date")
        .or_else(|| item.get("last_updated"))
        .map(|value| value_text(Some(value)))
        .unwrap_or_default();
    let manifest_ok = is_truthy(item.get("manifest_available"));
    GameInfo {
        app_id: parse_app_id(Some(&gid)),
        name,
        last_updated: uploaded,
        status: if manifest_ok {
            "available".to_string()
        } else {
            String::new()
        },
        size: if include_size {
            parse_size(item.get("manifest_size"))
        } else {
            0
        },
        platforms: parse_platforms(item),
    }
}

fn with_query(path: &str, params: &[(&str, String)]) -> String {
    let base = format!("{BASE_URL}{path}");
    let Ok(mut url) = url::Url::parse(&base) else {
        return base;
    };
    {
        let mut pairs = url.query_pairs_mut();
        for (key, value) in params {
            pairs.append_pair(key, value);
        }
    }
    url.to_string()
}

/// Hubcap Manifest API client.
pub struct StoreApiClient<'a> {
    http: &'a dyn HttpClient,
    api_key: String,
    timeout_ms: u64,
    log: Box<dyn Fn(&str) + 'a>,
    status_cache: HashMap<u64, GameStatus>,
}

impl<'a> StoreApiClient<'a> {
    /// Builds a client with a bearer API key and per-request timeout.
    pub fn new(
        http: &'a dyn HttpClient,
        api_key: &str,
        timeout_secs: f64,
        log: impl Fn(&str) + 'a,
    ) -> StoreApiClient<'a> {
        let timeout_ms = if timeout_secs.is_finite() && timeout_secs > 0.0 {
            (timeout_secs * 1000.0) as u64
        } else {
            8_000
        };
        StoreApiClient {
            http,
            api_key: api_key.to_string(),
            timeout_ms,
            log: Box::new(log),
            status_cache: HashMap::new(),
        }
    }

    fn request(&self, path: &str) -> HttpRequest {
        HttpRequest::get(format!("{BASE_URL}{path}"))
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("User-Agent", "SteaMidra/1.0")
            .timeout_ms(self.timeout_ms)
    }

    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, crate::http::HttpError> {
        self.http.send(request)
    }

    /// Tests the configured key against the user stats endpoint.
    pub fn test_api_key(&self) -> (bool, &'static str) {
        let response = match self.send(&self.request("/user/stats")) {
            Ok(response) => response,
            Err(err) => {
                (self.log)(&format!("API key test network error: {err}"));
                return (false, "network");
            }
        };
        match response.status {
            200 => (true, ""),
            401 | 403 => (false, "invalid"),
            status if status >= 500 => {
                (self.log)(&format!("Hubcap key test got server error {status}"));
                (false, "server")
            }
            _ => (false, "invalid"),
        }
    }

    /// Browses the library with pagination, sorting and optional search.
    pub fn get_library(
        &self,
        limit: u64,
        offset: u64,
        search: Option<&str>,
        sort_by: &str,
    ) -> LibraryPage {
        let empty_with_bounds = || LibraryPage {
            games: Vec::new(),
            total: 0,
            offset,
            limit,
        };
        let mut params: Vec<(&str, String)> = vec![
            ("limit", limit.to_string()),
            ("offset", offset.to_string()),
            ("sort_by", sort_by.to_string()),
        ];
        if let Some(term) = search
            && !term.is_empty()
        {
            params.push(("search", term.to_string()));
        }
        let url = with_query("/library", &params);
        let response = match self.send(
            &HttpRequest::get(url)
                .header("Authorization", format!("Bearer {}", self.api_key))
                .header("User-Agent", "SteaMidra/1.0")
                .timeout_ms(self.timeout_ms),
        ) {
            Ok(response) => response,
            Err(err) => {
                let message = err.to_string();
                if message.contains("getaddrinfo") || message.contains("Name or service") {
                    (self.log)(&format!("hubcap library dns resolution failed: {err}"));
                } else {
                    (self.log)(&format!("hubcap library unreachable (network): {err}"));
                }
                return LibraryPage::default();
            }
        };
        if matches!(response.status, 400 | 500 | 503) {
            (self.log)(&format!(
                "hubcap library api {} for offset={} limit={} search={:?}, skipping",
                response.status, offset, limit, search
            ));
            return empty_with_bounds();
        }
        if !response.is_success() {
            (self.log)(&format!(
                "hubcap library status err {}: HTTP {}",
                response.status, response.status
            ));
            return empty_with_bounds();
        }
        let Some(data) = response.json() else {
            (self.log)(&format!(
                "hubcap library status err {}: invalid JSON",
                response.status
            ));
            return empty_with_bounds();
        };
        let rows = data
            .get("games")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let games: Vec<GameInfo> = rows.iter().map(|row| game_from_row(row, true)).collect();
        let total = data
            .get("total_count")
            .and_then(Value::as_u64)
            .unwrap_or(games.len() as u64);
        LibraryPage {
            games,
            total,
            offset,
            limit,
        }
    }

    /// Searches the library by name (or app id when requested).
    pub fn search_library(&self, query: &str, limit: u64, search_by_appid: bool) -> Vec<GameInfo> {
        let mut params: Vec<(&str, String)> =
            vec![("q", query.to_string()), ("limit", limit.to_string())];
        if search_by_appid {
            params.push(("appid", "true".to_string()));
        }
        let url = with_query("/search", &params);
        let request = HttpRequest::get(url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("User-Agent", "SteaMidra/1.0")
            .timeout_ms(self.timeout_ms);
        let response = match self.send(&request) {
            Ok(response) => response,
            Err(err) => {
                (self.log)(&format!("Search failed: {err}"));
                return Vec::new();
            }
        };
        if matches!(response.status, 400 | 500 | 503) {
            (self.log)(&format!(
                "hubcap search api {} for q={:?}, skipping",
                response.status, query
            ));
            return Vec::new();
        }
        if !response.is_success() {
            (self.log)(&format!(
                "hubcap search status err {}: HTTP {}",
                response.status, response.status
            ));
            return Vec::new();
        }
        let Some(data) = response.json() else {
            (self.log)("Search failed: invalid JSON");
            return Vec::new();
        };
        let rows = if let Some(results) = data.get("results").and_then(Value::as_array) {
            results.clone()
        } else if let Some(array) = data.as_array() {
            array.clone()
        } else {
            Vec::new()
        };
        rows.iter().map(|row| game_from_row(row, false)).collect()
    }

    /// Lists all games with only ids and names.
    pub fn get_all_games(&self) -> Vec<GameInfo> {
        let response = match self.send(&self.request("/games")) {
            Ok(response) => response,
            Err(err) => {
                (self.log)(&format!("Failed to get all games: {err}"));
                return Vec::new();
            }
        };
        if !response.is_success() {
            (self.log)(&format!(
                "Failed to get all games: HTTP {}",
                response.status
            ));
            return Vec::new();
        }
        let Some(data) = response.json() else {
            (self.log)("Failed to get all games: invalid JSON");
            return Vec::new();
        };
        let rows = if let Some(array) = data.as_array() {
            array.clone()
        } else if let Some(games) = data.get("games").and_then(Value::as_array) {
            games.clone()
        } else {
            Vec::new()
        };
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let raw_id = row
                .get("game_id")
                .or_else(|| row.get("appid"))
                .cloned()
                .unwrap_or_else(|| Value::Number(0.into()));
            let text = value_text(Some(&raw_id));
            let Ok(app_id) = text.trim().parse::<u64>() else {
                (self.log)("Failed to get all games: invalid app id");
                return Vec::new();
            };
            let name = row
                .get("game_name")
                .or_else(|| row.get("name"))
                .map(|value| value_text(Some(value)))
                .unwrap_or_default();
            out.push(GameInfo {
                app_id,
                name,
                ..GameInfo::default()
            });
        }
        out
    }

    /// Returns cached or freshly fetched manifest status for an app.
    pub fn get_game_status(&mut self, app_id: u64, force_refresh: bool, now: f64) -> GameStatus {
        if !force_refresh
            && let Some(cached) = self.status_cache.get(&app_id)
            && now - cached.cached_at < STATUS_CACHE_TTL
        {
            return cached.clone();
        }
        let response = match self.send(&self.request(&format!("/status/{app_id}"))) {
            Ok(response) => response,
            Err(err) => {
                (self.log)(&format!("Failed to get status for {app_id}: {err}"));
                return GameStatus {
                    app_id,
                    status: "error".to_string(),
                    message: err.to_string(),
                    cached_at: 0.0,
                };
            }
        };
        if !response.is_success() {
            let message = format!("HTTP {}", response.status);
            (self.log)(&format!("Failed to get status for {app_id}: {message}"));
            return GameStatus {
                app_id,
                status: "error".to_string(),
                message,
                cached_at: 0.0,
            };
        }
        let Some(data) = response.json() else {
            let message = "invalid JSON".to_string();
            (self.log)(&format!("Failed to get status for {app_id}: {message}"));
            return GameStatus {
                app_id,
                status: "error".to_string(),
                message,
                cached_at: 0.0,
            };
        };
        let status = data
            .get("status")
            .map(|value| value_text(Some(value)))
            .unwrap_or_else(|| "unknown".to_string());
        let message = data
            .get("message")
            .map(|value| value_text(Some(value)))
            .unwrap_or_default();
        let status = GameStatus {
            app_id,
            status,
            message,
            cached_at: now,
        };
        self.status_cache.insert(app_id, status.clone());
        if self.status_cache.len() > STATUS_CACHE_MAX {
            let mut keys: Vec<(u64, f64)> = self
                .status_cache
                .iter()
                .map(|(id, entry)| (*id, entry.cached_at))
                .collect();
            keys.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            let drop_count = self.status_cache.len() / 2;
            for (key, _) in keys.into_iter().take(drop_count) {
                self.status_cache.remove(&key);
            }
        }
        status
    }

    /// Downloads a manifest blob.
    pub fn get_manifest(&self, app_id: u64) -> Option<Vec<u8>> {
        let response = match self.send(&self.request(&format!("/manifest/{app_id}"))) {
            Ok(response) => response,
            Err(err) => {
                (self.log)(&format!("Failed to download manifest for {app_id}: {err}"));
                return None;
            }
        };
        if !response.is_success() {
            (self.log)(&format!(
                "Failed to download manifest for {app_id}: HTTP {}",
                response.status
            ));
            return None;
        }
        Some(response.body)
    }

    /// Fetches the Lua script for an app.
    pub fn get_lua_content(&self, app_id: u64) -> Option<String> {
        let response = match self.send(&self.request(&format!("/lua/{app_id}"))) {
            Ok(response) => response,
            Err(err) => {
                (self.log)(&format!("Failed to get lua for {app_id}: {err}"));
                return None;
            }
        };
        if !response.is_success() {
            (self.log)(&format!(
                "Failed to get lua for {app_id}: HTTP {}",
                response.status
            ));
            return None;
        }
        Some(String::from_utf8_lossy(&response.body).into_owned())
    }

    /// Downloads a generated workshop manifest blob.
    pub fn get_workshop_manifest(&self, workshop_id: u64) -> Option<Vec<u8>> {
        let response =
            match self.send(&self.request(&format!("/generate/workshopmanifest/{workshop_id}"))) {
                Ok(response) => response,
                Err(err) => {
                    (self.log)(&format!(
                        "Failed to get workshop manifest for {workshop_id}: {err}"
                    ));
                    return None;
                }
            };
        if !response.is_success() {
            (self.log)(&format!(
                "Failed to get workshop manifest for {workshop_id}: HTTP {}",
                response.status
            ));
            return None;
        }
        Some(response.body)
    }

    /// Lists depot ids for an app via the generated manifest endpoint.
    pub fn get_game_depots(&self, app_id: u64) -> Vec<u64> {
        let response = match self.send(&self.request(&format!("/generate/manifest/{app_id}"))) {
            Ok(response) => response,
            Err(err) => {
                (self.log)(&format!("Morrenus depot list failed for {app_id}: {err}"));
                return Vec::new();
            }
        };
        if !response.is_success() {
            (self.log)(&format!(
                "Morrenus depot list failed for {app_id}: HTTP {}",
                response.status
            ));
            return Vec::new();
        }
        let Some(data) = response.json() else {
            (self.log)(&format!(
                "Morrenus depot list failed for {app_id}: invalid JSON"
            ));
            return Vec::new();
        };
        let values = if let Some(array) = data.as_array() {
            array.clone()
        } else if let Some(depots) = data.get("depots").and_then(Value::as_array) {
            depots.clone()
        } else if let Some(depots) = data.get("depot_ids").and_then(Value::as_array) {
            depots.clone()
        } else {
            Vec::new()
        };
        values
            .iter()
            .filter_map(|value| {
                let text = match value {
                    Value::String(text) => text.clone(),
                    Value::Number(number) => number.to_string(),
                    _ => return None,
                };
                if digits_only(&text) {
                    text.parse::<u64>().ok()
                } else {
                    None
                }
            })
            .collect()
    }

    /// Fetches the account usage stats object.
    pub fn get_user_stats(&self) -> Option<Value> {
        let response = match self.send(&self.request("/user/stats")) {
            Ok(response) => response,
            Err(err) => {
                (self.log)(&format!("Failed to get user stats: {err}"));
                return None;
            }
        };
        if !response.is_success() {
            (self.log)(&format!(
                "Failed to get user stats: HTTP {}",
                response.status
            ));
            return None;
        }
        match response.json() {
            Some(value) => Some(value),
            None => {
                (self.log)("Failed to get user stats: invalid JSON");
                None
            }
        }
    }
}

/// Validates an API key, returning `(ok, reason)` where reason is `""`,
/// `"invalid"`, `"server"` or `"network"`.
pub fn validate_api_key(
    http: &dyn HttpClient,
    api_key: &str,
    log: &dyn Fn(&str),
) -> (bool, &'static str) {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return (false, "invalid");
    }
    let client = StoreApiClient::new(http, trimmed, 8.0, |line| log(line));
    client.test_api_key()
}

/// Parses the show-software setting the same way as the rest of the app.
pub fn coerce_show_software(raw: Option<&Value>) -> bool {
    match raw {
        None | Some(Value::Null) => false,
        Some(Value::String(text)) if text.is_empty() => false,
        Some(Value::Bool(flag)) => *flag,
        Some(other) => {
            let text = value_text(Some(other));
            !matches!(
                text.trim().to_lowercase().as_str(),
                "false" | "0" | "no" | "off"
            )
        }
    }
}

fn coerce_show_software_rmpv(raw: Option<&rmpv::Value>) -> bool {
    match raw {
        None | Some(rmpv::Value::Nil) => false,
        Some(rmpv::Value::String(text)) if text.as_str() == Some("") => false,
        Some(rmpv::Value::Boolean(flag)) => *flag,
        Some(rmpv::Value::String(text)) => {
            let lower = text.as_str().unwrap_or("").trim().to_lowercase();
            !matches!(lower.as_str(), "false" | "0" | "no" | "off")
        }
        Some(rmpv::Value::Integer(number)) => !matches!(number.as_i64(), Some(0)),
        Some(_) => true,
    }
}

/// Filters store entries according to the show-software flag.
pub fn list_games(entries: &[Value], show_software: bool) -> Vec<Value> {
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        if !show_software
            && entry
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("software"))
        {
            continue;
        }
        out.push(entry.clone());
    }
    out
}

/// Filters store entries using the persisted `store_show_software` setting.
pub fn list_games_for_settings(entries: &[Value], settings: Option<&SettingsStore>) -> Vec<Value> {
    let show_software = settings
        .and_then(|store| store.get("store_show_software").ok().flatten())
        .as_ref()
        .is_some_and(|value| coerce_show_software_rmpv(Some(value)));
    list_games(entries, show_software)
}
