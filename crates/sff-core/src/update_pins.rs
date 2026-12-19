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

//! "Set Update" prompt override pins.
//!
//! Port of `sff/lua/update_pins.py`: discover Lua files with manifest pins,
//! comment/uncomment `setManifestid` lines, compute the global override's
//! auto-update depot exclusions and wrap a JSON request. The global override
//! writer is injected so tests stay filesystem-only.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{Value, json};

use crate::lua::redist_parent;

const SKIP_NAMES: [&str; 2] = ["00_letupdate_override.lua", "letupdate_override.lua"];

const REDIST_DEPOTS: [u64; 35] = [
    1004, 1005, 1006, 228500, 228980, 228981, 228982, 228983, 228984, 228985, 228986, 228987,
    228988, 228989, 228990, 229000, 229001, 229002, 229003, 229004, 229005, 229006, 229007, 229010,
    229011, 229012, 229020, 229021, 229030, 229031, 229032, 229033, 229040, 229060, 229080,
];

fn cached_regex(
    cell: &'static OnceLock<Option<Regex>>,
    pattern: &'static str,
) -> Option<&'static Regex> {
    cell.get_or_init(|| Regex::new(pattern).ok()).as_ref()
}

/// `<steam>/config/stplug-in` when the Steam root exists.
pub fn stplugin_root(steam_path: Option<&Path>) -> Option<PathBuf> {
    let root = steam_path?;
    if root.as_os_str().is_empty() || !root.is_dir() {
        return None;
    }
    Some(root.join("config").join("stplug-in"))
}

fn looks_like_game_lua(path: &Path) -> bool {
    let is_lua = path
        .extension()
        .is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("lua"));
    if !is_lua {
        return false;
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    !(SKIP_NAMES.contains(&name.as_str()) || name.contains("letupdate_override"))
}

fn read_text(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap_or_default();
    let stripped = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    match std::str::from_utf8(stripped) {
        Ok(text) => text.to_string(),
        Err(_) => String::from_utf8_lossy(stripped).into_owned(),
    }
}

fn appid_from_lua(path: &Path, text: &str) -> String {
    static ADDAPPID: OnceLock<Option<Regex>> = OnceLock::new();
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().trim().to_string())
        .unwrap_or_default();
    if !stem.is_empty() && stem.chars().all(|ch| ch.is_ascii_digit()) {
        return stem;
    }
    cached_regex(&ADDAPPID, r"(?i)addappid\s*\(\s*(\d+)")
        .and_then(|regex| regex.captures(text))
        .and_then(|caps| caps.get(1).map(|m| m.as_str().to_string()))
        .unwrap_or_default()
}

fn name_from_lua_comment(app_id: &str, text: &str) -> String {
    static COMMENT: OnceLock<Option<Regex>> = OnceLock::new();
    let Some(regex) = cached_regex(&COMMENT, r"(?i)addappid\s*\(\s*(\d+)[^)]*\)\s*--\s*(.+)")
    else {
        return String::new();
    };
    for caps in regex.captures_iter(text) {
        let Some(id) = caps.get(1) else {
            continue;
        };
        if id.as_str() != app_id {
            continue;
        }
        let Some(name) = caps.get(2).map(|m| m.as_str().trim()) else {
            continue;
        };
        let lower = name.to_lowercase();
        if !name.is_empty() && !lower.starts_with("depot ") && !lower.starts_with("shared from app")
        {
            return name.to_string();
        }
    }
    String::new()
}

fn count_pins(text: &str) -> (usize, usize) {
    static ACTIVE: OnceLock<Option<Regex>> = OnceLock::new();
    static COMMENTED: OnceLock<Option<Regex>> = OnceLock::new();
    let active_re = cached_regex(&ACTIVE, r"(?i)^(\s*)setManifestid\s*\(");
    let commented_re = cached_regex(&COMMENTED, r"(?i)^(\s*)--\s*(setManifestid\s*\()");
    let mut active = 0;
    let mut commented = 0;
    for line in text.lines() {
        if commented_re.is_some_and(|regex| regex.is_match(line)) {
            commented += 1;
        } else if active_re.is_some_and(|regex| regex.is_match(line)) {
            active += 1;
        }
    }
    (active, commented)
}

