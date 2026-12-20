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

//! Integration tests for depot tracking files and update checks.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use common::TempDir;
use serde_json::{Value, json};
use sff_core::resolve::AppInfoProvider;
use sff_core::update_check::{
    TrackedGames, UpdateCheck, UpdateStatus, check_game_updates, default_tracking_dir,
    read_tracked_games, save_depot_tracking, tracking_dir_from,
};

struct FakeProvider {
    info: HashMap<u64, Value>,
    batches: RefCell<Vec<Vec<u64>>>,
}

impl FakeProvider {
    fn new(info: HashMap<u64, Value>) -> FakeProvider {
        FakeProvider {
            info,
            batches: RefCell::new(Vec::new()),
        }
    }
}

impl AppInfoProvider for FakeProvider {
    fn apps_info(&self, app_ids: &[u64]) -> HashMap<u64, Value> {
        self.batches.borrow_mut().push(app_ids.to_vec());
        app_ids
            .iter()
            .filter_map(|id| self.info.get(id).map(|value| (*id, value.clone())))
            .collect()
    }

    fn app_info(&self, app_id: u64) -> Option<Value> {
        self.info.get(&app_id).cloned()
    }
}

fn app_with_public_gid(depot: &str, gid: &str) -> Value {
    json!({ "depots": { depot: { "manifests": { "public": { "gid": gid } } } } })
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(depot, manifest)| (depot.to_string(), manifest.to_string()))
        .collect()
}

#[test]
fn save_and_read_round_trip_keeps_order_and_token() {
    let tmp = TempDir::new("tracking-roundtrip");
    save_depot_tracking(
        tmp.path(),
        "730",
        &pairs(&[("731", "111"), ("732", "222")]),
        "tok",
    )
    .unwrap();

    let text = fs::read_to_string(tmp.path().join("730.depot")).unwrap();
    assert_eq!(text, "731:111:tok\n732:222\n");

    let tracked = read_tracked_games(tmp.path()).unwrap();
    assert_eq!(
        tracked.games.get("730").unwrap(),
        &pairs(&[("731", "111"), ("732", "222")])
    );
    assert_eq!(tracked.tokens.get("730").map(String::as_str), Some("tok"));
}

#[test]
fn save_without_token_writes_plain_lines() {
    let tmp = TempDir::new("tracking-no-token");
    save_depot_tracking(tmp.path(), "440", &pairs(&[("731", "111")]), "").unwrap();
    let text = fs::read_to_string(tmp.path().join("440.depot")).unwrap();
    assert_eq!(text, "731:111\n");
}

#[test]
fn read_handles_missing_dir_malformed_lines_and_other_files() {
    let tmp = TempDir::new("tracking-malformed");
    assert_eq!(
        read_tracked_games(&tmp.path().join("absent")).unwrap(),
        TrackedGames::default()
    );

    fs::write(
        tmp.path().join("730.depot"),
        "badline\n731:111\n732:222:tok2\n:orphan\n",
    )
    .unwrap();
    fs::write(tmp.path().join("note.txt"), "731:111").unwrap();
    fs::write(tmp.path().join("999.depot"), "\n\n").unwrap();

    let tracked = read_tracked_games(tmp.path()).unwrap();
    assert_eq!(tracked.games.len(), 1);
    assert_eq!(
        tracked.games.get("730").unwrap(),
        &pairs(&[("731", "111"), ("732", "222")])
    );
    assert_eq!(tracked.tokens.get("730").map(String::as_str), Some("tok2"));
    assert!(!tracked.games.contains_key("999"));
}

#[test]
fn check_reports_up_to_date_update_available_and_unknown() {
    let tmp = TempDir::new("tracking-check");
    save_depot_tracking(tmp.path(), "730", &pairs(&[("731", "111")]), "").unwrap();
    save_depot_tracking(tmp.path(), "440", &pairs(&[("731", "111")]), "").unwrap();
    save_depot_tracking(tmp.path(), "999", &pairs(&[("731", "111")]), "").unwrap();

    let mut info = HashMap::new();
    info.insert(730, app_with_public_gid("731", "111"));
    info.insert(440, app_with_public_gid("731", "222"));
    let provider = FakeProvider::new(info);

    let results = check_game_updates(tmp.path(), &provider).unwrap();
    assert_eq!(
        results,
        vec![
            UpdateCheck {
                app_id: "440".to_string(),
                status: UpdateStatus::UpdateAvailable,
                detail: "depot 731: 111.. → 222..".to_string(),
            },
            UpdateCheck {
                app_id: "730".to_string(),
                status: UpdateStatus::UpToDate,
                detail: String::new(),
            },
            UpdateCheck {
                app_id: "999".to_string(),
                status: UpdateStatus::CannotDetermine,
                detail: "No info from Steam API".to_string(),
            },
        ]
    );
}

#[test]
fn check_accepts_scalar_public_values_and_truncates_to_12_chars() {
    let tmp = TempDir::new("tracking-scalar");
    save_depot_tracking(
        tmp.path(),
        "730",
        &pairs(&[("731", "111111111111AAAA"), ("732", "222")]),
        "",
    )
    .unwrap();
    let mut info = HashMap::new();
    info.insert(
        730,
        json!({
            "depots": {
                "731": { "manifests": { "public": "111111111111BBBB" } },
                "732": { "manifests": { "public": { "gid": "222" } } }
            }
        }),
    );
    let provider = FakeProvider::new(info);

    let results = check_game_updates(tmp.path(), &provider).unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status, UpdateStatus::UpdateAvailable);
    assert_eq!(
        results[0].detail,
        "depot 731: 111111111111.. → 111111111111.."
    );
}

#[test]
fn check_batches_twenty_apps_at_a_time() {
    let tmp = TempDir::new("tracking-batch");
    for app in 0..25u64 {
        save_depot_tracking(
            tmp.path(),
            &format!("{}", 1000 + app),
            &pairs(&[("731", "1")]),
            "",
        )
        .unwrap();
    }
    let provider = FakeProvider::new(HashMap::new());
    let results = check_game_updates(tmp.path(), &provider).unwrap();
    assert_eq!(results.len(), 25);
    assert!(
        results
            .iter()
            .all(|row| row.status == UpdateStatus::CannotDetermine)
    );
    let batches = provider.batches.borrow();
    assert_eq!(batches.len(), 2);
    assert_eq!(batches[0].len(), 20);
    assert_eq!(batches[1].len(), 5);
}

#[test]
fn check_returns_empty_without_tracking_files() {
    let tmp = TempDir::new("tracking-empty");
    let provider = FakeProvider::new(HashMap::new());
    assert!(
        check_game_updates(tmp.path(), &provider)
            .unwrap()
            .is_empty()
    );
    assert!(provider.batches.borrow().is_empty());
}

#[test]
fn tracking_dir_follows_the_platform_layout() {
    let home = Path::new("/home/player");
    let appdata = Path::new("/appdata");
    assert_eq!(
        tracking_dir_from(Some(appdata), home, true),
        appdata.join("SteaMidra").join("depots")
    );
    assert_eq!(
        tracking_dir_from(None, home, true),
        home.join(".local")
            .join("share")
            .join("SteaMidra")
            .join("depots")
    );
    assert_eq!(
        tracking_dir_from(Some(appdata), home, false),
        home.join(".local")
            .join("share")
            .join("SteaMidra")
            .join("depots")
    );
    assert!(default_tracking_dir().ends_with("depots"));
}
