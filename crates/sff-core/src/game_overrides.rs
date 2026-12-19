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

//! LetUpdate override Lua files in `config/stplug-in`.
//!
//! Port of `sff/game/update_prompt_override.py` (global
//! `00_LetUpdate_override.lua`) and `sff/game/let_update_override.py`
//! (per-game override plus the `game_update_override` JSON setting). The
//! scripts and templates are byte-identical to the predecessor.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::settings::SettingsStore;

/// Global override file name dropped into `stplug-in`.
pub const OVERRIDE_FILENAME: &str = "00_LetUpdate_override.lua";
/// Settings key holding `{appid: bool}` for per-game overrides.
pub const GAME_UPDATE_OVERRIDE_SETTING: &str = "game_update_override";

const GLOBAL_TEMPLATE: &str = r#"-- 00_LetUpdate_override.lua
-- Tells LumaCore which depots auto-update. Depots IN this list
-- call skipmanifestpin so the fallback scanner skips them and
-- Steam pulls the latest manifest. Depots NOT in this list keep
-- their setManifestid pins (locked to a specific version).
--
-- STEAMIDRA_EXCLUDED_DEPOTS: __DEPOT_JSON__
--
-- Managed by SteaMidra. Toggle in Settings to remove.

local original_setManifestid = _originals and (_originals.setManifestid or _originals.setmanifestid) or setManifestid

local auto_update_depots = {
__DEPOT_LINES__
}

local function should_auto_update(depot_id)
    local numeric_id = tonumber(depot_id)
    return numeric_id ~= nil and auto_update_depots[numeric_id] == true
end

local function route_set_manifest(depot_id, manifest_id, size)
    if should_auto_update(depot_id) then
        if skipmanifestpin then skipmanifestpin(depot_id) end
        return nil
    end
    if original_setManifestid then
        return original_setManifestid(depot_id, manifest_id, size)
    end
    return nil
end

function setManifestid(depot_id, manifest_id, size)
    return route_set_manifest(depot_id, manifest_id, size)
end

function setmanifestid(depot_id, manifest_id, size)
    return route_set_manifest(depot_id, manifest_id, size)
end
"#;

const PER_GAME_SCRIPT_BODY: &str = r#"-- LumaCore per-game LetUpdate override (managed by SteaMidra)
-- Wraps setManifestid so the user-supplied gid still lands but Steam keeps
-- treating the depot as updatable. Lets the library "Update" button stay
-- visible for games yall want to track.
local original_setManifestid = _originals and _originals.setManifestid or setManifestid
local original_setmanifestid = _originals and _originals.setmanifestid or setmanifestid

local function _route(depotId, gidStr, sizeArg)
    local fn = original_setManifestid or original_setmanifestid
    if fn then
        return fn(depotId, gidStr, sizeArg)
    end
end

function setManifestid(depotId, gidStr, sizeArg)
    return _route(depotId, gidStr, sizeArg)
end

function setmanifestid(depotId, gidStr, sizeArg)
    return _route(depotId, gidStr, sizeArg)
end
"#;

