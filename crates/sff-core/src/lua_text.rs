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

//! Parsing and patching rendered Lua files.
//!
//! Port of the text helpers in `sff/lua/endpoints.py` (`_seed_missing_manifests`
//! pin scan, `_cached_lua_usable`, `_lua_missing_pins`) and the pure parts of
//! `sff/lua/dlc_appid_enricher.py` (`_existing_addappid_ids`, `_append_lines`).
//! DLC classification (`ParsedDLC` / `DLCTypes`) stays with the provider walk
//! that owns it.

use std::collections::BTreeSet;
use std::io;
use std::io::Write;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

/// Compiles one of the built-in patterns; failures are programming errors
/// covered by the integration tests.
#[allow(clippy::expect_used)]
fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("built-in lua pattern compiles")
}

static PIN_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r#"setManifestid\(\s*(\d+)\s*,\s*"?(\d+)"?\s*\)"#));
static KEYS_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"addappid\(\s*\d+\s*,\s*0\s*,"));
static ADDAPPID_RE: LazyLock<Regex> = LazyLock::new(|| {
    compile(
        r#"(?mi)^\s*addappid\s*\(\s*(\d+)\s*(?:,\s*[01]\s*,\s*["'][0-9a-fA-F]+["']\s*)?\)\s*(?:--.*)?\s*$"#,
    )
});

/// Extracts `(depot_id, gid)` from every `setManifestid(depot, "gid")` call,
/// in file order, duplicates included.
pub fn parse_manifest_pins(text: &str) -> Vec<(String, String)> {
    let mut pins = Vec::new();
    for captures in PIN_RE.captures_iter(text) {
        if let (Some(depot), Some(gid)) = (captures.get(1), captures.get(2)) {
            pins.push((depot.as_str().to_string(), gid.as_str().to_string()));
        }
    }
    pins
}

/// True when the Lua carries a keyed `addappid(depot, 0, "key")` line.
pub fn has_depot_keys(text: &str) -> bool {
    KEYS_RE.is_match(text)
}

/// Decides whether a saved Lua is complete enough to reuse, returning the
/// reason when it is not.
pub fn cached_lua_usable(lua_path: &Path, depotcache: Option<&Path>) -> (bool, String) {
    let Ok(bytes) = std::fs::read(lua_path) else {
        return (false, "unreadable".to_string());
    };
    let text = String::from_utf8_lossy(&bytes);
    if !has_depot_keys(&text) {
        return (false, "no depot keys".to_string());
    }
    if let Some(cache) = depotcache {
        for (depot, gid) in parse_manifest_pins(&text) {
            if !manifest_cached(cache, &depot, &gid) {
                return (false, format!("missing manifest {depot}_{gid}"));
            }
        }
    }
    (true, String::new())
}

/// Depot pins whose `.manifest` is absent from `depotcache`, only when the Lua
/// has real keys and a depotcache was supplied.
pub fn lua_missing_pins(lua_path: &Path, depotcache: Option<&Path>) -> Vec<(String, String)> {
    let Some(cache) = depotcache else {
        return Vec::new();
    };
    let Ok(bytes) = std::fs::read(lua_path) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    if !has_depot_keys(&text) {
        return Vec::new();
    }
    parse_manifest_pins(&text)
        .into_iter()
        .filter(|(depot, gid)| !manifest_cached(cache, depot, gid))
        .collect()
}

/// App ids already declared by `addappid(id)` or `addappid(id, 1, "key")`
/// lines, ignoring comments and malformed lines.
pub fn existing_addappid_ids(text: &str) -> BTreeSet<u64> {
    let mut ids = BTreeSet::new();
    for captures in ADDAPPID_RE.captures_iter(text) {
        if let Some(id) = captures
            .get(1)
            .and_then(|matched| matched.as_str().parse::<u64>().ok())
        {
            ids.insert(id);
        }
    }
    ids
}

/// Appends `addappid(<id>)` lines, adding a leading newline when the file does
/// not end with one. Returns how many lines were appended.
pub fn append_depotless_lines(lua_path: &Path, ids: &[u64]) -> Result<usize, io::Error> {
    if ids.is_empty() {
        return Ok(0);
    }
    let needs_newline = match std::fs::metadata(lua_path) {
        Ok(meta) if meta.len() > 0 => {
            let bytes = std::fs::read(lua_path)?;
            !bytes
                .last()
                .is_some_and(|byte| *byte == b'\n' || *byte == b'\r')
        }
        _ => false,
    };
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(lua_path)?;
    if needs_newline {
        file.write_all(b"\n")?;
    }
    for id in ids {
        writeln!(file, "addappid({id})")?;
    }
    Ok(ids.len())
}

/// Sorted DLC ids that are not already declared and are not the parent app.
pub fn missing_depotless_ids(
    depotless: &[u64],
    existing: &BTreeSet<u64>,
    parent_id: u64,
) -> Vec<u64> {
    let mut ids: Vec<u64> = depotless
        .iter()
        .copied()
        .filter(|id| *id != parent_id && !existing.contains(id))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn manifest_cached(depotcache: &Path, depot_id: &str, gid: &str) -> bool {
    depotcache
        .join(format!("{depot_id}_{gid}.manifest"))
        .exists()
}
