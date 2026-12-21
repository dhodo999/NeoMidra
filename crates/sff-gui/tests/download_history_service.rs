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

//! GUI download history service tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sff_gui::{DownloadHistoryItem, DownloadHistoryService};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "sff-gui-history-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn download_history_service_lists_newest_first_records_and_clears() {
    let tmp = TempDir::new("list");
    let data = tmp.path().join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(
        data.join("download_history.json"),
        r#"[
            {"app_id":730,"game_name":"Old Game","status":"failed","mode":"hubcap","size":0,"dest_path":"","error":"boom","timestamp":1.0},
            {"app_id":440,"game_name":"New Game","status":"completed","mode":"freelua","size":1234,"dest_path":"/games/tf2","error":"","timestamp":9.0}
        ]"#,
    )
    .unwrap();
    let service = DownloadHistoryService::new(&data);
    let items = service.list();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].app_id, "440");
    assert_eq!(items[0].name, "New Game");
    assert_eq!(items[0].status, "completed");
    assert_eq!(items[0].mode, "freelua");
    assert_eq!(items[0].size, 1234);
    assert_eq!(items[0].dest_path, "/games/tf2");
    assert_eq!(items[1].app_id, "730");
    assert_eq!(items[1].error, "boom");

    service
        .record(&DownloadHistoryItem {
            app_id: "570".to_string(),
            name: "Recorded".to_string(),
            status: "completed".to_string(),
            mode: "local".to_string(),
            size: 55,
            dest_path: "/dest".to_string(),
            error: String::new(),
            timestamp: 0.0,
        })
        .unwrap();
    let after = service.list();
    assert_eq!(after.len(), 3);
    assert_eq!(after[0].app_id, "570");
    assert!(after[0].timestamp > 9.0);
    assert!(
        service
            .record(&DownloadHistoryItem {
                app_id: "bad".to_string(),
                name: "Bad".to_string(),
                status: "failed".to_string(),
                mode: "local".to_string(),
                size: 0,
                dest_path: String::new(),
                error: "bad id".to_string(),
                timestamp: 1.0,
            })
            .is_err()
    );

    assert!(service.clear().unwrap().is_empty());
    assert!(service.list().is_empty());
    let raw = fs::read_to_string(data.join("download_history.json")).unwrap();
    assert_eq!(raw.trim(), "[]");
}
