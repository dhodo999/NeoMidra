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

//! On-disk depot-key cache helpers.
//!
//! Port of the file handling around `endpoints._trionine_depotkeys`: the
//! network fetch stays behind the caller's HTTP client, only parsing, age
//! gating and (de)serialization live here. The current time is injected so
//! tests stay deterministic.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Depot id -> decryption key map.
pub type DepotKeys = BTreeMap<String, String>;

/// Parses a depot-keys JSON document, keeping only non-empty string values.
/// Returns an empty map when the document is not a non-empty object.
pub fn parse_depotkeys_json(json_text: &str) -> DepotKeys {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json_text) else {
        return DepotKeys::new();
    };
    let Some(object) = value.as_object() else {
        return DepotKeys::new();
    };
    let mut keys = DepotKeys::new();
    for (depot, entry) in object {
        if let Some(key) = entry.as_str()
            && !key.is_empty()
        {
            keys.insert(depot.clone(), key.to_string());
        }
    }
    keys
}

/// Loads the cached depot keys when the cache file is younger than
/// `max_age_secs` relative to `now_secs`. Returns `None` when the file is
/// missing, stale, malformed or empty.
pub fn load_cached_depotkeys(path: &Path, max_age_secs: u64, now_secs: u64) -> Option<DepotKeys> {
    let mtime = file_mtime_secs(path)?;
    if now_secs.saturating_sub(mtime) >= max_age_secs {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let keys = parse_depotkeys_json(&text);
    if keys.is_empty() { None } else { Some(keys) }
}

/// Writes the depot keys as compact JSON, creating nothing above `path`.
pub fn save_cached_depotkeys(path: &Path, keys: &DepotKeys) -> Result<(), io::Error> {
    let encoded = serde_json::to_string(keys)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    std::fs::write(path, encoded)
}

/// Unix timestamp of a file's mtime, or `None` when unavailable.
pub fn file_mtime_secs(path: &Path) -> Option<u64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(
        modified
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or(0),
    )
}

/// Current unix timestamp in seconds.
pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}
