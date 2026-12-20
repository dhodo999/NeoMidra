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

//! Tests for local cloud-save backup/restore helpers
//! (`sff/cloud/cloud_saves.py` local half).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use common::TempDir;
use serde_json::{Value, json};
use sff_core::cloud_saves::{
    backup_save_location_local, entry_meta, entry_sources, group_save_entries, is_internal_folder,
    normalize_path, resolve_game_name, restore_drive_entry, restore_game_label, restore_save_entry,
    restore_summary, safe_source_key, scan_backup_root_local, schema_version, source_kind,
    target_can_be_created,
};
use sff_core::google_drive::{DriveClient, DriveItem, DriveOpError};

#[test]
fn source_kind_keys_and_internal_folders() {
    assert!(is_internal_folder("_restore_safety"));
    assert!(is_internal_folder("_steamidra_meta"));
    assert!(!is_internal_folder("Games"));
    assert_eq!(source_kind("Steam Userdata"), "steam_userdata");
    assert_eq!(source_kind("Ludusavi"), "ludusavi");
    assert_eq!(source_kind("Custom Folder"), "custom");
    assert_eq!(source_kind("Public RUNE"), "emulator");

    let mut used = BTreeSet::new();
    let first = safe_source_key("/save/dir", "Steam userdata", 0, &mut used);
    assert!(first.starts_with("01_Steam userdata_"));
    assert_eq!(first.len(), "01_Steam userdata_".len() + 8);
    assert!(!first.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']));
    let second = safe_source_key("/save/dir", "Steam userdata", 0, &mut used);
    assert_eq!(second, format!("{first}_2"));
    let dirty = safe_source_key("/x", "a/b:c*?\"<>|d", 4, &mut used);
    assert!(dirty.starts_with("05_a_b_c______d_"));
    let empty_loc = safe_source_key("/some/path/game.sav", "", 0, &mut used);
    assert!(empty_loc.starts_with("01_game.sav_"));
    let dots = safe_source_key("/x", " ._  ", 0, &mut used);
    assert!(dots.starts_with("01_Save_"));
    let long_loc = "x".repeat(200);
    let long_key = safe_source_key("/x", &long_loc, 0, &mut used);
    assert!(long_key.len() <= 100);
    let long_key2 = safe_source_key("/x", &long_loc, 0, &mut used);
    assert!(long_key2.len() <= 100);
    assert_ne!(long_key, long_key2);
    assert!(long_key2.ends_with("_2"));
}

#[test]
fn group_save_entries_dedupes_and_merges_sources() {
    let entries = vec![
        json!({
            "app_id": 730,
            "game_name": "Counter-Strike 2",
            "source_path": "/saves/cs2",
            "location": "Steam Userdata",
            "folder_name": "730",
            "file_count": 2
        }),
        json!({
            "app_id": 730,
            "game_name": "Counter-Strike 2",
            "source_path": "/saves/cs2",
            "location": "Steam Userdata",
            "file_count": 3
        }),
        json!({
            "app_id": 730,
            "source_path": "/saves/cs2-extra",
            "location": "Custom",
            "folder_name": "730",
            "file_count": 1
        }),
        json!({
            "app_id": null,
            "source_path": "/saves/unknown",
            "location": "Public RUNE",
            "file_count": 4
        }),
        json!({"app_id": 1, "source_path": ""}),
    ];
    let grouped = group_save_entries(&entries);
    assert_eq!(grouped.len(), 2);
    let cs2 = &grouped[0];
    assert_eq!(cs2["app_id"], 730);
    assert_eq!(cs2["location"], "Games");
    assert_eq!(cs2["source_path"], "/saves/cs2");
    assert_eq!(cs2["file_count"], 3);
    let sources = cs2["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 2);
    assert_eq!(sources[0]["kind"], "steam_userdata");
    assert_eq!(sources[0]["file_count"], 2);
    assert!(
        sources[0]["storage_path"]
            .as_str()
            .unwrap()
            .starts_with("01_Steam Userdata_")
    );
    assert_eq!(sources[1]["kind"], "custom");
    assert_eq!(sources[1]["location"], "Custom");
    let unknown = &grouped[1];
    assert!(unknown["app_id"].is_null());
    assert_eq!(unknown["source_path"], "/saves/unknown");
    assert_eq!(unknown["sources"][0]["kind"], "emulator");
    assert_eq!(unknown["file_count"], 4);
    assert_eq!(unknown["location"], "Games");
}

#[test]
fn resolve_game_name_uses_cache_layers_and_sanitizes() {
    let cache = BTreeMap::from([(730_u64, "CS2".to_string())]);
    let db = BTreeMap::from([
        (730_u64, "From DB".to_string()),
        (570_u64, "Dota".to_string()),
    ]);
    let fix = |id: u64| {
        if id == 100 {
            Some("Fix Cache Name".to_string())
        } else {
            None
        }
    };
    assert_eq!(
        resolve_game_name("730", Some(&cache), Some(&db), &fix),
        (Some(730), "CS2".to_string(), "730 - CS2".to_string())
    );
    assert_eq!(
        resolve_game_name("570", Some(&cache), Some(&db), &fix),
        (Some(570), "Dota".to_string(), "570 - Dota".to_string())
    );
    assert_eq!(
        resolve_game_name("100", None, Some(&db), &fix),
        (
            Some(100),
            "Fix Cache Name".to_string(),
            "100 - Fix Cache Name".to_string()
        )
    );
    assert_eq!(
        resolve_game_name("999", None, None, &fix),
        (
            Some(999),
            "App 999".to_string(),
            "999 - App 999".to_string()
        )
    );
    let (app, raw, label) = resolve_game_name("Weird", None, None, &fix);
    assert_eq!(app, None);
    assert_eq!(raw, "Weird");
    assert_eq!(label, "Weird");
    let (_, name, label) = resolve_game_name(
        "100",
        None,
        Some(&BTreeMap::from([(100, "A:B/C?*".to_string())])),
        &fix,
    );
    // Cache map has id 100 with invalid chars.
    assert_eq!(name, "A:B/C?*");
    assert_eq!(label, "100 - A_B_C__");
    let (_, _, non_numeric_label) = resolve_game_name("a/b:c", None, None, &fix);
    assert_eq!(non_numeric_label, "a_b_c");
}

fn sample_entry() -> Value {
    json!({
        "app_id": 730,
        "game_name": "Counter-Strike 2",
        "label": "730 - Counter-Strike 2",
        "location": "Games",
        "source_path": "",
        "sources": [
            {
                "source_path": "",
                "location": "Steam Userdata",
                "folder_name": "730",
                "file_count": 2,
                "storage_path": "01_save"
            }
        ]
    })
}

#[test]
fn local_backup_copies_skips_unchanged_and_writes_meta() {
    let tmp = TempDir::new("cs-backup");
    let source = tmp.path().join("source");
    fs::create_dir_all(source.join("sub")).unwrap();
    fs::write(source.join("a.txt"), b"hello").unwrap();
    fs::write(source.join("sub").join("b.txt"), b"world!").unwrap();
    let mut entry = sample_entry();
    entry["sources"][0]["source_path"] = json!(source.display().to_string());
    let dest_root = tmp.path().join("backups");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let dest = backup_save_location_local(&entry, &dest_root, "2026-01-02T03:04:05", &log).unwrap();
    let dest_path = std::path::PathBuf::from(&dest);
    assert_eq!(
        dest_path,
        dest_root
            .join("SteaMidraAllSaves")
            .join("730 - Counter-Strike 2")
    );
    assert_eq!(
        fs::read(dest_path.join("01_save").join("a.txt")).unwrap(),
        b"hello"
    );
    assert_eq!(
        fs::read(dest_path.join("01_save").join("sub").join("b.txt")).unwrap(),
        b"world!"
    );
    let meta: Value =
        serde_json::from_str(&fs::read_to_string(dest_path.join("steamidra_meta.json")).unwrap())
            .unwrap();
    assert_eq!(meta["schema_version"], 2);
    assert_eq!(meta["app_id"], 730);
    assert_eq!(meta["game_name"], "Counter-Strike 2");
    assert_eq!(meta["location"], "Games");
    assert_eq!(meta["backed_up_at"], "2026-01-02T03:04:05");
    assert_eq!(meta["source_path"], source.display().to_string());
    assert_eq!(
        meta["sources"][0]["source_path"],
        source.display().to_string()
    );
    assert_eq!(meta["sources"][0]["storage_path"], "01_save");
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "  Backed up 2 file(s): 730 - Counter-Strike 2")
    );

    // A second run with the same files skips everything unchanged.
    let logs2: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log2 = |line: &str| logs2.borrow_mut().push(line.to_string());
    backup_save_location_local(&entry, &dest_root, "2026-01-02T03:05:00", &log2).unwrap();
    assert!(
        logs2.borrow().iter().any(
            |line| line == "  Backed up 0 file(s), skipped 2 unchanged: 730 - Counter-Strike 2"
        )
    );

    // Invalid root and missing source failures.
    let logs3: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log3 = |line: &str| logs3.borrow_mut().push(line.to_string());
    assert!(backup_save_location_local(&entry, std::path::Path::new(""), "t", &log3).is_none());
    assert!(
        logs3
            .borrow()
            .iter()
            .any(|line| line.starts_with("[!] Invalid destination root:"))
    );
    let mut missing = sample_entry();
    missing["sources"][0]["source_path"] = json!(tmp.path().join("missing").display().to_string());
    let logs4: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log4 = |line: &str| logs4.borrow_mut().push(line.to_string());
    assert!(backup_save_location_local(&missing, &dest_root, "t", &log4).is_none());
    assert!(
        logs4
            .borrow()
            .iter()
            .any(|line| line == "  [FAIL] No valid sources to back up: 730 - Counter-Strike 2")
    );
    assert!(
        logs4
            .borrow()
            .iter()
            .any(|line| line.starts_with("  [!] Source not found:"))
    );
}