fn pin_depots(text: &str) -> Vec<String> {
    static PIN_DEPOT: OnceLock<Option<Regex>> = OnceLock::new();
    let Some(regex) = cached_regex(&PIN_DEPOT, r"(?i)^\s*(?:--\s*)?setManifestid\s*\(\s*(\d+)")
    else {
        return Vec::new();
    };
    let mut depots: BTreeSet<String> = BTreeSet::new();
    for line in text.lines() {
        if let Some(caps) = regex.captures(line)
            && let Some(depot) = caps.get(1)
        {
            depots.insert(depot.as_str().to_string());
        }
    }
    let mut sorted: Vec<String> = depots.into_iter().collect();
    sorted.sort_by_key(|depot| depot.parse::<u64>().unwrap_or(u64::MAX));
    sorted
}

/// One Lua file that carries manifest pins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinGame {
    /// App id from the filename stem or `addappid`.
    pub app_id: String,
    /// Display name (Lua comment or catalog lookup).
    pub name: String,
    /// Lua file path.
    pub path: String,
    /// True when every pin is commented out (game allowed to update).
    pub allow_update: bool,
    /// Active `setManifestid` count.
    pub active_pins: usize,
    /// Commented `setManifestid` count.
    pub commented_pins: usize,
    /// Depot ids referenced by pins, sorted numerically.
    pub pin_depots: Vec<String>,
}

fn collect_lua_files(root: &Path) -> Vec<PathBuf> {
    let mut top: Vec<PathBuf> = Vec::new();
    let mut sub: Vec<PathBuf> = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Ok(inner) = std::fs::read_dir(&path) {
                for child in inner.flatten() {
                    let child_path = child.path();
                    if child_path.is_file() {
                        sub.push(child_path);
                    }
                }
            }
        } else if path.is_file() {
            top.push(path);
        }
    }
    top.sort_by_key(|path| {
        path.file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    });
    sub.sort_by_key(|path| path.to_string_lossy().to_lowercase());
    top.extend(sub);
    top
}

/// Discovers pinned Lua files under `<steam>/config/stplug-in`.
pub fn discover_games(
    steam_path: Option<&Path>,
    name_lookup: &dyn Fn(&str) -> String,
) -> Vec<PinGame> {
    let Some(root) = stplugin_root(steam_path) else {
        return Vec::new();
    };
    if !root.is_dir() {
        return Vec::new();
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut games: Vec<PinGame> = Vec::new();
    for path in collect_lua_files(&root) {
        if !looks_like_game_lua(&path) {
            continue;
        }
        let text = read_text(&path);
        let app_id = appid_from_lua(&path, &text);
        if app_id.is_empty() || !seen.insert(app_id.clone()) {
            continue;
        }
        let (active, commented) = count_pins(&text);
        if active == 0 && commented == 0 {
            continue;
        }
        let allow_update = active == 0 && commented > 0;
        let comment_name = name_from_lua_comment(&app_id, &text);
        let fallback = if app_id.chars().all(|ch| ch.is_ascii_digit()) {
            let looked = name_lookup(&app_id);
            if looked.is_empty() {
                format!("App {app_id}")
            } else {
                looked
            }
        } else {
            String::new()
        };
        let name = if comment_name.is_empty() {
            fallback
        } else {
            comment_name
        };
        games.push(PinGame {
            app_id,
            name,
            path: path.to_string_lossy().into_owned(),
            allow_update,
            active_pins: active,
            commented_pins: commented,
            pin_depots: pin_depots(&text),
        });
    }
    games.sort_by_key(|game| game.name.to_lowercase());
    games
}

/// Comments out active pins (allow update) or uncomments commented pins.
/// Returns the rewritten text and number of changed lines.
pub fn rewrite_pin_lines(text: &str, allow_update: bool) -> (String, usize) {
    static ACTIVE: OnceLock<Option<Regex>> = OnceLock::new();
    static COMMENTED: OnceLock<Option<Regex>> = OnceLock::new();
    let active_re = cached_regex(&ACTIVE, r"(?i)^(\s*)setManifestid\s*\(");
    let commented_re = cached_regex(&COMMENTED, r"(?i)^(\s*)--\s*(setManifestid\s*\()");
    let mut changed = 0;
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        if allow_update {
            if commented_re.is_some_and(|regex| regex.is_match(line)) {
                out.push(line.to_string());
                continue;
            }
            if let Some(regex) = active_re
                && let Some(caps) = regex.captures(line)
                && let Some(indent) = caps.get(1)
            {
                let rest = &line[indent.end()..];
                out.push(format!("{}-- {rest}", indent.as_str()));
                changed += 1;
                continue;
            }
            out.push(line.to_string());
            continue;
        }
        if let Some(regex) = commented_re
            && let Some(caps) = regex.captures(line)
            && let Some(indent) = caps.get(1)
        {
            let rest = &line[indent.end()..];
            let cleaned = rest.trim_start_matches('-').trim_start();
            out.push(format!("{}{cleaned}", indent.as_str()));
            changed += 1;
            continue;
        }
        out.push(line.to_string());
    }
    let ending = if text.ends_with('\n') { "\n" } else { "" };
    (format!("{}{ending}", out.join("\n")), changed)
}

