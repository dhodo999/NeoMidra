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

//! Named app-id registry for saved Lua files.
//!
//! Port of `sff/core/storage/named_ids.py`: reads/updates `names.json`,
//! backfills unknown saved-Lua app names through the injected lookup and
//! skips ids that are only depots referenced inside a Lua file.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use crate::lua_manager::parse_lua_contents;

fn read_registry(cache_file: &Path) -> BTreeMap<String, String> {
    let Ok(text) = std::fs::read_to_string(cache_file) else {
        return BTreeMap::new();
    };
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(&text)
    else {
        return BTreeMap::new();
    };
    map.into_iter()
        .filter_map(|(key, value)| match value {
            serde_json::Value::String(text) => Some((key, text)),
            _ => None,
        })
        .collect()
}

fn write_registry(cache_file: &Path, registry: &BTreeMap<String, String>) {
    if let Ok(text) = serde_json::to_string_pretty(registry) {
        let _ = std::fs::write(cache_file, text);
    }
}

fn saved_lua_ids(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "lua"))
        .filter_map(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .collect();
    ids.sort();
    ids
}

fn known_depot_ids(folder: &Path) -> HashSet<String> {
    let mut depot_ids = HashSet::new();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return depot_ids;
    };
    let mut paths: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "lua"))
        .collect();
    paths.sort();
    for path in paths {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Some(parsed) = parse_lua_contents(&text, Some(&path)) else {
            continue;
        };
        for depot in parsed.depots {
            if depot.depot_id != parsed.app_id {
                depot_ids.insert(depot.depot_id);
            }
        }
    }
    depot_ids
}

/// Loads `names.json` from `folder`, backfilling names for saved Lua files
/// through `name_lookup` (depot-only ids are skipped) and persisting when
/// anything changed. Creates `folder` when missing and returns an empty map.
pub fn get_named_ids(
    folder: &Path,
    name_lookup: &dyn Fn(&str) -> String,
) -> Result<BTreeMap<String, String>, String> {
    if !folder.is_dir() {
        std::fs::create_dir_all(folder).map_err(|err| err.to_string())?;
        return Ok(BTreeMap::new());
    }
    let cache_file = folder.join("names.json");
    let mut registry = read_registry(&cache_file);
    let depots = known_depot_ids(folder);
    let mut dirty = false;
    for disk_id in saved_lua_ids(folder) {
        if registry.contains_key(&disk_id) || depots.contains(&disk_id) {
            continue;
        }
        let name = name_lookup(&disk_id);
        registry.insert(disk_id, name);
        dirty = true;
    }
    if dirty {
        write_registry(&cache_file, &registry);
    }
    Ok(registry)
}
