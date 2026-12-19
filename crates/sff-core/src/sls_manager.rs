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

//! Pure SLS manager helpers ported from `sff/app_injector/sls.py`.

use std::collections::BTreeSet;

use serde_json::Value;

/// Number of comma-separated DLC app ids in an app info payload.
pub fn dlc_count(app_info: &Value) -> usize {
    let Some(raw) = app_info
        .get("extended")
        .and_then(Value::as_object)
        .and_then(|extended| extended.get("listofdlc"))
    else {
        return 0;
    };
    if raw.is_null() {
        return 0;
    }
    let text = match raw {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        other => other.to_string(),
    };
    if text.is_empty() {
        return 0;
    }
    text.split(',')
        .filter(|part| !part.trim().is_empty())
        .count()
}

/// Numeric depot keys declared in an app info payload.
pub fn known_depot_ids(app_info: &Value) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    if let Some(depots) = app_info.get("depots").and_then(Value::as_object) {
        for key in depots.keys() {
            if !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_digit()) {
                ids.insert(key.clone());
            }
        }
    }
    ids
}

/// DLC ids and DlcData entries derived from a Lua app info payload.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DlcAdditions {
    /// Base app id followed by discovered DLC app ids.
    pub ids: Vec<i64>,
    /// Depot keys that must not be added as apps.
    pub known_depot_ids: BTreeSet<String>,
    /// `(base_app_id, dlc_app_id, dlc_name)` when the game has 64+ DLCs.
    pub dlc_data: Vec<(String, String, String)>,
}

fn parse_positiveish_id(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|float| float as i64)),
        Value::String(text) if !text.is_empty() => text.trim().parse::<i64>().ok(),
        Value::Bool(true) => Some(1),
        _ => None,
    }
}

/// Collects base/DLC ids and DlcData entries for an SLS Lua add.
pub fn collect_lua_dlc_additions(
    app_info: &Value,
    base_app_id: &str,
    provider: &dyn Fn(i64) -> Value,
) -> DlcAdditions {
    let mut ids: Vec<i64> = Vec::new();
    if let Ok(base) = base_app_id.trim().parse::<i64>() {
        ids.push(base);
    }
    let known = known_depot_ids(app_info);
    let use_dlc_data = dlc_count(app_info) >= 64;
    let base_name = app_info
        .get("common")
        .and_then(Value::as_object)
        .and_then(|common| common.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut dlc_data = Vec::new();
    if let Some(depots) = app_info.get("depots").and_then(Value::as_object) {
        for depot_meta in depots.values() {
            let Some(meta) = depot_meta.as_object() else {
                continue;
            };
            let Some(raw_dlc) = meta.get("dlcappid") else {
                continue;
            };
            let Some(dlc_id) = parse_positiveish_id(raw_dlc) else {
                continue;
            };
            if !ids.contains(&dlc_id) {
                ids.push(dlc_id);
            }
            if use_dlc_data {
                let info = provider(dlc_id);
                let mut dlc_name = info
                    .get("common")
                    .and_then(Value::as_object)
                    .and_then(|common| common.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if dlc_name.is_empty() {
                    dlc_name = meta
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                }
                if dlc_name.is_empty() {
                    dlc_name = base_name.clone();
                }
                dlc_data.push((base_app_id.to_string(), dlc_id.to_string(), dlc_name));
            }
        }
    }
    DlcAdditions {
        ids,
        known_depot_ids: known,
        dlc_data,
    }
}

/// Drops known depot ids from an id list while keeping the base app id.
pub fn filter_lua_dlc_ids(
    ids: &[i64],
    base_app_id: &str,
    known_depots: &BTreeSet<String>,
) -> Vec<i64> {
    ids.iter()
        .copied()
        .filter(|id| {
            let key = id.to_string();
            !(known_depots.contains(&key) && key != base_app_id)
        })
        .collect()
}

/// Parses space-separated numeric ids from a menu input line.
pub fn parse_ids_input(raw: &str) -> Vec<i64> {
    raw.split_whitespace()
        .filter(|token| !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_digit()))
        .filter_map(|token| token.parse::<i64>().ok())
        .collect()
}

/// Reads numeric `AdditionalApps` ids from an SLSsteam `config.yaml`.
/// Missing or invalid files yield an empty list (predecessor `get_local_ids`).
pub fn get_local_ids(config_path: &std::path::Path) -> Vec<i64> {
    let Some(data) = crate::yaml::YamlParser::new(config_path).read() else {
        return Vec::new();
    };
    let Some(entries) = data.get("AdditionalApps").and_then(Value::as_array) else {
        return Vec::new();
    };
    entries
        .iter()
        .filter_map(|entry| match entry {
            Value::Number(number) => number.as_i64(),
            Value::String(text) => text.trim().parse::<i64>().ok(),
            _ => None,
        })
        .collect()
}
