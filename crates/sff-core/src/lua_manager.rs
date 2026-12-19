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

//! Lua content parsing and pin/depot rewriting.
//!
//! Port of the pure functions in `sff/lua/manager.py`: `parse_lua_contents`,
//! `write_manifest_pins_to_lua` and `remove_depots_from_lua`. Interactive
//! prompts and downloads stay with the CLI layer.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

/// One `addappid(depot, pin, key)` pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LuaDepotPair {
    /// Depot id as text.
    pub depot_id: String,
    /// Depot decryption key (`""` for keyless entries).
    pub key: String,
}

/// Parsed Lua file summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLua {
    /// Base app id (filename stem or first `addappid`).
    pub app_id: String,
    /// Keyed depots followed by keyless depots.
    pub depots: Vec<LuaDepotPair>,
    /// `setManifestid(depot, "gid")` overrides.
    pub manifest_overrides: BTreeMap<String, String>,
    /// `addtoken(app, "token")` overrides.
    pub token_overrides: BTreeMap<String, String>,
}

fn cached_regex(
    cell: &'static OnceLock<Option<Regex>>,
    pattern: &'static str,
) -> Option<&'static Regex> {
    cell.get_or_init(|| Regex::new(pattern).ok()).as_ref()
}

/// Parses Lua contents into a [`ParsedLua`], returning `None` when there is
/// no `addappid` line or no keyed depot entry.
pub fn parse_lua_contents(contents: &str, path: Option<&Path>) -> Option<ParsedLua> {
    static GENERAL: OnceLock<Option<Regex>> = OnceLock::new();
    static NO_KEY: OnceLock<Option<Regex>> = OnceLock::new();
    static DEC_KEY: OnceLock<Option<Regex>> = OnceLock::new();
    static SET_MANIFEST: OnceLock<Option<Regex>> = OnceLock::new();
    static ADD_TOKEN: OnceLock<Option<Regex>> = OnceLock::new();

    let general = cached_regex(&GENERAL, r"(?m)^\s*addappid\s*\(\s*(\d+)")?;
    let any_addappid = general.captures(contents)?;
    let no_key = cached_regex(&NO_KEY, r"(?m)^\s*addappid\s*\(\s*(\d+)\s*\)")?;
    let dec_key = cached_regex(
        &DEC_KEY,
        r#"(?m)^\s*addappid\s*\(\s*(\d+)\s*,\s*\d\s*,\s*(?:"|')([^"'\s]+)(?:"|')\s*\)"#,
    )?;
    let set_manifest = cached_regex(
        &SET_MANIFEST,
        r#"(?m)^\s*setManifestid\s*\(\s*(\d+)\s*,\s*["'](\d+)["']\s*(?:,\s*\d+\s*)?\)"#,
    )?;
    let add_token = cached_regex(
        &ADD_TOKEN,
        r#"(?m)^\s*addtoken\s*\(\s*(\d+)\s*,\s*["']([^"']+)["']\s*\)"#,
    )?;

    let keyless_ids: Vec<String> = no_key
        .captures_iter(contents)
        .filter_map(|caps| caps.get(1).map(|m| m.as_str().to_string()))
        .collect();
    let keyed: Vec<LuaDepotPair> = dec_key
        .captures_iter(contents)
        .filter_map(|caps| {
            Some(LuaDepotPair {
                depot_id: caps.get(1)?.as_str().to_string(),
                key: caps.get(2)?.as_str().to_string(),
            })
        })
        .collect();
    if keyed.is_empty() {
        return None;
    }

    let stem = path
        .and_then(|path| path.file_stem())
        .and_then(|stem| stem.to_str())
        .unwrap_or("")
        .to_string();
    let app_id = if !stem.is_empty() && stem.chars().all(|ch| ch.is_ascii_digit()) {
        stem
    } else if let Some(first) = keyless_ids.first() {
        first.clone()
    } else {
        any_addappid
            .get(1)
            .map(|m| m.as_str().to_string())
            .unwrap_or_default()
    };

    let mut depots = keyed;
    depots.extend(keyless_ids.into_iter().map(|depot_id| LuaDepotPair {
        depot_id,
        key: String::new(),
    }));

    let manifest_overrides = set_manifest
        .captures_iter(contents)
        .filter_map(|caps| {
            Some((
                caps.get(1)?.as_str().to_string(),
                caps.get(2)?.as_str().to_string(),
            ))
        })
        .collect();
    let token_overrides = add_token
        .captures_iter(contents)
        .filter_map(|caps| {
            Some((
                caps.get(1)?.as_str().to_string(),
                caps.get(2)?.as_str().to_string(),
            ))
        })
        .collect();

    Some(ParsedLua {
        app_id,
        depots,
        manifest_overrides,
        token_overrides,
    })
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|ch| ch.is_ascii_digit())
}

