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

//! Pure helpers for the Linux download flow ported from
//! `sff/linux/linux_download.py`. Interactive prompts and the DDMod process
//! stay with the CLI layer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;

use crate::lua_manager::LuaDepotPair;
use crate::yaml_config::{add_additional_app, add_app_token, add_dlc_data};

/// Game metadata passed to the Linux depot downloader and ACF writer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameData {
    /// Base app id string.
    pub appid: String,
    /// Display/store name.
    pub game_name: String,
    /// Sanitized install directory name.
    pub installdir: String,
    /// Live branch build id, or `"0"` when unknown.
    pub buildid: String,
    /// Depot id -> `{"key": "<hex>"}` map.
    pub depots: BTreeMap<String, BTreeMap<String, String>>,
    /// Depot id -> manifest GID map.
    pub manifests: BTreeMap<String, String>,
}

/// Extracts `setManifestid(depot, "gid")` pairs from Lua text.
pub fn parse_manifest_ids(lua_text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(pattern) = Regex::new(r#"setManifestid\s*\(\s*(\d+)\s*,\s*["']([0-9a-fA-F]+)["']\s*\)"#)
    else {
        return out;
    };
    for captures in pattern.captures_iter(lua_text) {
        if let (Some(depot), Some(gid)) = (captures.get(1), captures.get(2)) {
            out.insert(depot.as_str().to_string(), gid.as_str().to_string());
        }
    }
    out
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Indexes `depot_gid.manifest` files directly inside the staging folder.
pub fn manifests_from_staging(staging_dir: &Path) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(staging_dir) else {
        return result;
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext == "manifest")
        })
        .collect();
    files.sort();
    for file in files {
        let Some(stem) = file.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let Some((depot, gid)) = stem.split_once('_') else {
            continue;
        };
        if is_digits(depot) && is_digits(gid) {
            result.insert(depot.to_string(), gid.to_string());
        }
    }
    result
}

fn safe_install_dir(game_name: &str) -> String {
    let Ok(pattern) = Regex::new(r#"[<>:"/\\|?*]"#) else {
        return String::new();
    };
    pattern.replace_all(game_name, "_").trim().to_string()
}

fn value_truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        _ => false,
    }
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        other => other.to_string(),
    }
}

/// Builds the game metadata map consumed by the download flow.
pub fn build_game_data(
    app_id: &str,
    depots: &[LuaDepotPair],
    lua_manifest_overrides: &BTreeMap<String, String>,
    staging_dir: &Path,
    app_name_lookup: &dyn Fn(u64) -> Option<String>,
    app_info: Option<&Value>,
) -> GameData {
    let appid = app_id.to_string();
    let mut depot_map: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for depot in depots {
        depot_map.insert(
            depot.depot_id.clone(),
            BTreeMap::from([("key".to_string(), depot.key.clone())]),
        );
    }
    let mut manifests = manifests_from_staging(staging_dir);
    if manifests.is_empty() {
        manifests = lua_manifest_overrides.clone();
    }
    let game_name = app_id
        .parse::<u64>()
        .ok()
        .and_then(app_name_lookup)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| format!("App {appid}"));
    let safe_name = safe_install_dir(&game_name);
    let installdir = if safe_name.is_empty() {
        format!("App_{appid}")
    } else {
        safe_name
    };
    let build_value = app_info
        .and_then(|info| info.get("depots"))
        .and_then(|depots| depots.get("branches"))
        .and_then(|branches| branches.get("public"))
        .and_then(|public| public.get("buildid"));
    let buildid = match build_value {
        Some(value) if value_truthy(Some(value)) => value_text(value),
        _ => "0".to_string(),
    };
    GameData {
        appid,
        game_name,
        installdir,
        buildid,
        depots: depot_map,
        manifests,
    }
}

/// Formats depot picker entries `(label, depot_id)` for depots with keys.
pub fn format_depot_choices(depots: &[LuaDepotPair]) -> Vec<(String, String)> {
    depots
        .iter()
        .filter(|depot| !depot.key.is_empty())
        .map(|depot| {
            let prefix: String = depot.key.chars().take(12).collect();
            (
                format!("{} — {prefix}...", depot.depot_id),
                depot.depot_id.clone(),
            )
        })
        .collect()
}

fn manifest_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext == "manifest")
        })
        .collect();
    files.sort();
    files
}

/// Copies staged manifests into `<dest>/steamapps/depotcache` and removes the
/// temporary staging folder.
pub fn move_manifests_to_depotcache(
    dest_path: &Path,
    tmp_manifests: &Path,
    staging: &Path,
    print_fn: &dyn Fn(&str),
) {
    let depotcache = dest_path.join("steamapps").join("depotcache");
    let _ = std::fs::create_dir_all(&depotcache);
    if tmp_manifests.exists() {
        for file in manifest_files(tmp_manifests) {
            if let Some(name) = file.file_name() {
                let _ = std::fs::copy(&file, depotcache.join(name));
            }
        }
        let _ = std::fs::remove_dir_all(tmp_manifests);
    }
    if staging.exists() {
        for file in manifest_files(staging) {
            let Some(name) = file.file_name() else {
                continue;
            };
            let dest_file = depotcache.join(name);
            if !dest_file.exists() {
                let _ = std::fs::copy(&file, &dest_file);
            }
        }
    }
    print_fn(&format!(
        "Manifests placed in depotcache: {}",
        depotcache.display()
    ));
}

/// Adds the base app, optional token and (for 64+ DLCs) DlcData entries to an
/// SLSsteam config.
pub fn add_selected_depots_to_config(
    config_path: &Path,
    app_id: &str,
    selected_depots: &[String],
    token: Option<&str>,
    print_fn: &dyn Fn(&str),
) {
    let _ = add_additional_app(config_path, app_id, "");
    if let Some(token) = token
        && !token.is_empty()
    {
        let _ = add_app_token(config_path, app_id, token);
    }
    let dlcs: Vec<&String> = selected_depots
        .iter()
        .filter(|depot| depot.as_str() != app_id)
        .collect();
    if dlcs.len() > 64 {
        for dlc in &dlcs {
            let _ = add_dlc_data(config_path, app_id, dlc, "");
        }
        print_fn(&format!("Added {} DLCs to SLSsteam DlcData.", dlcs.len()));
    }
}
