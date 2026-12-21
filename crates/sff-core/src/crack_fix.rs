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

//! Crack-fix catalogue helpers.
//!
//! Port of `sff/game/crack_fix.py`: fetching the community `crackfiles.json`
//! list, matching game names, badge summaries, prompt labels, and the
//! select/confirm/download/extract orchestration with injected I/O hooks.
//! Password-protected ZIP / external archiver extraction stays with the CLI
//! and `online_fix` extraction helpers.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::http::{HttpClient, HttpRequest};

/// Raw GitHub URL of the crack-fix catalogue.
pub const CRACK_JSON_URL: &str =
    "https://raw.githubusercontent.com/KoriaPolis/CrakFiles/main/crackfiles.json";

/// Fetches the crack-fix catalogue; network or JSON errors yield an empty list.
pub fn fetch_crack_games(http: &dyn HttpClient) -> Vec<Value> {
    let request = HttpRequest::get(CRACK_JSON_URL);
    let Ok(response) = http.send(&request) else {
        return Vec::new();
    };
    if !response.is_success() {
        return Vec::new();
    }
    response
        .json()
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
}

fn game_name(game: &Value) -> String {
    game.get("name")
        .and_then(|name| name.as_str())
        .unwrap_or_default()
        .to_string()
}

/// Exact case-insensitive name matches first, then substring matches that are
/// not already in the exact list.
pub fn search_crack_games(query: &str, all_games: &[Value]) -> Vec<Value> {
    let query = query.trim().to_lowercase();
    let exact: Vec<&Value> = all_games
        .iter()
        .filter(|game| game_name(game).to_lowercase() == query)
        .collect();
    let mut results: Vec<Value> = exact.iter().map(|game| (*game).clone()).collect();
    for game in all_games {
        if query_matches_substring(&query, game) && !exact.contains(&game) {
            results.push(game.clone());
        }
    }
    results
}

fn query_matches_substring(query: &str, game: &Value) -> bool {
    game_name(game).to_lowercase().contains(query)
}

fn normalize_crack_name(value: &str) -> String {
    value
        .to_lowercase()
        .replace('\u{2019}', "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Finds a CrakFiles entry by exact normalized name or word-boundary prefix.
pub fn find_crack_entry(query: &str, all_games: &[Value]) -> Option<Value> {
    let target = normalize_crack_name(query);
    if target.is_empty() {
        return None;
    }
    for entry in all_games {
        if normalize_crack_name(&game_name(entry)) == target {
            return Some(entry.clone());
        }
    }
    for entry in all_games {
        let name = normalize_crack_name(&game_name(entry));
        if !name.is_empty() && target.starts_with(&name) {
            let rest = &target[name.len()..];
            let boundary = rest
                .chars()
                .next()
                .is_none_or(|first| !first.is_alphanumeric());
            if boundary {
                return Some(entry.clone());
            }
        }
    }
    None
}

/// Picks the preferred fix: Crack Only > Crack > CrackFix, preserving order
/// within the same rank; fixes without an `href` are ignored.
pub fn pick_crack_fix(entry: &Value) -> Option<Value> {
    let fixes: Vec<&Value> = entry
        .get("fixes")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|fix| {
                    fix.get("href")
                        .and_then(Value::as_str)
                        .is_some_and(|href| !href.is_empty())
                })
                .collect()
        })
        .unwrap_or_default();
    if fixes.is_empty() {
        return None;
    }
    let rank = |fix: &&Value| -> u8 {
        let badges: Vec<String> = fix
            .get("badges")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_lowercase)
                    .collect()
            })
            .unwrap_or_default();
        if badges.iter().any(|badge| badge == "crack only") {
            0
        } else if badges.iter().any(|badge| badge == "crack") {
            1
        } else if badges.iter().any(|badge| badge == "crackfix") {
            2
        } else {
            3
        }
    };
    let mut sorted = fixes;
    sorted.sort_by_key(rank);
    sorted.first().map(|fix| (*fix).clone())
}