/// Rewrites `setManifestid` pins in a Lua file for selected depots, dropping
/// commented-out pins and inserting missing ones next to keyed `addappid`
/// lines or at the end. Returns the number of depots written.
pub fn write_manifest_pins_to_lua(path: &Path, pins: &[(String, String)]) -> usize {
    static COMMENTED: OnceLock<Option<Regex>> = OnceLock::new();
    static LINE_PIN: OnceLock<Option<Regex>> = OnceLock::new();
    static KEYED_ADDAPPID: OnceLock<Option<Regex>> = OnceLock::new();

    let comments = cached_regex(&COMMENTED, r"(?i)^\s*--\s*setManifestid\s*\(");
    let line_pin = cached_regex(
        &LINE_PIN,
        r#"(?i)^(\s*)setManifestid\s*\(\s*(\d+)\s*,\s*["']\d+["']\s*(?:,\s*\d+\s*)?\)\s*$"#,
    );
    let keyed_addappid = cached_regex(
        &KEYED_ADDAPPID,
        r#"(?i)addappid\s*\(\s*(\d+)\s*,\s*\d\s*,\s*["']\S+["']\s*\)"#,
    );
    let (Some(comments), Some(line_pin), Some(keyed_addappid)) =
        (comments, line_pin, keyed_addappid)
    else {
        return 0;
    };

    let selected: BTreeMap<String, String> = pins
        .iter()
        .filter(|(depot, gid)| is_digits(depot) && is_digits(gid))
        .map(|(depot, gid)| (depot.clone(), gid.clone()))
        .collect();
    if selected.is_empty() {
        return 0;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        return 0;
    };
    let lines: Vec<&str> = text.lines().collect();

    let mut existing_pin_depots: HashSet<String> = HashSet::new();
    for line in &lines {
        if comments.is_match(line) {
            continue;
        }
        if let Some(caps) = line_pin.captures(line)
            && let Some(depot) = caps.get(2)
        {
            existing_pin_depots.insert(depot.as_str().to_string());
        }
    }

    let mut rewritten: Vec<String> = Vec::new();
    let mut written: HashSet<String> = HashSet::new();
    for line in &lines {
        if comments.is_match(line) {
            continue;
        }
        if let Some(caps) = line_pin.captures(line) {
            let indent = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let depot = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            if let Some(gid) = selected.get(depot) {
                if written.insert(depot.to_string()) {
                    rewritten.push(format!("{indent}setManifestid({depot}, \"{gid}\")"));
                }
            } else {
                rewritten.push((*line).to_string());
            }
            continue;
        }
        rewritten.push((*line).to_string());
        if let Some(caps) = keyed_addappid.captures(line) {
            let Some(depot) = caps.get(1).map(|m| m.as_str()) else {
                continue;
            };
            if let Some(gid) = selected.get(depot)
                && !existing_pin_depots.contains(depot)
                && written.insert(depot.to_string())
            {
                rewritten.push(format!("setManifestid({depot}, \"{gid}\")"));
            }
        }
    }
    let mut remaining: Vec<&String> = selected
        .keys()
        .filter(|depot| !written.contains(*depot))
        .collect();
    remaining.sort_by_key(|depot| depot.parse::<u64>().unwrap_or(u64::MAX));
    for depot in remaining {
        if let Some(gid) = selected.get(depot) {
            rewritten.push(format!("setManifestid({depot}, \"{gid}\")"));
            written.insert(depot.clone());
        }
    }

    let new_text = format!("{}\n", rewritten.join("\n").trim_end());
    if new_text != text {
        let _ = std::fs::write(path, new_text);
    }
    written.len()
}

/// Removes `addappid`/`setManifestid` lines for the given depot ids from a
/// Lua file. Returns the number of lines removed.
pub fn remove_depots_from_lua(path: &Path, depot_ids: &[String]) -> usize {
    static DEPOT_LINE: OnceLock<Option<Regex>> = OnceLock::new();
    let Some(pattern) = cached_regex(
        &DEPOT_LINE,
        r"^\s*(?:set[Mm]anifestid|addappid)\s*\(\s*(\d+)\b",
    ) else {
        return 0;
    };
    if depot_ids.is_empty() || !path.exists() {
        return 0;
    }
    let ids: HashSet<&str> = depot_ids.iter().map(String::as_str).collect();
    let text = std::fs::read(path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    let mut kept: Vec<&str> = Vec::new();
    let mut removed = 0;
    for line in text.split('\n') {
        if let Some(caps) = pattern.captures(line)
            && caps
                .get(1)
                .is_some_and(|depot| ids.contains(depot.as_str()))
        {
            removed += 1;
            continue;
        }
        kept.push(line);
    }
    if removed > 0 {
        let joined = format!("{}\n", kept.join("\n").trim_end());
        let _ = std::fs::write(path, joined);
    }
    removed
}

/// Backs up a Lua source into `<saved_lua>/<app_id>.lua`.
pub fn backup_lua_file(saved_lua: &Path, app_id: &str, lua_path: &Path, contents: &str) -> bool {
    let target = saved_lua.join(format!("{app_id}.lua"));
    if let Some(parent) = target.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    let is_zip = lua_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
    if is_zip {
        return std::fs::write(&target, contents).is_ok();
    }
    if lua_path == target {
        return true;
    }
    if let (Ok(a), Ok(b)) = (
        std::fs::canonicalize(lua_path),
        std::fs::canonicalize(&target),
    ) && a == b
    {
        return true;
    }
    std::fs::copy(lua_path, target).is_ok()
}
