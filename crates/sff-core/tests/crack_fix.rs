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

//! Tests for the crack-fix catalogue helpers (port of the pure parts of
//! `sff/game/crack_fix.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::FakeHttp;
use serde_json::{Value, json};
use sff_core::crack_fix::{
    CRACK_JSON_URL, CrackFixContext, apply_crack_fix_with, badge_summary, crack_choices,
    fetch_crack_games, find_crack_entry, format_choice, pick_crack_fix, search_crack_games,
};

#[test]
fn search_is_exact_then_contains_case_insensitive() {
    let games = vec![
        json!({"name": "Hades"}),
        json!({"name": "Hades II"}),
        json!({"name": "Super Hades"}),
        json!({"name": "Other"}),
        json!({"name": "Hades"}),
    ];
    let matches = search_crack_games(" hades ", &games);
    let names: Vec<&str> = matches
        .iter()
        .map(|game| game["name"].as_str().unwrap())
        .collect();
    // Both exact "Hades" entries first, then contains; the duplicates are not
    // repeated in the contains pass.
    assert_eq!(names, vec!["Hades", "Hades", "Hades II", "Super Hades"]);

    let empty = search_crack_games("nope", &games);
    assert!(empty.is_empty());

    let missing_name = search_crack_games("x", &[json!({}), json!({"name": "x"})]);
    assert_eq!(missing_name, vec![json!({"name": "x"})]);
}

#[test]
fn badge_summary_unions_and_sorts() {
    let game = json!({
        "name": "Game",
        "fixes": [
            {"badges": ["Online", "Crack"]},
            {"badges": ["Crack", "Undead"]},
            {"other": true}
        ]
    });
    assert_eq!(badge_summary(&game), "Crack, Online, Undead");
    assert_eq!(badge_summary(&json!({"fixes": []})), "");
    assert_eq!(badge_summary(&json!({})), "");
}

#[test]
fn format_choice_matches_predecessor_layout() {
    let game = json!({
        "name": "Hades",
        "buildid": 123,
        "fixes": [{"badges": ["Crack", "Online"]}]
    });
    assert_eq!(format_choice(&game), "Hades  [Build 123]  [Crack, Online]");

    let no_build = json!({"name": "Hades", "buildid": 0, "fixes": [{"badges": []}]});
    assert_eq!(format_choice(&no_build), "Hades");

    let no_fixes = json!({"name": "Hades", "buildid": "999", "fixes": []});
    assert_eq!(format_choice(&no_fixes), "Hades  [Build 999]");
}

#[test]
fn crack_choices_puts_matches_first_then_sorted_rest() {
    let games = vec![
        json!({"name": "Zelda"}),
        json!({"name": "Hades II"}),
        json!({"name": "Hades"}),
        json!({"name": "Alpha"}),
    ];
    let (matches, rest) = crack_choices("hades", &games);
    let match_names: Vec<&str> = matches
        .iter()
        .map(|game| game["name"].as_str().unwrap())
        .collect();
    let rest_names: Vec<&str> = rest
        .iter()
        .map(|game| game["name"].as_str().unwrap())
        .collect();
    assert_eq!(match_names, vec!["Hades", "Hades II"]);
    assert_eq!(rest_names, vec!["Alpha", "Zelda"]);

    let (no_matches, all_rest) = crack_choices("nothing", &games);
    assert!(no_matches.is_empty());
    let all_names: Vec<&str> = all_rest
        .iter()
        .map(|game| game["name"].as_str().unwrap())
        .collect();
    assert_eq!(all_names, vec!["Alpha", "Hades", "Hades II", "Zelda"]);
}

