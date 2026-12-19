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

//! Depotbox build-details URL building and response parsing.
//!
//! Pure half of `fetch_build_details` (`sff/lua/endpoints.py`); the HTTP call
//! and API key resolution stay with the caller.

use std::collections::BTreeMap;

use serde_json::Value;

/// Depot id -> manifest GID pins from a build-details response.
pub type BuildPins = BTreeMap<String, String>;

/// Builds the build-details URL for a numeric build id (`0` and ids longer
/// than 12 digits are rejected), trimming surrounding spaces first.
pub fn build_details_url(build_id: &str) -> Option<String> {
    let trimmed = build_id.trim();
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 12
        && trimmed != "0"
        && trimmed.bytes().all(|byte| byte.is_ascii_digit());
    if !valid {
        return None;
    }
    Some(format!(
        "https://depotbox.org/api/depotboxtool/v1/build-details?build_id={trimmed}"
    ))
}

/// Extracts the validated pins from a build-details JSON payload. Returns
/// `None` when the response failed or carries no valid pin.
pub fn parse_build_details_pins(data: &Value) -> Option<BuildPins> {
    let success = data
        .as_object()
        .is_some_and(|object| object.get("success").is_some_and(is_truthy));
    if !success {
        return None;
    }
    let entries = data.get("depots")?.as_array()?;
    let mut pins = BuildPins::new();
    for entry in entries {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let depot = entry.get("depot_id").map(scalar_string).unwrap_or_default();
        let manifest = entry
            .get("manifest_id")
            .map(scalar_string)
            .unwrap_or_default();
        let depot = depot.trim();
        let manifest = manifest.trim();
        if is_digits(depot) && is_digits(manifest) && depot.len() <= 12 && manifest.len() <= 22 {
            pins.insert(depot.to_string(), manifest.to_string());
        }
    }
    if pins.is_empty() { None } else { Some(pins) }
}

fn is_digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

fn scalar_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}