fn atomic_write(path: &Path, text: &str) {
    let tmp = path.with_file_name(format!(
        "{}.tmp",
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// Per-file error entry from a selection apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinError {
    /// App id (empty for the global override error).
    pub app_id: String,
    /// Path that failed.
    pub path: String,
    /// Error message.
    pub error: String,
}

/// Result of rewriting pins and installing the global override.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionResult {
    /// No errors occurred.
    pub ok: bool,
    /// Number of Lua files rewritten.
    pub changed_games: usize,
    /// Number of pin lines rewritten.
    pub changed_lines: usize,
    /// Global override written successfully.
    pub global_override: bool,
    /// Global override removed (always false here).
    pub global_override_removed: bool,
    /// Collected errors.
    pub errors: Vec<PinError>,
    /// Re-discovered games after the change.
    pub games: Vec<PinGame>,
}

impl SelectionResult {
    fn to_json(&self) -> Value {
        let games: Vec<Value> = self.games.iter().map(pin_game_to_json).collect();
        let errors: Vec<Value> = self
            .errors
            .iter()
            .map(|error| {
                json!({
                    "app_id": error.app_id,
                    "path": error.path,
                    "error": error.error,
                })
            })
            .collect();
        json!({
            "ok": self.ok,
            "changed_games": self.changed_games,
            "changed_lines": self.changed_lines,
            "global_override": self.global_override,
            "global_override_removed": self.global_override_removed,
            "errors": errors,
            "games": games,
        })
    }
}

/// Result of toggling one game's update permission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToggleResult {
    /// Success flag.
    pub ok: bool,
    /// Error message when `ok` is false.
    pub error: Option<String>,
    /// Target app id.
    pub target_app_id: String,
    /// Whether the target exists among pinned Lua files.
    pub target_found: bool,
    /// Whether the target allows updates after the change.
    pub target_allow_update: bool,
    /// Underlying selection result.
    pub selection: SelectionResult,
    /// Games after the change.
    pub games: Vec<PinGame>,
}

/// Applies `allow_updates` to the discovered games and installs/updates the
/// global override via `global_writer(steam_path, auto_update_depots) -> bool`.
pub fn apply_selection(
    steam_path: Option<&Path>,
    allow_update_app_ids: &[String],
    global_writer: &dyn Fn(Option<&Path>, &[String]) -> bool,
    name_lookup: &dyn Fn(&str) -> String,
) -> SelectionResult {
    let allowed: HashSet<String> = allow_update_app_ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty() && id.chars().all(|ch| ch.is_ascii_digit()))
        .collect();
    let games = discover_games(steam_path, name_lookup);
    let mut changed_games = 0;
    let mut changed_lines = 0;
    let errors: Vec<PinError> = Vec::new();
    for game in &games {
        let path = PathBuf::from(&game.path);
        let text = read_text(&path);
        let (new_text, lines) = rewrite_pin_lines(&text, allowed.contains(&game.app_id));
        if lines > 0 && new_text != text {
            atomic_write(&path, &new_text);
            changed_games += 1;
            changed_lines += lines;
        }
    }
    let mut auto_update_depots: BTreeSet<String> = BTreeSet::new();
    for game in &games {
        if !allowed.contains(&game.app_id) {
            continue;
        }
        for depot in &game.pin_depots {
            let Ok(value) = depot.parse::<u64>() else {
                continue;
            };
            let is_redist = REDIST_DEPOTS.contains(&value) || redist_parent(value).is_some();
            if !is_redist {
                auto_update_depots.insert(depot.clone());
            }
        }
    }
    let depots_sorted: Vec<String> = auto_update_depots.into_iter().collect();
    let global_ok = global_writer(steam_path, &depots_sorted);
    let games_after = discover_games(steam_path, name_lookup);
    SelectionResult {
        ok: errors.is_empty(),
        changed_games,
        changed_lines,
        global_override: global_ok,
        global_override_removed: false,
        errors,
        games: games_after,
    }
}

