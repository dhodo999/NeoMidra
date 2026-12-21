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

//! LumaCore injection helpers, update check and status banner state.
//!
//! Port of `sff/app_injector/lumacore.py`, `sff/lumacore/auto_setup.py` and
//! `sff/lumacore/status_banner.py`. Reading the installed DLL's PE version
//! resource is supplied by the caller (Windows API); the polling loop stays
//! with the GUI layer.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::http::{HttpClient, HttpRequest};

/// GitHub release API for LumaCore.
pub const LUMACORE_RELEASE_API: &str =
    "https://api.github.com/repos/drappula/LumaCore/releases/latest";

/// LumaCore's `stplug-in` Lua folder (`<steam>/config/stplug-in`).
pub fn stplug_in(steam_path: &Path) -> PathBuf {
    steam_path.join("config").join("stplug-in")
}

/// Numeric Lua stub ids already injected.
pub fn get_local_ids(steam_path: &Path) -> BTreeSet<i64> {
    let mut ids = BTreeSet::new();
    let folder = stplug_in(steam_path);
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return ids;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "lua") {
            continue;
        }
        if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
            && let Ok(id) = stem.parse::<i64>()
        {
            ids.insert(id);
        }
    }
    ids
}

/// Writes `addappid(<id>)` Lua stubs for ids not injected yet; returns how
/// many files were created.
pub fn add_ids(steam_path: &Path, ids: &[i64]) -> usize {
    let folder = stplug_in(steam_path);
    let _ = std::fs::create_dir_all(&folder);
    let mut changes = 0;
    for app_id in ids {
        let lua_path = folder.join(format!("{app_id}.lua"));
        if lua_path.exists() {
            continue;
        }
        if std::fs::write(&lua_path, format!("addappid({app_id})\n")).is_ok() {
            changes += 1;
        }
    }
    changes
}

