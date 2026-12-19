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

//! Client-side Lua building for the free providers.
//!
//! Port of the trionine branch of `get_freelua` in `sff/lua/endpoints.py`:
//! steamcmd appinfo supplies the depot list and manifest GIDs, the depot-key
//! dump supplies the keys, and the result is a keyed Lua file. Sorting matches
//! Python's `sorted(str(d) ...)`, i.e. lexicographic on depot id strings.

use serde_json::Value;

use crate::depot_keys::DepotKeys;

/// Result of building a trionine Lua: file text and the manifest pins it
/// carries (for seeding `depotcache`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrionineLua {
    /// Full Lua file contents, newline terminated.
    pub text: String,
    /// `(depot_id, gid)` pairs written as `setManifestid` lines.
    pub pins: Vec<(String, String)>,
}

/// Sorted numeric depot ids declared under `info.depots`, string-sorted.
pub fn trionine_depot_ids(info: &Value) -> Vec<String> {
    let Some(depots) = info.get("depots").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = depots
        .keys()
        .filter(|key| is_digits(key))
        .cloned()
        .collect();
    ids.sort();
    ids
}

/// Builds the keyed Lua text from steamcmd appinfo and depot keys. Returns
/// `None` when no depot produced an `addappid(...,0,"key")` line.
pub fn build_trionine_lua(app_id: &str, info: &Value, keys: &DepotKeys) -> Option<TrionineLua> {
    let depots = trionine_depot_ids(info);
    let depots_info = info.get("depots").and_then(Value::as_object);
    let mut lines = vec![format!("addappid({app_id})")];
    let mut pins = Vec::new();
    if !keys.is_empty() {
        for depot_id in &depots {
            let Some(key) = keys.get(depot_id) else {
                continue;
            };
            if key.is_empty() {
                continue;
            }
            lines.push(format!("addappid({depot_id},0,\"{key}\")"));
            let gid = depots_info
                .and_then(|map| map.get(depot_id))
                .and_then(|depot| depot.get("manifests"))
                .and_then(|manifests| manifests.get("public"))
                .and_then(Value::as_object)
                .and_then(|public| public.get("gid"))
                .map(gid_string)
                .unwrap_or_default();
            if is_digits(&gid) {
                lines.push(format!("setManifestid({depot_id},\"{gid}\")"));
                pins.push((depot_id.clone(), gid));
            }
        }
        let listofdlc = info
            .get("extended")
            .and_then(|extended| extended.get("listofdlc"))
            .map(scalar_string)
            .unwrap_or_default();
        for dlc in listofdlc
            .split([',', ';'].as_slice())
            .flat_map(str::split_whitespace)
        {
            if is_digits(dlc) && dlc != app_id && !depots.iter().any(|depot| depot == dlc) {
                lines.push(format!("addappid({dlc})"));
            }
        }
    }
    if !lines.iter().any(|line| line.contains(",0,\"")) {
        return None;
    }
    Some(TrionineLua {
        text: format!("{}\n", lines.join("\n")),
        pins,
    })
}

fn is_digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn scalar_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

fn gid_string(value: &Value) -> String {
    match value {
        Value::Number(number) if number.as_f64() == Some(0.0) => String::new(),
        other => scalar_string(other),
    }
}
