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

//! Lua source selection helpers.
//!
//! Port of the non-interactive parts of `sff/lua/choices.py`: saved-Lua
//! option listing, app id normalisation, Steam app list parsing and the
//! search line formatting used by fzf.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::Value;

fn first_digit_run(text: &str) -> Option<(usize, &str)> {
    let bytes = text.as_bytes();
    let mut start = None;
    for (index, byte) in bytes.iter().enumerate() {
        if byte.is_ascii_digit() {
            if start.is_none() {
                start = Some(index);
            }
        } else if let Some(begin) = start {
            return Some((begin, &text[begin..index]));
        }
    }
    start.map(|begin| (begin, &text[begin..]))
}

/// Saved Lua options as `(name, path)` pairs from the named-id registry.
pub fn saved_lua_options(
    saved_lua_dir: &Path,
    named_ids: &BTreeMap<String, String>,
) -> Vec<(String, PathBuf)> {
    named_ids
        .iter()
        .map(|(app_id, name)| (name.clone(), saved_lua_dir.join(format!("{app_id}.lua"))))
        .collect()
}

/// Normalises user text to an app id: digits after
/// `store.steampowered.com/app/` win when no earlier number exists,
/// otherwise the first digit run is used; `""` when there are no digits.
pub fn normalize_app_id(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let first = first_digit_run(text);
    let marker = "store.steampowered.com/app/";
    let marker_digits = text.find(marker).and_then(|position| {
        let rest_start = position + marker.len();
        let rest = &text[rest_start..];
        let digits_len = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits_len == 0 {
            None
        } else {
            Some((rest_start, &rest[..digits_len]))
        }
    });
    match (first, marker_digits) {
        (Some((first_pos, first_digits)), Some((marker_pos, marker_digits))) => {
            if marker_pos <= first_pos {
                marker_digits.to_string()
            } else {
                first_digits.to_string()
            }
        }
        (Some((_, first_digits)), None) => first_digits.to_string(),
        (None, Some((_, marker_digits))) => marker_digits.to_string(),
        (None, None) => String::new(),
    }
}

/// Empty input is valid; otherwise some digits (or a store link) must exist.
pub fn valid_app_id(text: &str) -> bool {
    text.is_empty() || !normalize_app_id(text).is_empty()
}

/// Formats Steam app list entries as `Name [ID=appid]` search lines.
pub fn app_search_lines(apps: &[Value]) -> Vec<String> {
    apps.iter()
        .map(|app| {
            let name = match app.get("name") {
                None => "UNKNOWN GAME".to_string(),
                Some(Value::String(text)) => text.clone(),
                Some(other) => other.to_string(),
            };
            let appid = match app.get("appid") {
                None => "None".to_string(),
                Some(Value::String(text)) => text.clone(),
                Some(Value::Number(number)) => number.to_string(),
                Some(other) => other.to_string(),
            };
            format!("{name} [ID={appid}]")
        })
        .collect()
}

/// Extracts the app id from a fzf selection line ending in `[ID=<digits>]`.
pub fn selected_app_id(selection: Option<&str>) -> Option<String> {
    let selection = selection?;
    if selection.is_empty() {
        return None;
    }
    static SELECTION: OnceLock<Option<Regex>> = OnceLock::new();
    let regex = SELECTION.get_or_init(|| Regex::new(r"\[ID=(\d+)\]$").ok());
    regex
        .as_ref()?
        .captures(selection)
        .and_then(|caps| caps.get(1).map(|m| m.as_str().to_string()))
}

/// Parsed `IStoreService/GetAppList` response page.
#[derive(Debug, Clone, PartialEq)]
pub struct SteamAppsPage {
    /// App entries.
    pub apps: Vec<Value>,
    /// Whether more pages are available.
    pub have_more: bool,
    /// Cursor for the next page.
    pub last_appid: Option<Value>,
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        _ => false,
    }
}

/// Parses one `/IStoreService/GetAppList/v1/` JSON page.
pub fn parse_steam_apps_response(response: &Value) -> SteamAppsPage {
    let inner = response.get("response");
    let apps = inner
        .and_then(|value| value.get("apps"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let have_more = truthy(inner.and_then(|value| value.get("have_more_results")));
    let last_appid = inner.and_then(|value| value.get("last_appid")).cloned();
    SteamAppsPage {
        apps,
        have_more,
        last_appid,
    }
}

/// Converts GitHub game-list fallback JSON (dict or list) into app entries.
pub fn fallback_apps_from_json(data: &Value) -> Vec<Value> {
    match data {
        Value::Object(map) => map
            .iter()
            .filter_map(|(key, value)| {
                if !key.is_empty() && key.chars().all(|ch| ch.is_ascii_digit()) {
                    let name = match value {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    };
                    Some(serde_json::json!({
                        "appid": key.parse::<i64>().unwrap_or(0),
                        "name": name,
                    }))
                } else {
                    None
                }
            })
            .collect(),
        Value::Array(items) => items
            .iter()
            .filter(|item| item.is_object() && item.get("appid").is_some())
            .cloned()
            .collect(),
        _ => Vec::new(),
    }
}

/// The Steam app list file is refreshed only when missing.
pub fn should_refresh_game_list(path: &Path) -> bool {
    !path.exists()
}
