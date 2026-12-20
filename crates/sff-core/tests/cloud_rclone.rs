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

//! Tests for the rclone helpers in `sff/cloud/cloud_saves.py`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use common::TempDir;
use serde_json::json;
use sff_core::cloud_saves::{
    backup_save_location_rclone, rclone_backup_command, rclone_backup_meta_command,
    rclone_restore_download_command, rclone_scan_command, scan_backup_root_rclone_dir,
};

fn touch(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn rclone_commands_match_predecessor_flags() {
    let src = Path::new("/saves/730");
    let cmd = rclone_backup_command(
        "rclone",
        src,
        "remote:backup/SteaMidraAllSaves/730 - CS2/01_save",
    );
    assert_eq!(cmd[0], "rclone");
    assert_eq!(cmd[1], "copy");
    assert!(cmd.contains(&"--update".to_string()));
    assert!(cmd.contains(&"--transfers".to_string()));
    assert!(
        cmd.windows(2)
            .any(|pair| pair[0] == "--transfers" && pair[1] == "9")
    );
    assert!(
        cmd.windows(2)
            .any(|pair| pair[0] == "--checkers" && pair[1] == "18")
    );
    assert!(cmd.contains(&"--create-empty-src-dirs".to_string()));
    assert!(cmd.contains(&"--fast-list".to_string()));

    let meta = rclone_backup_meta_command(
        "rclone",
        Path::new("/tmp/meta.json"),
        "remote:p/SteaMidraAllSaves/X",
    );
    assert_eq!(meta[1], "copyto");
    assert_eq!(meta[3], "remote:p/SteaMidraAllSaves/X/steamidra_meta.json");
    assert_eq!(meta[4], "--no-update-modtime");

    let scan = rclone_scan_command("rclone", "remote:backup/", Path::new("/tmp/scan"));
    assert_eq!(scan[2], "remote:backup/SteaMidraAllSaves");
    assert!(
        scan.windows(2)
            .any(|pair| pair[0] == "--include" && pair[1] == "steamidra_meta.json")
    );
    assert!(
        scan.windows(2)
            .any(|pair| pair[0] == "--transfers" && pair[1] == "10")
    );

    let restore =
        rclone_restore_download_command("rclone", "remote:path/Game", Path::new("/tmp/restore"));
    assert_eq!(restore[1], "copy");
    assert!(
        restore
            .windows(2)
            .any(|pair| pair[0] == "--exclude" && pair[1] == "steamidra_meta.json")
    );
    assert!(restore.contains(&"--fast-list".to_string()));
}

#[test]
fn backup_rclone_runs_commands_and_writes_meta() {
    let dir = TempDir::new("rclone_backup");
    let save = dir.path().join("save");
    touch(&save.join("slot1.sav"), b"one");
    let entry = json!({
        "label": "730 - CS2",
        "app_id": 730,
        "game_name": "Counter-Strike 2",
        "location": "Games",
        "sources": [{
            "source_path": save.display().to_string(),
            "storage_path": "01_save",
            "location": "Steam Userdata",
            "file_count": 1
        }]
    });
    let calls: RefCell<Vec<Vec<String>>> = RefCell::new(Vec::new());
    let meta_content: RefCell<Option<String>> = RefCell::new(None);
    let run = |cmd: &[String]| -> (i32, String) {
        calls.borrow_mut().push(cmd.to_vec());
        if cmd.get(1).map(String::as_str) == Some("copyto") {
            *meta_content.borrow_mut() = fs::read_to_string(&cmd[2]).ok();
        }
        (0, String::new())
    };
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    assert!(backup_save_location_rclone(
        &entry,
        "rclone",
        "remote:backups/",
        "2025-01-01T00:00:00Z",
        &run,
        &log
    ));
    let recorded = calls.borrow();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0][1], "copy");
    assert_eq!(
        recorded[0][3],
        "remote:backups/SteaMidraAllSaves/730 - CS2/01_save"
    );
    assert_eq!(recorded[1][1], "copyto");
    let meta: serde_json::Value =
        serde_json::from_str(meta_content.borrow().as_deref().unwrap()).unwrap();
    assert_eq!(meta["schema_version"], 2);
    assert_eq!(meta["backed_up_at"], "2025-01-01T00:00:00Z");
    assert_eq!(meta["app_id"], 730);
    assert_eq!(
        meta["sources"][0]["source_path"],
        save.display().to_string()
    );
    assert_eq!(meta["sources"][0]["storage_path"], "01_save");
    assert!(!Path::new(&recorded[1][2]).exists());
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Uploaded: 730 - CS2"))
    );
}