#[test]
fn scan_backup_root_local_reads_flat_and_legacy_layouts() {
    let tmp = TempDir::new("cs-scan");
    let root = tmp.path().join("backups");
    assert_eq!(scan_backup_root_local(&root), json!({}));
    let saves = root.join("SteaMidraAllSaves");
    fs::create_dir_all(saves.join("_restore_safety")).unwrap();
    fs::create_dir_all(saves.join("_steamidra_meta")).unwrap();
    fs::create_dir_all(saves.join("No Meta")).unwrap();
    let flat = saves.join("730 - CS2");
    fs::create_dir_all(&flat).unwrap();
    fs::write(
        flat.join("steamidra_meta.json"),
        json!({
            "schema_version": 2,
            "app_id": 730,
            "game_name": "CS2",
            "sources": [{"source_path": "/saves/cs2"}, {"source_path": "/saves/cs2b"}],
            "backed_up_at": "2026-01-01T00:00:00"
        })
        .to_string(),
    )
    .unwrap();
    let legacy = saves.join("Games").join("Legacy Game");
    fs::create_dir_all(&legacy).unwrap();
    fs::write(
        legacy.join("steamidra_meta.json"),
        json!({
            "app_id": 100,
            "source_path": "/old/save"
        })
        .to_string(),
    )
    .unwrap();
    let result = scan_backup_root_local(&root);
    let all = &result["All Backups"];
    assert_eq!(all["folder_path"], saves.display().to_string());
    let games = all["games"].as_array().unwrap();
    assert_eq!(games.len(), 2);
    assert_eq!(games[0]["folder_name"], "730 - CS2");
    assert_eq!(games[0]["game_name"], "CS2");
    assert_eq!(games[0]["source_path"], "/saves/cs2");
    assert_eq!(games[0]["sources"].as_array().unwrap().len(), 2);
    assert_eq!(games[0]["schema_version"], 2);
    assert_eq!(games[0]["folder_path"], flat.display().to_string());
    assert_eq!(games[1]["folder_name"], "Legacy Game");
    assert_eq!(games[1]["schema_version"], 1);
    assert_eq!(games[1]["source_path"], "/old/save");
    assert_eq!(games[1]["backed_up_at"], "");
    assert_eq!(games[1]["sources"], json!([]));
}

