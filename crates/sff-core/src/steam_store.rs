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
use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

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
