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

//! Integration tests for the download history and helpers (port of
//! `sff/downloads/download_manager.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use serde_json::{Value, json};
use sff_core::download_manager::{
    DownloadHistory, DownloadStatus, HistoryEntry, progress_percent, retry_backoff_secs,
};

fn entry(app_id: u64, status: &str, timestamp: f64) -> HistoryEntry {
    HistoryEntry {
        app_id,
        game_name: format!("Game {app_id}"),
        status: status.to_string(),
        mode: "LumaCore".to_string(),
        size: 4096,
        dest_path: "/games".to_string(),
        error: String::new(),
        timestamp,
    }
}

#[test]
fn history_persists_entries_across_opens() {
    let tmp = TempDir::new("dm-history");
    let mut history = DownloadHistory::new(tmp.path());
    assert_eq!(history.count(), 0);
    history.add(entry(730, "completed", 100.0)).unwrap();
    history.add(entry(731, "failed", 200.0)).unwrap();
    drop(history);

    let reopened = DownloadHistory::new(tmp.path());
    assert_eq!(reopened.count(), 2);
    assert_eq!(reopened.entries()[0].app_id, 730);
    assert_eq!(reopened.entries()[1].status, "failed");
    assert_eq!(reopened.entries()[1].timestamp, 200.0);
}

#[test]
fn history_trims_to_five_hundred_entries() {
    let tmp = TempDir::new("dm-trim");
    let rows: Vec<Value> = (0..500)
        .map(|index| {
            json!({
                "app_id": index,
                "game_name": format!("Game {index}"),
                "status": "completed",
                "mode": "LumaCore",
                "size": 0,
                "dest_path": "",
                "error": "",
                "timestamp": 1.0
            })
        })
        .collect();
    fs::write(
        tmp.path().join("download_history.json"),
        serde_json::to_string(&rows).unwrap(),
    )
    .unwrap();
    let mut history = DownloadHistory::new(tmp.path());
    assert_eq!(history.count(), 500);
    history.add(entry(900, "completed", 2.0)).unwrap();
    history.add(entry(901, "completed", 3.0)).unwrap();
    assert_eq!(history.count(), 500);
    assert_eq!(history.entries()[0].app_id, 2);
    assert_eq!(history.entries()[499].app_id, 901);
}

#[test]
fn history_loads_valid_entries_and_skips_malformed_rows() {
    let tmp = TempDir::new("dm-load");
    fs::write(
        tmp.path().join("download_history.json"),
        r#"[
            {"app_id":730,"game_name":"CS2","status":"completed","mode":"LumaCore","size":123,"dest_path":"/x","error":"","timestamp":5.5,"extra":"ignored"},
            {"app_id":731},
            {"app_id":732,"game_name":"G","status":"failed","mode":"LumaCore"},
            "not a dict"
        ]"#,
    )
    .unwrap();
    let history = DownloadHistory::new(tmp.path());
    assert_eq!(history.count(), 2);
    assert_eq!(history.entries()[0].app_id, 730);
    assert_eq!(history.entries()[0].game_name, "CS2");
    assert_eq!(history.entries()[0].size, 123);
    assert_eq!(history.entries()[1].app_id, 732);
    assert_eq!(history.entries()[1].status, "failed");
    assert_eq!(history.entries()[1].timestamp, 0.0);

    fs::write(tmp.path().join("download_history.json"), "{oops").unwrap();
    assert_eq!(DownloadHistory::new(tmp.path()).count(), 0);
    fs::write(tmp.path().join("download_history.json"), "{}").unwrap();
    assert_eq!(DownloadHistory::new(tmp.path()).count(), 0);
}

#[test]
fn history_clear_empties_list_and_file() {
    let tmp = TempDir::new("dm-clear");
    let mut history = DownloadHistory::new(tmp.path());
    history.add(entry(730, "completed", 1.0)).unwrap();
    history.clear().unwrap();
    assert_eq!(history.count(), 0);
    let file = fs::read_to_string(tmp.path().join("download_history.json")).unwrap();
    let parsed: Value = serde_json::from_str(&file).unwrap();
    assert_eq!(parsed, json!([]));
    assert_eq!(DownloadHistory::new(tmp.path()).count(), 0);
}

#[test]
fn status_tokens_and_progress_and_backoff_helpers() {
    assert_eq!(DownloadStatus::Queued.as_str(), "queued");
    assert_eq!(DownloadStatus::Active.as_str(), "active");
    assert_eq!(DownloadStatus::Completed.as_str(), "completed");
    assert_eq!(DownloadStatus::Failed.as_str(), "failed");
    assert_eq!(DownloadStatus::Cancelled.as_str(), "cancelled");
    assert_eq!(
        DownloadStatus::parse("failed"),
        Some(DownloadStatus::Failed)
    );
    assert_eq!(DownloadStatus::parse("bogus"), None);

    assert_eq!(progress_percent(50, 200), Some(25));
    assert_eq!(progress_percent(1, 3), Some(33));
    assert_eq!(progress_percent(200, 200), Some(100));
    assert_eq!(progress_percent(10, 0), None);

    assert_eq!(retry_backoff_secs(0), 2);
    assert_eq!(retry_backoff_secs(1), 4);
    assert_eq!(retry_backoff_secs(2), 8);
}