/// Sorted comma-joined union of every fix's badges.
pub fn badge_summary(game: &Value) -> String {
    let mut badges: BTreeSet<String> = BTreeSet::new();
    if let Some(fixes) = game.get("fixes").and_then(|fixes| fixes.as_array()) {
        for fix in fixes {
            if let Some(items) = fix.get("badges").and_then(|badges| badges.as_array()) {
                for badge in items {
                    if let Some(text) = badge.as_str() {
                        badges.insert(text.to_string());
                    }
                }
            }
        }
    }
    badges.into_iter().collect::<Vec<_>>().join(", ")
}

/// Prompt label: `name  [Build <id>]  [<badges>]` with empty parts omitted.
pub fn format_choice(game: &Value) -> String {
    let mut parts = vec![game_name(game)];
    let build_id = match game.get("buildid") {
        Some(Value::Number(number)) if number.as_f64() == Some(0.0) => String::new(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) if !text.is_empty() => text.clone(),
        _ => String::new(),
    };
    if !build_id.is_empty() {
        parts.push(format!("[Build {build_id}]"));
    }
    let summary = badge_summary(game);
    if !summary.is_empty() {
        parts.push(format!("[{summary}]"));
    }
    parts.join("  ")
}

/// Splits the catalogue into prompt matches and the remaining games sorted by
/// name.
pub fn crack_choices(query: &str, all_games: &[Value]) -> (Vec<Value>, Vec<Value>) {
    let matches = search_crack_games(query, all_games);
    let mut rest: Vec<Value> = all_games
        .iter()
        .filter(|game| !matches.contains(game))
        .cloned()
        .collect();
    rest.sort_by_key(game_name);
    (matches, rest)
}

static CRACK_FIX_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Injectable environment for [`apply_crack_fix_with`].
pub struct CrackFixContext<'a> {
    /// HTTP client used to fetch the catalogue.
    pub http: &'a dyn HttpClient,
    /// Chooses a game row from prompt labels.
    pub select_game: &'a dyn Fn(&[String]) -> Option<usize>,
    /// Chooses a download source from prompt labels.
    pub select_fix: &'a dyn Fn(&[String]) -> Option<usize>,
    /// Confirmation prompt.
    pub confirm: &'a dyn Fn(&str) -> bool,
    /// Downloads a pixeldrain file id into the temp directory.
    pub download: &'a dyn Fn(&str, &Path) -> Option<PathBuf>,
    /// Extracts an archive into the game folder.
    pub extract: &'a dyn Fn(&Path, &Path, &str) -> bool,
    /// User-facing output.
    pub print_fn: &'a dyn Fn(&str),
}

fn fix_label(fix: &Value) -> String {
    let filename = fix
        .get("filename")
        .and_then(Value::as_str)
        .or_else(|| fix.get("href").and_then(Value::as_str))
        .unwrap_or("");
    let badges = fix
        .get("badges")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    format!("{filename}  {badges}")
}

