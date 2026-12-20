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

//! Tests for the Steam-userdata save backup/restore/list helpers in
//! `sff/cloud/cloud_saves.py`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::TempDir;
use sff_core::cloud_saves::{backup_steam_save, format_size, list_steam_games, restore_steam_save};

fn touch(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn format_size_matches_predecessor() {
    assert_eq!(format_size(0), "0.0 B");
    assert_eq!(format_size(1023), "1023.0 B");
    assert_eq!(format_size(1024), "1.0 KB");
    assert_eq!(format_size(1536), "1.5 KB");
    assert_eq!(format_size(1024 * 1024), "1.0 MB");
    assert_eq!(format_size(1024 * 1024 * 1024), "1.0 GB");
    assert_eq!(format_size(1024u64.pow(4)), "1.0 TB");
}

#[test]
fn list_steam_games_resolves_from_acf_and_fallbacks() {
    let dir = TempDir::new("cloud_list_games");
    let steam = dir.path();
    let userdata = steam.join("userdata").join("12345");
    touch(&userdata.join("730").join("remote").join("save.sav"), b"s");
    touch(&userdata.join("220").join("remote").join("save.sav"), b"s");
    touch(&userdata.join("999").join("remote").join("save.sav"), b"s");
    touch(&userdata.join("555").join("remote").join("save.sav"), b"s");
    touch(&userdata.join("100").join("save.sav"), b"no-remote");
    touch(&userdata.join("440").join("remote").join("save.sav"), b"s");
    touch(&userdata.join("notanid").join("remote").join("x"), b"s");
    touch(
        &steam.join("steamapps").join("appmanifest_730.acf"),
        b"\"AppState\"\n{\n \"appid\" \"730\"\n \"name\" \"Counter-Strike 2\"\n}\n",
    );
    let fix_cache: BTreeMap<u64, String> = BTreeMap::from([
        (220, "Half-Life 2".to_string()),
        (100, "Ignored".to_string()),
    ]);
    let all_games: BTreeMap<u64, String> = BTreeMap::from([(999, "Mystery".to_string())]);
    let store_lookup = |app_id: u64| -> Option<String> {
        if app_id == 555 {
            Some("Store App".to_string())
        } else {
            None
        }
    };
    let games = list_steam_games(
        steam,
        "12345",
        &|app_id| fix_cache.get(&app_id).cloned(),
        &|app_id| all_games.get(&app_id).cloned(),
        &store_lookup,
    );
    assert_eq!(
        games,
        vec![
            (730, "Counter-Strike 2".to_string()),
            (220, "Half-Life 2".to_string()),
            (999, "Mystery".to_string()),
            (555, "Store App".to_string()),
            (440, "App 440".to_string()),
        ]
    );
    let empty = list_steam_games(steam, "missing", &|_| None, &|_| None, &|_| None);
    assert!(empty.is_empty());
    let unresolved = list_steam_games(steam, "12345", &|_| None, &|_| None, &|_| None);
    assert!(
        unresolved
            .iter()
            .any(|(id, name)| *id == 220 && name == "App 220")
    );
    assert!(
        unresolved
            .iter()
            .any(|(id, name)| *id == 440 && name == "App 440")
    );
    assert!(
        unresolved
            .iter()
            .any(|(id, name)| *id == 730 && name == "Counter-Strike 2")
    );
}

#[test]
fn backup_and_restore_steam_save_with_safety_and_custom_paths() {
    let dir = TempDir::new("cloud_steam_backup");
    let steam = dir.path().join("steam");
    let userdata_app = steam.join("userdata").join("12345").join("730");
    let remote = userdata_app.join("remote");
    touch(&remote.join("save.sav"), b"original");
    touch(&remote.join("sub").join("data.bin"), b"data");
    let custom_save = dir.path().join("custom_saves_folder");
    touch(&custom_save.join("profile.sav"), b"custom");
    let dest_root = dir.path().join("backups");
    let backup_dir = dir.path().join("cloud_backup_dir");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());

    let backup = backup_steam_save(
        &steam,
        "12345",
        730,
        "Counter-Strike 2",
        &dest_root,
        &|app_id| {
            if app_id == 730 {
                vec![custom_save.clone()]
            } else {
                vec![]
            }
        },
        &log,
    )
    .unwrap();
    assert_eq!(backup, dest_root.join("Counter-Strike 2 [730]"));
    assert_eq!(
        fs::read(backup.join("remote").join("save.sav")).unwrap(),
        b"original"
    );
    assert_eq!(
        fs::read(backup.join("remote").join("sub").join("data.bin")).unwrap(),
        b"data"
    );
    assert_eq!(
        fs::read(
            backup
                .join("custom_saves")
                .join("custom_saves_folder")
                .join("profile.sav")
        )
        .unwrap(),
        b"custom"
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Backed up 2 file(s)"))
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Backed up 1 custom save file(s)"))
    );

    let missing = backup_steam_save(
        &steam,
        "12345",
        999,
        "Missing",
        &dest_root,
        &|_| vec![],
        &log,
    );
    assert_eq!(missing, None);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("No remote/ folder found"))
    );

    fs::write(remote.join("save.sav"), b"modified").unwrap();
    let restored = restore_steam_save(
        &backup,
        &steam,
        "12345",
        730,
        &backup_dir,
        "20250102_030405",
        &log,
    );
    assert!(restored);
    assert_eq!(fs::read(remote.join("save.sav")).unwrap(), b"original");
    let safety = backup_dir
        .join("730")
        .join("pre_restore_20250102_030405")
        .join("save.sav");
    assert_eq!(fs::read(safety).unwrap(), b"modified");
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Safety backup of current saves"))
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Restored 2 file(s)"))
    );

    let missing_restore = restore_steam_save(
        &dest_root.join("nope"),
        &steam,
        "12345",
        730,
        &backup_dir,
        "t",
        &log,
    );
    assert!(!missing_restore);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Backup remote/ folder not found"))
    );
}