#[test]
fn backup_rclone_handles_missing_and_failed_sources() {
    let dir = TempDir::new("rclone_backup_fail");
    let missing_entry = json!({
        "label": "99 - Missing",
        "app_id": 99,
        "game_name": "Missing",
        "location": "Games",
        "sources": [{"source_path": dir.path().join("nope").display().to_string(), "storage_path": "01_save"}]
    });
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let ok_run = |_: &[String]| -> (i32, String) { (0, String::new()) };
    assert!(!backup_save_location_rclone(
        &missing_entry,
        "rclone",
        "remote:backups",
        "2025-01-01T00:00:00Z",
        &ok_run,
        &log
    ));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("No valid sources to upload: 99 - Missing"))
    );

    let save = dir.path().join("save");
    touch(&save.join("a.sav"), b"a");
    let entry = json!({
        "label": "10 - Game",
        "app_id": 10,
        "game_name": "Game",
        "location": "Games",
        "sources": [{"source_path": save.display().to_string(), "storage_path": "01_save"}]
    });
    logs.borrow_mut().clear();
    let fail_run = |_: &[String]| -> (i32, String) { (1, "permission denied".to_string()) };
    assert!(!backup_save_location_rclone(
        &entry,
        "rclone",
        "remote:backups",
        "2025-01-01T00:00:00Z",
        &fail_run,
        &log
    ));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("[FAIL] rclone for save: permission denied"))
    );
}

#[test]
fn scan_rclone_downloaded_tree_handles_flat_and_legacy() {
    let dir = TempDir::new("rclone_scan");
    let downloaded = dir.path();
    touch(
        &downloaded.join("730 - CS2").join("steamidra_meta.json"),
        br#"{"schema_version":2,"app_id":730,"game_name":"Counter-Strike 2","sources":[{"source_path":"/saves/cs2"},{"source_path":"/saves/cs2b"}],"backed_up_at":"2025-01-01T00:00:00Z"}"#,
    );
    touch(
        &downloaded
            .join("Games")
            .join("440 - TF2")
            .join("steamidra_meta.json"),
        br#"{"schema_version":1,"app_id":440,"source_path":"/legacy/tf2"}"#,
    );
    touch(
        &downloaded
            .join("_restore_safety")
            .join("skip")
            .join("steamidra_meta.json"),
        b"{}",
    );
    touch(
        &downloaded
            .join("Games")
            .join("_steamidra_meta")
            .join("steamidra_meta.json"),
        b"{}",
    );
    let result = scan_backup_root_rclone_dir(downloaded, "remote:backups/SteaMidraAllSaves");
    let games = result["All Backups"]["games"].as_array().unwrap();
    assert_eq!(games.len(), 2);
    assert_eq!(
        result["All Backups"]["folder_path"],
        "remote:backups/SteaMidraAllSaves"
    );
    let cs2 = games.iter().find(|entry| entry["app_id"] == 730).unwrap();
    assert_eq!(
        cs2["folder_path"],
        "remote:backups/SteaMidraAllSaves/730 - CS2"
    );
    assert_eq!(cs2["rclone_path"], cs2["folder_path"]);
    assert_eq!(cs2["folder_name"], "730 - CS2");
    assert_eq!(cs2["game_name"], "Counter-Strike 2");
    assert_eq!(cs2["source_path"], "/saves/cs2");
    assert_eq!(cs2["schema_version"], 2);
    assert_eq!(cs2["sources"].as_array().unwrap().len(), 2);
    assert_eq!(cs2["backed_up_at"], "2025-01-01T00:00:00Z");

    let tf2 = games.iter().find(|entry| entry["app_id"] == 440).unwrap();
    assert_eq!(
        tf2["folder_path"],
        "remote:backups/SteaMidraAllSaves/Games/440 - TF2"
    );
    assert_eq!(tf2["rclone_path"], tf2["folder_path"]);
    assert_eq!(tf2["game_name"], "440 - TF2");
    assert_eq!(tf2["source_path"], "/legacy/tf2");
    assert_eq!(tf2["schema_version"], 1);

    assert_eq!(
        scan_backup_root_rclone_dir(&dir.path().join("missing"), "remote:x"),
        json!({})
    );
    let empty = TempDir::new("rclone_scan_empty");
    assert_eq!(
        scan_backup_root_rclone_dir(empty.path(), "remote:x"),
        json!({})
    );
}