#[test]
fn fetch_crack_games_reads_json_array_and_swallows_failures() {
    assert_eq!(
        CRACK_JSON_URL,
        "https://raw.githubusercontent.com/KoriaPolis/CrakFiles/main/crackfiles.json"
    );
    let http = FakeHttp::new().route(CRACK_JSON_URL, 200, r#"[{"name":"Test Game","fixes":[]}]"#);
    let games = fetch_crack_games(&http);
    assert_eq!(games.len(), 1);
    assert_eq!(http.request_count(), 1);

    let failing = FakeHttp::new().route(CRACK_JSON_URL, 500, "boom");
    assert!(fetch_crack_games(&failing).is_empty());
    let invalid = FakeHttp::new().route(CRACK_JSON_URL, 200, "not json");
    assert!(fetch_crack_games(&invalid).is_empty());
    let no_route = FakeHttp::new();
    assert!(fetch_crack_games(&no_route).is_empty());
    let _ = Value::Null;
}

#[test]
fn apply_crack_fix_orchestrates_selection_confirm_download_and_extract() {
    let tmp = common::TempDir::new("crack_apply");
    let catalogue = json!([
        {
            "name": "Hades",
            "fixes": [
                {"filename": "first.zip", "href": "https://pixeldrain.com/u/abc123", "badges": ["Online"]},
                {"filename": "second.zip", "href": "https://pixeldrain.com/u/def456", "badges": ["Crack"]}
            ]
        },
        {"name": "Hades II", "fixes": []}
    ]);
    let http = FakeHttp::new().route(CRACK_JSON_URL, 200, catalogue.to_string());
    let game_names: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let select_game = |labels: &[String]| -> Option<usize> {
        game_names.borrow_mut().extend(labels.iter().cloned());
        Some(0)
    };
    let fix_prompts: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let select_fix = |labels: &[String]| -> Option<usize> {
        fix_prompts.borrow_mut().extend(labels.iter().cloned());
        Some(1)
    };
    let confirm_message: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    let confirm = |message: &str| -> bool {
        *confirm_message.borrow_mut() = message.to_string();
        true
    };
    let download_id: std::cell::RefCell<String> = std::cell::RefCell::new(String::new());
    let temp_seen: std::cell::RefCell<Option<std::path::PathBuf>> = std::cell::RefCell::new(None);
    let download = |file_id: &str, temp_dir: &std::path::Path| -> Option<std::path::PathBuf> {
        *download_id.borrow_mut() = file_id.to_string();
        *temp_seen.borrow_mut() = Some(temp_dir.to_path_buf());
        std::fs::create_dir_all(temp_dir).unwrap();
        let path = temp_dir.join("fix.zip");
        std::fs::write(&path, b"archive-bytes").unwrap();
        Some(path)
    };
    let extract_args: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let extract = |archive: &std::path::Path, folder: &std::path::Path, name: &str| -> bool {
        extract_args.borrow_mut().push(format!(
            "{}|{}|{}",
            archive.display(),
            folder.display(),
            name
        ));
        true
    };
    let logs: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let print_fn = |line: &str| logs.borrow_mut().push(line.to_string());
    let game_folder = tmp.path().join("game");
    let ctx = CrackFixContext {
        http: &http,
        select_game: &select_game,
        select_fix: &select_fix,
        confirm: &confirm,
        download: &download,
        extract: &extract,
        print_fn: &print_fn,
    };
    let (ok, message) = apply_crack_fix_with("Hades", &game_folder, &ctx);
    assert!(ok);
    assert_eq!(message, "Crack fix 'second.zip' applied to Hades.");
    assert!(
        game_names
            .borrow()
            .iter()
            .any(|label| label.contains("Hades"))
    );
    assert!(
        game_names
            .borrow()
            .iter()
            .any(|label| label.contains("Hades II"))
    );
    assert!(
        fix_prompts
            .borrow()
            .iter()
            .any(|label| label.contains("second.zip"))
    );
    assert!(confirm_message.borrow().contains(&format!(
        "This downloads and extracts files directly into:\n{}",
        game_folder.display()
    )));
    assert_eq!(*download_id.borrow(), "def456");
    let extract_call = &extract_args.borrow()[0];
    assert!(extract_call.ends_with(&format!("|{}|Hades", game_folder.display())));
    assert!(extract_call.contains("fix.zip"));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Downloaded: fix.zip (0 KB)")
    );
    assert!(logs.borrow().iter().any(|line| line == "  CRACK APPLIED!"));
    assert!(logs.borrow().iter().any(|line| line == "Game:   Hades"));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == &format!("Folder: {}", game_folder.display()))
    );
    assert!(!temp_seen.borrow().as_ref().unwrap().exists());
}