#[test]
fn restore_local_schema_two_and_one_with_safety_backups() {
    let tmp = TempDir::new("cs-restore");
    let source = tmp.path().join("source");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("slot1.sav"), b"original").unwrap();
    let mut entry = sample_entry();
    entry["sources"][0]["source_path"] = json!(source.display().to_string());
    let dest_root = tmp.path().join("backups");
    let no_log = |_: &str| {};
    let dest = backup_save_location_local(&entry, &dest_root, "t0", &no_log).unwrap();
    // Update the live save after backup.
    fs::write(source.join("slot1.sav"), b"modified").unwrap();
    let meta: Value = serde_json::from_str(
        &fs::read_to_string(std::path::Path::new(&dest).join("steamidra_meta.json")).unwrap(),
    )
    .unwrap();
    let mut restore_entry = meta.clone();
    restore_entry["folder_path"] = json!(dest);
    restore_entry["folder_name"] = json!("730 - Counter-Strike 2");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let result = restore_save_entry(&restore_entry, &dest_root, "20260102_030405", &log);
    assert_eq!(result["ok"], true);
    assert_eq!(result["message"], "Restored 1 of 1 save location(s).");
    assert_eq!(fs::read(source.join("slot1.sav")).unwrap(), b"original");
    let safety_root = dest_root
        .join("SteaMidraAllSaves")
        .join("_restore_safety")
        .join("20260102_030405")
        .join("730 - Counter-Strike 2");
    let safety_entries: Vec<_> = fs::read_dir(&safety_root).unwrap().collect();
    assert_eq!(safety_entries.len(), 1);
    let safety_dir = safety_entries[0].as_ref().unwrap().path();
    assert_eq!(fs::read(safety_dir.join("slot1.sav")).unwrap(), b"modified");
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.starts_with("Safety backup -> "))
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.starts_with("Restored 1 file(s) to "))
    );
    let source_result = &result["results"][0];
    assert_eq!(source_result["ok"], true);
    assert_eq!(source_result["kind"], "steam_userdata");
    assert_eq!(source_result["message"], "Restored 1 file(s).");

    // Legacy schema 1 backup copies the payload directory itself.
    let legacy_backup = tmp.path().join("legacy_backup");
    fs::create_dir_all(&legacy_backup).unwrap();
    fs::write(legacy_backup.join("slot1.sav"), b"legacy").unwrap();
    fs::write(legacy_backup.join("steamidra_meta.json"), b"{}").unwrap();
    let legacy_entry = json!({
        "schema_version": 1,
        "folder_path": legacy_backup.display().to_string(),
        "source_path": source.display().to_string(),
        "folder_name": "Legacy",
        "location": "Steam Userdata"
    });
    fs::write(source.join("slot1.sav"), b"current").unwrap();
    let logs2: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log2 = |line: &str| logs2.borrow_mut().push(line.to_string());
    let result = restore_save_entry(&legacy_entry, &dest_root, "20260102_040506", &log2);
    assert_eq!(result["ok"], true);
    assert_eq!(fs::read(source.join("slot1.sav")).unwrap(), b"legacy");
    assert!(!source.join("steamidra_meta.json").exists());
    assert_eq!(result["results"][0]["kind"], "legacy");
}