/// Removes numeric `addappid` Lua stubs for the given ids; returns how many
/// existing files were deleted.
pub fn remove_ids(steam_path: &Path, ids: &[i64]) -> usize {
    let folder = stplug_in(steam_path);
    let mut removed = 0;
    for app_id in ids {
        let lua_path = folder.join(format!("{app_id}.lua"));
        if lua_path.is_file() && std::fs::remove_file(&lua_path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Parsed LumaCore release metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LumaCoreRelease {
    /// Normalised tag (e.g. `V12`).
    pub latest: String,
    /// Download URL of the release archive (empty when none matched).
    pub asset_url: String,
}

/// Reads `tag_name`/`assets` from the GitHub release JSON. A tag that is not
/// `V<digits>` yields `Err("unexpected tag format")`.
pub fn parse_latest_release(payload: &Value) -> Result<LumaCoreRelease, String> {
    let tag_name = payload
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let rest = tag_name.strip_prefix('V').unwrap_or("");
    if rest.is_empty() || !rest.chars().all(|ch| ch.is_ascii_digit()) {
        return Err("unexpected tag format".to_string());
    }
    let latest = tag_name.to_string();
    let mut asset_url = String::new();
    let assets: &[Value] = payload
        .get("assets")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    for asset in assets {
        let name = asset
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        if name == "release.zip" || name == "release.rar" {
            asset_url = asset
                .get("browser_download_url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            break;
        }
    }
    if asset_url.is_empty() {
        for asset in assets {
            let name = asset
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            if name.ends_with(".zip") {
                asset_url = asset
                    .get("browser_download_url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                break;
            }
        }
    }
    Ok(LumaCoreRelease { latest, asset_url })
}

/// Checks the latest LumaCore release. Returns `(installed, latest, error)`
/// where `latest` is empty on an unexpected tag and `"unknown"` on failure.
pub fn check_latest(
    http: &dyn HttpClient,
    _steam_path: &Path,
    installed_version: &str,
) -> (String, String, String) {
    let installed = installed_version.to_string();
    let request = HttpRequest::get(LUMACORE_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .timeout_ms(5_000);
    let response = match http.send(&request) {
        Ok(response) => response,
        Err(err) => return (installed, "unknown".to_string(), err.to_string()),
    };
    if !response.is_success() {
        return (
            installed,
            "unknown".to_string(),
            format!("HTTP status {}", response.status),
        );
    }
    let Some(payload) = response.json() else {
        return (
            installed,
            "unknown".to_string(),
            "invalid JSON response".to_string(),
        );
    };
    match parse_latest_release(&payload) {
        Ok(release) => (installed, release.latest, String::new()),
        Err(err) => (installed, String::new(), err),
    }
}

const REQUIRED_KEYS: [&str; 6] = [
    "build_id",
    "toml_found",
    "hooks_installed",
    "hooks_missed",
    "steamclient_sha",
    "steamui_sha",
];

const TOML_KEYS: [&str; 2] = ["steamclient", "steamui"];

/// Validates a `lumacore/status.json` payload.
pub fn validate_status(payload: &Value) -> bool {
    let Some(object) = payload.as_object() else {
        return false;
    };
    if !REQUIRED_KEYS.iter().all(|key| object.contains_key(*key)) {
        return false;
    }
    let Some(toml) = object.get("toml_found").and_then(Value::as_object) else {
        return false;
    };
    if !TOML_KEYS.iter().all(|key| toml.contains_key(*key)) {
        return false;
    }
    if !toml.values().all(Value::is_boolean) {
        return false;
    }
    if !object.get("hooks_installed").is_some_and(Value::is_i64) {
        return false;
    }
    for key in ["steamclient_sha", "steamui_sha"] {
        if !object.get(key).is_none_or(Value::is_string) {
            return false;
        }
    }
    true
}

/// Banner state derived from a valid status payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BannerState {
    /// Steam build is supported (both toml entries found); banner clears.
    Cleared,
    /// Unavailable/loading; carries the composed message.
    Unavailable(String),
}

/// Composes the banner text for a payload.
pub fn compose_status(payload: &Value) -> String {
    let build_id = payload
        .get("build_id")
        .map(|value| match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
        .unwrap_or_else(|| "?".to_string());
    let sc_sha = payload
        .get("steamclient_sha")
        .and_then(Value::as_str)
        .unwrap_or("");
    let sui_sha = payload
        .get("steamui_sha")
        .and_then(Value::as_str)
        .unwrap_or("");
    let sc_short: String = sc_sha.chars().take(12).collect();
    let sui_short: String = sui_sha.chars().take(12).collect();
    let reason = payload
        .get("diagnostic_reason")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut parts: Vec<String> = vec![format!("Steam build {build_id}")];
    if !sc_sha.is_empty() {
        parts.push(format!("steamclient: {sc_short}"));
    }
    if !sui_sha.is_empty() {
        parts.push(format!("steamui: {sui_short}"));
    }
    let mut no_cache = reason == "pattern-missing-no-cache";
    if let Some(pattern_status) = payload.get("pattern_status").and_then(Value::as_object) {
        for module in ["steamclient", "steamui"] {
            match pattern_status.get(module) {
                None => no_cache = true,
                Some(Value::Object(status)) => {
                    let source = status.get("source").and_then(Value::as_str).unwrap_or("");
                    if source.is_empty() || source == "none" {
                        no_cache = true;
                    }
                }
                Some(_) => {}
            }
        }
    }
    if no_cache {
        parts.push(
            "No cached LumaCore support data for this Steam build. Start Steam once with internet, downgrade Steam if possible, or report this build."
                .to_string(),
        );
    } else {
        parts.push(
            "LumaCore support data is still loading. Restart Steam after the fetch finishes, or report this build if it keeps happening."
                .to_string(),
        );
    }
    parts.join(" | ")
}

/// Validates and evaluates a status payload; `None` for invalid payloads.
pub fn evaluate_status(payload: &Value) -> Option<BannerState> {
    if !validate_status(payload) {
        return None;
    }
    let toml_ok = payload
        .get("toml_found")
        .and_then(|toml| toml.get("steamclient"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
        && payload
            .get("toml_found")
            .and_then(|toml| toml.get("steamui"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
    if toml_ok {
        Some(BannerState::Cleared)
    } else {
        Some(BannerState::Unavailable(compose_status(payload)))
    }
}