#[test]
fn apply_crack_fix_handles_failures_and_confirmation_flows() {
    let tmp = common::TempDir::new("crack_fail");
    let game_folder = tmp.path().join("game");
    let logs: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let print_fn = |line: &str| logs.borrow_mut().push(line.to_string());
    let no_select = |_labels: &[String]| None;
    let yes_confirm = |_: &str| true;
    let no_confirm = |_: &str| false;
    let no_download = |_: &str, _: &std::path::Path| -> Option<std::path::PathBuf> { None };
    let no_extract = |_: &std::path::Path, _: &std::path::Path, _: &str| false;

    let empty_http = FakeHttp::new();
    let ctx = CrackFixContext {
        http: &empty_http,
        select_game: &no_select,
        select_fix: &no_select,
        confirm: &yes_confirm,
        download: &no_download,
        extract: &no_extract,
        print_fn: &print_fn,
    };
    assert_eq!(
        apply_crack_fix_with("Hades", &game_folder, &ctx),
        (
            false,
            "Could not fetch the cracks list from GitHub.".to_string()
        )
    );

    let catalogue = json!([
        {
            "name": "Hades",
            "fixes": [
                {"filename": "first.zip", "href": "https://pixeldrain.com/u/abc123"},
                {"filename": "second.zip", "href": "https://pixeldrain.com/u/def456"}
            ]
        },
        {"name": "Empty", "fixes": []},
        {"name": "NoHref", "fixes": [{"filename": "x.zip"}]},
        {"name": "BadUrl", "fixes": [{"filename": "x.zip", "href": "https://example.com/x"}]}
    ]);
    let http = FakeHttp::new().route(CRACK_JSON_URL, 200, catalogue.to_string());
    let ctx = CrackFixContext {
        http: &http,
        select_game: &no_select,
        select_fix: &no_select,
        confirm: &yes_confirm,
        download: &no_download,
        extract: &no_extract,
        print_fn: &print_fn,
    };
    assert_eq!(
        apply_crack_fix_with("Hades", &game_folder, &ctx),
        (false, "No crack selected.".to_string())
    );

    let select_empty =
        |labels: &[String]| labels.iter().position(|label| label.starts_with("Empty"));
    let ctx = CrackFixContext {
        select_game: &select_empty,
        ..ctx
    };
    assert_eq!(
        apply_crack_fix_with("Hades", &game_folder, &ctx),
        (false, "No download links available for Empty.".to_string())
    );

    let select_first = |_: &[String]| Some(0);
    let ctx = CrackFixContext {
        select_game: &select_first,
        select_fix: &no_select,
        ..ctx
    };
    assert_eq!(
        apply_crack_fix_with("Hades", &game_folder, &ctx),
        (false, "No download source selected.".to_string())
    );

    let select_fix_first = |_: &[String]| Some(0);
    let ctx = CrackFixContext {
        select_game: &select_first,
        select_fix: &select_fix_first,
        ..ctx
    };
    assert_eq!(
        apply_crack_fix_with("NoHref", &game_folder, &ctx),
        (false, "The selected fix has no download URL.".to_string())
    );

    let ctx = CrackFixContext {
        select_game: &select_first,
        select_fix: &select_fix_first,
        ..ctx
    };
    assert_eq!(
        apply_crack_fix_with("BadUrl", &game_folder, &ctx),
        (
            false,
            "Could not parse a pixeldrain ID from: https://example.com/x".to_string()
        )
    );

    let ctx = CrackFixContext {
        select_game: &select_first,
        select_fix: &select_fix_first,
        confirm: &no_confirm,
        ..ctx
    };
    assert_eq!(
        apply_crack_fix_with("Hades", &game_folder, &ctx),
        (
            false,
            "Cancelled \u{2014} crack fix was not applied.".to_string()
        )
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Crack fix cancelled by user.")
    );

    let select_hades = |labels: &[String]| -> Option<usize> {
        labels.iter().position(|label| label.starts_with("Hades"))
    };
    let ctx = CrackFixContext {
        select_game: &select_hades,
        select_fix: &select_fix_first,
        confirm: &yes_confirm,
        download: &no_download,
        ..ctx
    };
    assert_eq!(
        apply_crack_fix_with("Hades", &game_folder, &ctx),
        (
            false,
            "Download failed (pixeldrain returned nothing).".to_string()
        )
    );

    let empty_download = |_: &str, temp_dir: &std::path::Path| -> Option<std::path::PathBuf> {
        std::fs::create_dir_all(temp_dir).unwrap();
        let path = temp_dir.join("empty.zip");
        std::fs::write(&path, b"").unwrap();
        Some(path)
    };
    let ctx = CrackFixContext {
        download: &empty_download,
        extract: &no_extract,
        ..ctx
    };
    assert_eq!(
        apply_crack_fix_with("Hades", &game_folder, &ctx),
        (false, "Downloaded file is empty or missing.".to_string())
    );

    let good_download = |_: &str, temp_dir: &std::path::Path| -> Option<std::path::PathBuf> {
        std::fs::create_dir_all(temp_dir).unwrap();
        let path = temp_dir.join("ok.zip");
        std::fs::write(&path, b"data").unwrap();
        Some(path)
    };
    let ctx = CrackFixContext {
        download: &good_download,
        extract: &no_extract,
        ..ctx
    };
    assert_eq!(
        apply_crack_fix_with("Hades", &game_folder, &ctx),
        (
            false,
            "Extraction failed \u{2014} check that an archiver (7-Zip/WinRAR) is available."
                .to_string()
        )
    );
}