#[test]
fn restore_failure_modes_and_summaries() {
    let tmp = TempDir::new("cs-fail");
    let no_log = |_: &str| {};
    let base = tmp.path();
    let entry_bad_schema =
        json!({"schema_version": 3, "folder_path": tmp.path().display().to_string()});
    let result = restore_save_entry(&entry_bad_schema, base, "t", &no_log);
    assert_eq!(result["ok"], false);
    assert_eq!(
        result["message"],
        "[FAIL] Unsupported backup schema_version=3. Cannot restore."
    );
    assert_eq!(result["results"], json!([]));

    let entry_no_sources = json!({
        "schema_version": 2,
        "folder_path": tmp.path().display().to_string(),
        "sources": []
    });
    let result = restore_save_entry(&entry_no_sources, base, "t", &no_log);
    assert_eq!(result["ok"], false);
    assert_eq!(
        result["message"],
        "[FAIL] schema_version 2 backup has no sources."
    );

    let entry_bad_source = json!({
        "schema_version": 1,
        "folder_path": tmp.path().display().to_string(),
        "source_path": ""
    });
    let result = restore_save_entry(&entry_bad_source, base, "t", &no_log);
    assert_eq!(result["ok"], false);
    assert_eq!(result["message"], "No valid source_path.");

    let entry_missing_folder = json!({
        "schema_version": 1,
        "folder_path": tmp.path().join("missing").display().to_string(),
        "source_path": tmp.path().join("dest").display().to_string()
    });
    let result = restore_save_entry(&entry_missing_folder, base, "t", &no_log);
    assert_eq!(result["ok"], false);
    assert!(
        result["message"]
            .as_str()
            .unwrap()
            .contains("Backup folder not found:")
    );

    // Missing payload and unwritable target produce per-source failures.
    let backup = tmp.path().join("backup");
    fs::create_dir_all(&backup).unwrap();
    let blocker = tmp.path().join("blocker");
    fs::write(&blocker, b"file").unwrap();
    let dest_parent_file = blocker.join("child");
    let entry = json!({
        "schema_version": 2,
        "folder_path": backup.display().to_string(),
        "folder_name": "Game",
        "sources": [
            {"source_path": tmp.path().join("dest").display().to_string(), "storage_path": "missing_payload", "kind": "custom", "location": "Custom"},
            {"source_path": dest_parent_file.display().to_string(), "storage_path": "missing_payload2", "kind": "custom", "location": "Custom"}
        ]
    });
    let result = restore_save_entry(&entry, base, "20260102_050607", &no_log);
    assert_eq!(result["ok"], false);
    let results = result["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["ok"], false);
    assert!(
        results[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("Backup payload not found:")
    );
    assert_eq!(results[1]["ok"], false);
    assert_eq!(
        results[1]["message"],
        "Backup payload not found: missing_payload2"
    );
    assert!(
        result["message"]
            .as_str()
            .unwrap()
            .starts_with("Restored 0 of 2 save location(s). Failures:")
    );

    // Target path blocked by a file parent.
    let payload_dir = backup.join("payload");
    fs::create_dir_all(&payload_dir).unwrap();
    fs::write(payload_dir.join("a.sav"), b"a").unwrap();
    let entry2 = json!({
        "schema_version": 2,
        "folder_path": backup.display().to_string(),
        "sources": [
            {"source_path": dest_parent_file.display().to_string(), "storage_path": "payload", "kind": "custom", "location": "Custom"}
        ]
    });
    let result = restore_save_entry(&entry2, base, "20260102_060708", &no_log);
    assert_eq!(result["results"][0]["ok"], false);
    assert_eq!(
        result["results"][0]["message"],
        "Target path is not writable or creatable."
    );

    // Helper-level coverage.
    let (ok, msg) = restore_summary(&[]);
    assert!(!ok);
    assert_eq!(msg, "No save locations were restored.");
    assert_eq!(
        restore_game_label(&json!({"folder_name": "A/B:C"}).clone()),
        "A_B_C"
    );
    assert_eq!(restore_game_label(&json!({}).clone()), "unknown");
    assert_eq!(schema_version(&json!({"schema_version": "2"})), "2");
    assert_eq!(schema_version(&json!({"schema_version": 1.0})), "1");
    assert_eq!(schema_version(&json!({"schema_version": "weird"})), "weird");
    assert_eq!(schema_version(&json!({})), "1");
    assert!(normalize_path("").is_none());
    assert_eq!(
        normalize_path("/tmp/x"),
        Some(std::path::PathBuf::from("/tmp/x"))
    );
    assert!(target_can_be_created(
        &tmp.path().join("new_dir").join("child")
    ));
    assert!(!target_can_be_created(&dest_parent_file));
    // entry_sources/entry_meta helpers.
    let sources = entry_sources(&json!({
        "location": "Custom",
        "source_path": "/x/y.sav",
        "sources": [{"source_path": "/x/y.sav", "location": "Custom", "storage_path": "01_custom"}]
    }));
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0]["storage_path"], "01_custom");
    let meta = entry_meta(
        &json!({"app_id": 5, "game_name": "Five", "location": "Games"}),
        &sources,
        "2026-01-01T00:00:00",
    );
    assert_eq!(meta["schema_version"], 2);
    assert_eq!(meta["source_path"], "/x/y.sav");
    assert_eq!(meta["backed_up_at"], "2026-01-01T00:00:00");
}