/// Sets one game's allow-update flag, keeping the other games' selections.
pub fn set_game_allow_update(
    steam_path: Option<&Path>,
    app_id: &str,
    allow_update: bool,
    global_writer: &dyn Fn(Option<&Path>, &[String]) -> bool,
    name_lookup: &dyn Fn(&str) -> String,
) -> ToggleResult {
    let target = app_id.trim().to_string();
    if target.is_empty() || !target.chars().all(|ch| ch.is_ascii_digit()) {
        return ToggleResult {
            ok: false,
            error: Some("invalid app_id".to_string()),
            target_app_id: target,
            target_found: false,
            target_allow_update: false,
            selection: SelectionResult {
                ok: false,
                changed_games: 0,
                changed_lines: 0,
                global_override: false,
                global_override_removed: false,
                errors: Vec::new(),
                games: Vec::new(),
            },
            games: Vec::new(),
        };
    }
    let games = discover_games(steam_path, name_lookup);
    let target_found = games.iter().any(|game| game.app_id == target);
    if !target_found {
        return ToggleResult {
            ok: false,
            error: Some("no pinned lua found for app_id".to_string()),
            target_app_id: target,
            target_found: false,
            target_allow_update: false,
            selection: SelectionResult {
                ok: false,
                changed_games: 0,
                changed_lines: 0,
                global_override: false,
                global_override_removed: false,
                errors: Vec::new(),
                games: Vec::new(),
            },
            games: Vec::new(),
        };
    }
    let mut selected: Vec<String> = games
        .iter()
        .filter(|game| game.allow_update && game.app_id.chars().all(|ch| ch.is_ascii_digit()))
        .map(|game| game.app_id.clone())
        .collect();
    if allow_update {
        if !selected.contains(&target) {
            selected.push(target.clone());
        }
    } else {
        selected.retain(|id| id != &target);
    }
    let selection = apply_selection(steam_path, &selected, global_writer, name_lookup);
    let games = selection.games.clone();
    ToggleResult {
        ok: selection.ok,
        error: None,
        target_app_id: target,
        target_found: true,
        target_allow_update: allow_update,
        selection,
        games,
    }
}

/// JSON wrapper around [`apply_selection`].
pub fn apply_selection_json(
    steam_path: Option<&Path>,
    payload_json: &str,
    global_writer: &dyn Fn(Option<&Path>, &[String]) -> bool,
    name_lookup: &dyn Fn(&str) -> String,
) -> String {
    let payload_text = if payload_json.trim().is_empty() {
        "{}"
    } else {
        payload_json
    };
    let payload: Value = match serde_json::from_str(payload_text) {
        Ok(value) => value,
        Err(err) => {
            return json!({"ok": false, "error": format!("Invalid request: {err}")}).to_string();
        }
    };
    let allow_updates = payload.get("allow_updates").cloned();
    let selected_values: Vec<Value> = match allow_updates {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items,
        Some(_) => {
            return json!({"ok": false, "error": "allow_updates must be a list"}).to_string();
        }
    };
    let selected: Vec<String> = selected_values
        .into_iter()
        .map(|value| match value {
            Value::String(text) => text,
            Value::Number(number) => number.to_string(),
            other => other.to_string(),
        })
        .collect();
    let result = apply_selection(steam_path, &selected, global_writer, name_lookup);
    result.to_json().to_string()
}

fn pin_game_to_json(game: &PinGame) -> Value {
    json!({
        "app_id": game.app_id,
        "name": game.name,
        "path": game.path,
        "allow_update": game.allow_update,
        "active_pins": game.active_pins,
        "commented_pins": game.commented_pins,
        "pin_depots": game.pin_depots,
    })
}

/// Exported map view for callers that need the JSON shape of discovered games.
pub fn games_to_json(games: &[PinGame]) -> Value {
    Value::Array(games.iter().map(pin_game_to_json).collect())
}