/// Renders the global override Lua with sorted, deduplicated depot ids.
pub fn render_override_body(excluded_depots: &[i64]) -> String {
    let mut ids: Vec<i64> = excluded_depots.to_vec();
    ids.sort_unstable();
    ids.dedup();
    let depot_json = serde_json::to_string(&ids).unwrap_or_else(|_| "[]".to_string());
    let depot_lines = if ids.is_empty() {
        "    -- empty means every setManifestid call is skipped".to_string()
    } else {
        ids.iter()
            .map(|depot| format!("    [{depot}] = true,"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    GLOBAL_TEMPLATE
        .replace("__DEPOT_JSON__", &depot_json)
        .replace("__DEPOT_LINES__", &depot_lines)
}

fn override_path(steam_path: &Path) -> PathBuf {
    steam_path
        .join("config")
        .join("stplug-in")
        .join(OVERRIDE_FILENAME)
}

/// Installs the global override with every depot pinned (no exclusions).
pub fn install(steam_path: &Path) -> bool {
    install_with_exclusions(steam_path, &[])
}

/// Installs the global override, marking `excluded_depots` for auto-update.
pub fn install_with_exclusions(steam_path: &Path, excluded_depots: &[i64]) -> bool {
    let target = override_path(steam_path);
    let Some(parent) = target.parent() else {
        return false;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return false;
    }
    std::fs::write(&target, render_override_body(excluded_depots)).is_ok()
}

/// Removes the global override; absent counts as success.
pub fn remove(steam_path: &Path) -> bool {
    let target = override_path(steam_path);
    if !target.exists() {
        return true;
    }
    std::fs::remove_file(&target).is_ok()
}

/// Installs or removes the global override to match a settings toggle.
pub fn apply_setting(steam_path: &Path, enabled: bool) -> bool {
    if enabled {
        install(steam_path)
    } else {
        remove(steam_path)
    }
}

/// Rewrites an old-format global override to the current template; returns
/// `false` when the file is missing or already current.
pub fn migrate_old_format(steam_path: &Path) -> bool {
    let target = override_path(steam_path);
    let Ok(text) = std::fs::read_to_string(&target) else {
        return false;
    };
    let is_old = !text.contains("skipmanifestpin")
        && text.contains("should_keep_pin(depot_id) and original_setManifestid");
    let has_old_name = text.contains("pinned_depots") && !text.contains("auto_update_depots");
    if !is_old && !has_old_name {
        return false;
    }
    install_with_exclusions(steam_path, &[])
}

fn value_as_depot_id(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Number(number) => number
            .as_i64()
            .filter(|id| *id >= 0)
            .map(|id| id.to_string()),
        serde_json::Value::String(text)
            if !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit()) =>
        {
            Some(text.clone())
        }
        _ => None,
    }
}

/// Reads the `STEAMIDRA_EXCLUDED_DEPOTS` list from the global override file.
pub fn get_excluded_depots(steam_path: &Path) -> BTreeSet<String> {
    let Ok(text) = std::fs::read_to_string(override_path(steam_path)) else {
        return BTreeSet::new();
    };
    for line in text.lines() {
        let Some(raw) = line
            .split_once("STEAMIDRA_EXCLUDED_DEPOTS:")
            .map(|(_, v)| v.trim())
        else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<serde_json::Value>(raw) else {
            return BTreeSet::new();
        };
        let Some(values) = parsed.as_array() else {
            return BTreeSet::new();
        };
        return values.iter().filter_map(value_as_depot_id).collect();
    }
    BTreeSet::new()
}

/// Path of the per-game override Lua (`stplug-in/<app_id>/...`).
pub fn per_game_override_path(steam_path: &Path, app_id: i64) -> PathBuf {
    steam_path
        .join("config")
        .join("stplug-in")
        .join(app_id.to_string())
        .join(OVERRIDE_FILENAME)
}

/// Path of the legacy per-game override (`stplug-in/<app_id>_LetUpdate_override.lua`).
pub fn legacy_override_path(steam_path: &Path, app_id: i64) -> PathBuf {
    steam_path
        .join("config")
        .join("stplug-in")
        .join(format!("{app_id}_LetUpdate_override.lua"))
}

/// Writes the per-game override script.
pub fn write_override(steam_path: &Path, app_id: i64) -> bool {
    let target = per_game_override_path(steam_path, app_id);
    let Some(parent) = target.parent() else {
        return false;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return false;
    }
    std::fs::write(&target, PER_GAME_SCRIPT_BODY).is_ok()
}

/// Removes both the per-game and legacy override files.
pub fn remove_override(steam_path: &Path, app_id: i64) -> bool {
    let mut ok = true;
    for path in [
        per_game_override_path(steam_path, app_id),
        legacy_override_path(steam_path, app_id),
    ] {
        if path.exists() && std::fs::remove_file(&path).is_err() {
            ok = false;
        }
    }
    ok
}

/// Loads the `{appid: enabled}` map from the settings store.
pub fn load_overrides(settings: &SettingsStore) -> BTreeMap<String, bool> {
    let Some(text) = settings
        .get(GAME_UPDATE_OVERRIDE_SETTING)
        .ok()
        .flatten()
        .and_then(|value| value.as_str().map(str::to_string))
    else {
        return BTreeMap::new();
    };
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&text) else {
        return BTreeMap::new();
    };
    let Some(object) = parsed.as_object() else {
        return BTreeMap::new();
    };
    object
        .iter()
        .filter_map(|(key, value)| value.as_bool().map(|flag| (key.clone(), flag)))
        .collect()
}

/// Persists the `{appid: enabled}` map as a JSON string setting.
pub fn save_overrides(settings: &SettingsStore, overrides: &BTreeMap<String, bool>) {
    if let Ok(json) = serde_json::to_string(overrides) {
        let _ = settings.set(GAME_UPDATE_OVERRIDE_SETTING, rmpv::Value::from(json));
    }
}

/// True when the per-game override is enabled for `app_id`.
pub fn is_enabled(settings: &SettingsStore, app_id: i64) -> bool {
    load_overrides(settings)
        .get(&app_id.to_string())
        .copied()
        .unwrap_or(false)
}

/// Flips the per-game toggle: writes or removes the Lua file and updates the
/// settings map.
pub fn set_enabled(
    settings: &SettingsStore,
    steam_path: &Path,
    app_id: i64,
    enabled: bool,
) -> bool {
    let mut overrides = load_overrides(settings);
    let key = app_id.to_string();
    let ok = if enabled {
        overrides.insert(key, true);
        write_override(steam_path, app_id)
    } else {
        overrides.remove(&key);
        remove_override(steam_path, app_id)
    };
    save_overrides(settings, &overrides);
    ok
}