struct FakeDrive {
    children: BTreeMap<String, Vec<DriveItem>>,
    files: BTreeMap<String, Vec<u8>>,
}

impl DriveClient for FakeDrive {
    fn list_children(&self, parent_id: &str) -> Result<Vec<DriveItem>, DriveOpError> {
        Ok(self.children.get(parent_id).cloned().unwrap_or_default())
    }

    fn create_folder(&self, _name: &str, _parent_id: &str) -> Result<String, DriveOpError> {
        Err(DriveOpError::Other("unused".to_string()))
    }

    fn upload_file(
        &self,
        _local_path: &std::path::Path,
        _name: &str,
        _parent_id: &str,
        _existing_id: Option<&str>,
    ) -> Result<(), DriveOpError> {
        Err(DriveOpError::Other("unused".to_string()))
    }

    fn download_file(
        &self,
        file_id: &str,
        local_path: &std::path::Path,
    ) -> Result<(), DriveOpError> {
        let bytes = self
            .files
            .get(file_id)
            .ok_or_else(|| DriveOpError::Other("missing file".to_string()))?;
        fs::write(local_path, bytes).map_err(|err| DriveOpError::Other(err.to_string()))
    }

    fn get_media_bytes(&self, _file_id: &str) -> Result<Vec<u8>, DriveOpError> {
        Err(DriveOpError::Other("unused".to_string()))
    }
}