/// Selects, downloads and extracts a crack fix into `game_folder`.
pub fn apply_crack_fix_with(
    game_name: &str,
    game_folder: &Path,
    ctx: &CrackFixContext<'_>,
) -> (bool, String) {
    let all_games = fetch_crack_games(ctx.http);
    if all_games.is_empty() {
        return (
            false,
            "Could not fetch the cracks list from GitHub.".to_string(),
        );
    }
    let matches = search_crack_games(game_name, &all_games);
    let options: Vec<Value> = if matches.is_empty() {
        (ctx.print_fn)(&format!("No match for '{game_name}'. Select manually."));
        let mut sorted = all_games.clone();
        sorted.sort_by_key(|game| {
            game.get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        });
        sorted
    } else {
        (ctx.print_fn)(&format!("Found {} match(es).", matches.len()));
        let (matches, rest) = crack_choices(game_name, &all_games);
        matches.into_iter().chain(rest).collect()
    };
    let labels: Vec<String> = options.iter().map(format_choice).collect();
    let Some(index) = (ctx.select_game)(&labels) else {
        return (false, "No crack selected.".to_string());
    };
    let Some(chosen_game) = options.get(index) else {
        return (false, "No crack selected.".to_string());
    };
    let chosen_name = {
        let name = chosen_game
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        if name.is_empty() {
            game_name.to_string()
        } else {
            name
        }
    };
    let fixes: Vec<Value> = chosen_game
        .get("fixes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if fixes.is_empty() {
        (ctx.print_fn)(&format!("No download links available for {chosen_name}."));
        return (
            false,
            format!("No download links available for {chosen_name}."),
        );
    }
    let chosen_fix = if fixes.len() == 1 {
        fixes[0].clone()
    } else {
        let fix_labels: Vec<String> = fixes.iter().map(fix_label).collect();
        let Some(index) = (ctx.select_fix)(&fix_labels) else {
            return (false, "No download source selected.".to_string());
        };
        let Some(fix) = fixes.get(index) else {
            return (false, "No download source selected.".to_string());
        };
        fix.clone()
    };
    let href = chosen_fix.get("href").and_then(Value::as_str).unwrap_or("");
    if href.is_empty() {
        (ctx.print_fn)("No download URL.");
        return (false, "The selected fix has no download URL.".to_string());
    }
    let Some(file_id) = crate::pixeldrain::extract_pixeldrain_id(href) else {
        (ctx.print_fn)(&format!("Could not parse pixeldrain ID from: {href}"));
        return (
            false,
            format!("Could not parse a pixeldrain ID from: {href}"),
        );
    };
    let fix_label = chosen_fix
        .get("filename")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .unwrap_or(href);
    let prompt = format!(
        "Apply crack fix '{fix_label}' to {game_name}?\n\nThis downloads and extracts files directly into:\n{}",
        game_folder.display()
    );
    if !(ctx.confirm)(&prompt) {
        (ctx.print_fn)("Crack fix cancelled by user.");
        return (
            false,
            "Cancelled \u{2014} crack fix was not applied.".to_string(),
        );
    }
    let counter = CRACK_FIX_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temp_dir =
        std::env::temp_dir().join(format!("sff_crack_fix_{}_{}", std::process::id(), counter));
    let _ = std::fs::remove_dir_all(&temp_dir);
    if let Err(err) = std::fs::create_dir_all(&temp_dir) {
        return (false, format!("Error applying crack: {err}"));
    }
    let outcome = (|| -> (bool, String) {
        let Some(archive_path) = (ctx.download)(&file_id, &temp_dir) else {
            return (
                false,
                "Download failed (pixeldrain returned nothing).".to_string(),
            );
        };
        let size = std::fs::metadata(&archive_path)
            .map(|meta| meta.len())
            .unwrap_or(0);
        if !archive_path.exists() || size == 0 {
            (ctx.print_fn)("Downloaded file is empty or missing.");
            return (false, "Downloaded file is empty or missing.".to_string());
        }
        let file_name = archive_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("archive");
        (ctx.print_fn)(&format!("Downloaded: {file_name} ({} KB)", size / 1024));
        if !(ctx.extract)(&archive_path, game_folder, game_name) {
            return (
                false,
                "Extraction failed \u{2014} check that an archiver (7-Zip/WinRAR) is available."
                    .to_string(),
            );
        }
        (ctx.print_fn)("");
        (ctx.print_fn)("============================================================");
        (ctx.print_fn)("  CRACK APPLIED!");
        (ctx.print_fn)("============================================================");
        (ctx.print_fn)(&format!("Game:   {game_name}"));
        (ctx.print_fn)(&format!("Folder: {}", game_folder.display()));
        (ctx.print_fn)("");
        (
            true,
            format!("Crack fix '{fix_label}' applied to {game_name}."),
        )
    })();
    let _ = std::fs::remove_dir_all(&temp_dir);
    outcome
}