#[test]
fn find_crack_entry_matches_strictly_and_pick_crack_fix_ranks_badges() {
    let games = vec![
        json!({"name": "Red Dead Redemption 2", "buildid": 222, "fixes": []}),
        json!({
            "name": "Hades",
            "buildid": 111,
            "source_crack": ["https://example.com/guide"],
            "fixes": [
                {"href": "https://example.com/fix.zip", "filename": "fix.zip", "badges": ["CrackFix"]},
                {"href": "https://example.com/crack.zip", "filename": "crack.zip", "badges": ["Crack"]},
                {"href": "https://example.com/only.zip", "filename": "only.zip", "badges": ["Crack Only"]}
            ]
        }),
    ];
    assert_eq!(
        find_crack_entry("  HADES ", &games).unwrap()["name"],
        "Hades"
    );
    assert_eq!(
        find_crack_entry("Hades: Deluxe Edition", &games).unwrap()["name"],
        "Hades"
    );
    assert!(find_crack_entry("HadesII", &games).is_none());
    assert!(find_crack_entry("Red Dead Redemption", &games).is_none());
    assert_eq!(
        find_crack_entry("Red Dead Redemption 2", &games).unwrap()["name"],
        "Red Dead Redemption 2"
    );
    assert!(find_crack_entry("", &games).is_none());
    let hades = find_crack_entry("Hades", &games).unwrap();
    assert_eq!(pick_crack_fix(&hades).unwrap()["filename"], "only.zip");
    let no_only = json!({"fixes": [
        {"href": "a", "filename": "a.zip", "badges": ["CrackFix"]},
        {"href": "b", "filename": "b.zip", "badges": ["Crack"]}
    ]});
    assert_eq!(pick_crack_fix(&no_only).unwrap()["filename"], "b.zip");
    let fallback = json!({"fixes": [{"href": "c", "filename": "c.zip", "badges": []}]});
    assert_eq!(pick_crack_fix(&fallback).unwrap()["filename"], "c.zip");
    assert!(pick_crack_fix(&json!({"fixes": [{"badges": ["Crack"]}]})).is_none());
    assert!(pick_crack_fix(&json!({})).is_none());
}