#[test]
fn restore_drive_entry_downloads_folder_and_restores_saves() {
    let tmp = TempDir::new("cs-drive-restore");
    let live = tmp.path().join("live");
    fs::create_dir_all(&live).unwrap();
    fs::write(live.join("slot1.sav"), b"current").unwrap();
    let mut children = BTreeMap::new();
    children.insert(
        "folder-1".to_string(),
        vec![DriveItem {
            id: "sub-1".to_string(),
            name: "01_save".to_string(),
            mime_type: "application/vnd.google-apps.folder".to_string(),
            size: None,
        }],
    );
    children.insert(
        "sub-1".to_string(),
        vec![DriveItem {
            id: "file-1".to_string(),
            name: "slot1.sav".to_string(),
            mime_type: "application/octet-stream".to_string(),
            size: Some(3),
        }],
    );
    let mut files = BTreeMap::new();
    files.insert("file-1".to_string(), b"saved".to_vec());
    let drive = FakeDrive { children, files };
    let backups = tmp.path().join("backups");
    let entry = json!({
        "schema_version": 2,
        "folder_id": "folder-1",
        "folder_name": "730 - Test",
        "game_name": "730 - Test",
        "sources": [{
            "source_path": live.display().to_string(),
            "storage_path": "01_save",
            "kind": "custom",
            "location": "Custom"
        }]
    });
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let result = restore_drive_entry(
        &entry,
        &drive,
        tmp.path(),
        &backups,
        "20260102_070809",
        &log,
    );
    assert_eq!(result["ok"], true);
    assert_eq!(fs::read(live.join("slot1.sav")).unwrap(), b"saved");
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Downloading from Google Drive...")
    );

    let missing = json!({"schema_version": 2});
    let result = restore_drive_entry(&missing, &drive, tmp.path(), &backups, "t", &log);
    assert_eq!(result["ok"], false);
    assert_eq!(result["message"], "No folder_id in entry.");
}
