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

//! Steam Store HTTP helpers (no Steam client login).
//!
//! Port of `sff/network/steam_store.py` and `get_game_name` from
//! `sff/network/http_utils.py`. The per-DLC delay and CLI prompt fallback
//! stay with the caller.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::http::{HttpClient, HttpRequest};

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

/// Store API details URL for an app.
pub fn app_details_url(app_id: i64) -> String {
    format!("https://store.steampowered.com/api/appdetails?appids={app_id}&l=english")
}

/// Store community page URL for an app.
pub fn store_page_url(app_id: i64) -> String {
    format!("https://store.steampowered.com/app/{app_id}/")
}

fn store_get_json(http: &dyn HttpClient, url: &str) -> Option<Value> {
    let request = HttpRequest::get(url)
        .header("User-Agent", USER_AGENT)
        .timeout_ms(12_000);
    let response = http.send(&request).ok()?;
    if !response.is_success() {
        return None;
    }
    response.json()
}

/// Store app details (name and DLC ids).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StoreAppDetails {
    /// App/DLC name.
    pub name: String,
    /// Store header image URL (may include a versioned asset hash path).
    pub header_image: String,
    /// DLC app ids (digits only).
    pub dlc: Vec<i64>,
}

/// Fetches app details from the Steam Store API.
pub fn get_app_details(http: &dyn HttpClient, app_id: i64) -> Option<StoreAppDetails> {
    let data = store_get_json(http, &app_details_url(app_id))?;
    let app_data = data.get(app_id.to_string())?;
    let success = match app_data.get("success") {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        _ => false,
    };
    if !success
        || !app_data
            .as_object()
            .is_some_and(|map| map.contains_key("data"))
    {
        return None;
    }
    let inner = app_data.get("data")?;
    let name = inner
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let header_image = inner
        .get("header_image")
        .and_then(Value::as_str)
        .or_else(|| inner.get("capsule_image").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    let dlc = inner
        .get("dlc")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| match item {
                    Value::Number(number) => number.as_i64(),
                    Value::String(text) => {
                        if !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit()) {
                            text.parse().ok()
                        } else {
                            None
                        }
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    Some(StoreAppDetails {
        name,
        header_image,
        dlc,
    })
}

/// Base app name (falling back to `App <id>`) and DLC ids.
pub fn get_dlc_list(http: &dyn HttpClient, base_id: i64) -> Option<(String, Vec<i64>)> {
    let details = get_app_details(http, base_id)?;
    let name = if details.name.is_empty() {
        format!("App {base_id}")
    } else {
        details.name
    };
    Some((name, details.dlc))
}

/// Fetches DLC names one request per id; missing names become `DLC <id>`.
pub fn get_dlc_names(http: &dyn HttpClient, dlc_ids: &[i64]) -> BTreeMap<i64, String> {
    let mut result = BTreeMap::new();
    for app_id in dlc_ids {
        let name = get_app_details(http, *app_id)
            .map(|details| details.name)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("DLC {app_id}"));
        result.insert(*app_id, name);
    }
    result
}

/// Extracts the app name from a Steam store page `<title>`.
pub fn parse_store_title(html: &str) -> Option<String> {
    static TITLE: OnceLock<Option<Regex>> = OnceLock::new();
    let regex = TITLE
        .get_or_init(|| Regex::new(r"(?is)<title>\s*(.+)\s+(?:on|en)\s+Steam\s*</title>").ok());
    let regex = regex.as_ref()?;
    let captures = regex.captures(html)?;
    let mut name = captures.get(1)?.as_str().trim().to_string();
    if name.contains(" en ")
        && let Some(rest) = name.rsplit(" en ").next()
    {
        name = rest.trim().to_string();
    }
    if name.to_lowercase().starts_with("save ")
        && let Some((before, after)) = name.split_once(" on ")
        && before.trim().ends_with('%')
    {
        name = after.trim().to_string();
    }
    if name.is_empty() { None } else { Some(name) }
}

/// Fetches the app name from the Steam store page.
pub fn get_app_name_from_store(http: &dyn HttpClient, app_id: i64) -> Option<String> {
    let request = HttpRequest::get(store_page_url(app_id))
        .header("User-Agent", USER_AGENT)
        .timeout_ms(12_000);
    let response = http.send(&request).ok()?;
    if !response.is_success() {
        return None;
    }
    let html = String::from_utf8_lossy(&response.body).into_owned();
    parse_store_title(&html)
}

/// Resolves a game name: local metadata first, then the Store API.
pub fn get_game_name_with(
    local_name: Option<&str>,
    http: &dyn HttpClient,
    app_id: i64,
) -> Option<String> {
    if let Some(name) = local_name
        && !name.is_empty()
    {
        return Some(name.to_string());
    }
    let url = format!("https://store.steampowered.com/api/appdetails/?appids={app_id}");
    let data = store_get_json(http, &url)?;
    let name = data
        .get(app_id.to_string())
        .and_then(|app| app.get("data"))
        .and_then(|inner| inner.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())?;
    Some(name.to_string())
}

/// Official Steam Store item metadata resolved in bulk.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreItemInfo {
    /// Steam app id.
    #[serde(default)]
    pub app_id: i64,
    /// Official Steam Store name.
    #[serde(default)]
    pub name: String,
    /// Official header image URL.
    #[serde(default)]
    pub header_image: String,
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if keep {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// URL for the batched Steam Store `GetItems` endpoint.
pub fn store_items_url(app_ids: &[i64]) -> String {
    let payload = json!({
        "ids": app_ids.iter().map(|id| json!({"appid": id})).collect::<Vec<_>>(),
        "context": {"language": "english", "country_code": "US"},
        "data_request": {"include_assets": true}
    });
    format!(
        "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/?input_json={}",
        percent_encode(&payload.to_string())
    )
}

fn store_item_header(item: &Value, app_id: i64) -> String {
    let assets = item.get("assets");
    let format = assets
        .and_then(|value| value.get("asset_url_format"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let header = assets
        .and_then(|value| value.get("header"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !format.is_empty() && !header.is_empty() {
        let path = format.replace("${FILENAME}", header);
        return format!(
            "https://shared.steamstatic.com/store_item_assets/{}",
            path.trim_start_matches('/')
        );
    }
    if !header.is_empty() {
        return header.to_string();
    }
    format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{app_id}/header.jpg")
}

/// Fetches official names and header images for a batch of app ids from the
/// Steam Store `GetItems` endpoint. Network/parse failures yield a partial or
/// empty map so callers can fall back to cached data.
pub fn fetch_store_items_batch(
    http: &dyn HttpClient,
    app_ids: &[i64],
) -> BTreeMap<i64, StoreItemInfo> {
    let mut out = BTreeMap::new();
    let ids: Vec<i64> = app_ids.iter().copied().filter(|id| *id > 0).collect();
    for chunk in ids.chunks(50) {
        let request = HttpRequest::get(store_items_url(chunk))
            .header("User-Agent", USER_AGENT)
            .timeout_ms(15_000);
        let Ok(response) = http.send(&request) else {
            continue;
        };
        if !response.is_success() {
            continue;
        }
        let Some(data) = response.json() else {
            continue;
        };
        let Some(items) = data
            .get("response")
            .and_then(|r| r.get("store_items"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for item in items {
            let Some(app_id) = item.get("appid").and_then(Value::as_i64) else {
                continue;
            };
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if app_id <= 0 || name.is_empty() {
                continue;
            }
            out.insert(
                app_id,
                StoreItemInfo {
                    app_id,
                    name,
                    header_image: store_item_header(item, app_id),
                },
            );
        }
    }
    out
}

/// URL for the batched Steam Store `GetItems` platform request.
pub fn store_platforms_url(app_ids: &[i64]) -> String {
    let payload = json!({
        "ids": app_ids.iter().map(|id| json!({"appid": id})).collect::<Vec<_>>(),
        "context": {"language": "english", "country_code": "US"},
        "data_request": {
            "include_assets": false,
            "include_platforms": true,
            "include_basic_info": false,
            "include_release": false
        }
    });
    format!(
        "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/?input_json={}",
        percent_encode(&payload.to_string())
    )
}

/// Extracts sorted lowercase OS tags (`linux`, `macos`, `windows`) per app.
pub fn parse_store_platforms(data: &Value) -> BTreeMap<i64, Vec<String>> {
    let mut out = BTreeMap::new();
    let Some(items) = data
        .get("response")
        .and_then(|response| response.get("store_items"))
        .and_then(Value::as_array)
    else {
        return out;
    };
    for item in items {
        let Some(app_id) = item.get("appid").and_then(Value::as_i64) else {
            continue;
        };
        if app_id <= 0 {
            continue;
        }
        let platforms = item.get("platforms").and_then(Value::as_object);
        let mut tags = Vec::new();
        if let Some(platforms) = platforms {
            if platforms.get("windows").and_then(Value::as_bool) == Some(true) {
                tags.push("windows".to_string());
            }
            if platforms.get("mac").and_then(Value::as_bool) == Some(true) {
                tags.push("macos".to_string());
            }
            if platforms.get("steamos_linux").and_then(Value::as_bool) == Some(true)
                || platforms.get("linux").and_then(Value::as_bool) == Some(true)
            {
                tags.push("linux".to_string());
            }
        }
        tags.sort();
        tags.dedup();
        out.insert(app_id, tags);
    }
    out
}

/// Fetches platform tags for a batch of app ids via Store `GetItems`.
pub fn fetch_store_platforms_batch(
    http: &dyn HttpClient,
    app_ids: &[i64],
) -> BTreeMap<i64, Vec<String>> {
    let ids: Vec<i64> = app_ids.iter().copied().filter(|id| *id > 0).collect();
    let mut out = BTreeMap::new();
    for chunk in ids.chunks(50) {
        let request = HttpRequest::get(store_platforms_url(chunk))
            .header("User-Agent", USER_AGENT)
            .timeout_ms(8_000);
        let Ok(response) = http.send(&request) else {
            continue;
        };
        if !response.is_success() {
            continue;
        }
        let Some(data) = response.json() else {
            continue;
        };
        out.extend(parse_store_platforms(&data));
    }
    out
}

/// URL for the public Steam Store search endpoint.
pub fn store_search_url(term: &str) -> String {
    format!(
        "https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US",
        percent_encode(term.trim())
    )
}

/// Searches the official Steam Store for `term` and returns matching items
/// with official names and capsule images.
pub fn search_store(http: &dyn HttpClient, term: &str) -> Vec<StoreItemInfo> {
    let term = term.trim();
    if term.is_empty() {
        return Vec::new();
    }
    let request = HttpRequest::get(store_search_url(term))
        .header("User-Agent", USER_AGENT)
        .timeout_ms(15_000);
    let Ok(response) = http.send(&request) else {
        return Vec::new();
    };
    if !response.is_success() {
        return Vec::new();
    }
    let Some(data) = response.json() else {
        return Vec::new();
    };
    let Some(items) = data.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let Some(app_id) = item.get("id").and_then(Value::as_i64) else {
            continue;
        };
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if app_id <= 0 || name.is_empty() {
            continue;
        }
        let image = item
            .get("tiny_image")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        out.push(StoreItemInfo {
            app_id,
            name,
            header_image: if image.is_empty() {
                format!(
                    "https://shared.steamstatic.com/store_item_assets/steam/apps/{app_id}/header.jpg"
                )
            } else {
                image
            },
        });
    }
    out
}

/// Cache path for official store item metadata.
pub fn official_items_cache_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("official_store_items.json")
}

/// Loads the official name/header cache, returning an empty map when missing
/// or malformed.
pub fn load_official_items_cache(data_dir: &Path) -> BTreeMap<i64, StoreItemInfo> {
    let path = official_items_cache_path(data_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return BTreeMap::new();
    };
    serde_json::from_str::<BTreeMap<i64, StoreItemInfo>>(&text).unwrap_or_default()
}

/// Persists the official name/header cache.
pub fn save_official_items_cache(
    data_dir: &Path,
    items: &BTreeMap<i64, StoreItemInfo>,
) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let path = official_items_cache_path(data_dir);
    let text = serde_json::to_string(items).map_err(std::io::Error::other)?;
    std::fs::write(path, text)
}
