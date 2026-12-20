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

//! Tests for backups and the `midra://` URI handler (`sff/backup.py`,
//! `sff/uri_handler.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;

use common::TempDir;
use sff_core::backup::{
    backup_size, cleanup_old_backups, create_backup, list_backups, restore_backup, verify_backup,
};
use sff_core::uri_handler::{
    PROTOCOL_NAME, ParsedUri, check_args_for_uri, parse_uri, registry_key_path,
    registry_values_for_exe,
};

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn backup_file_and_folder_roundtrip() {
    let tmp = TempDir::new("bk-rt");
    let backups = tmp.path().join("backups");
    let source_file = tmp.path().join("settings.bin");
    write_file(&source_file, b"binary-data");
    let created = create_backup(&backups, &source_file, None, "20250102_030405", 5).unwrap();
    assert_eq!(
        created.file_name().unwrap().to_str().unwrap(),
        "settings.bin_20250102_030405"
    );
    assert_eq!(fs::read(&created).unwrap(), b"binary-data");

    let named = create_backup(
        &backups,
        &source_file,
        Some("preupdate"),
        "20250102_030406",
        5,
    )
    .unwrap();
    assert_eq!(
        named.file_name().unwrap().to_str().unwrap(),
        "preupdate_20250102_030406"
    );

    assert!(create_backup(&backups, &tmp.path().join("missing"), None, "t", 5).is_none());

    let source_dir = tmp.path().join("game");
    write_file(&source_dir.join("a.txt"), b"a");
    write_file(&source_dir.join("sub/b.txt"), b"b");
    let dir_backup = create_backup(&backups, &source_dir, None, "20250102_030407", 5).unwrap();
    assert_eq!(
        dir_backup.file_name().unwrap().to_str().unwrap(),
        "game_20250102_030407"
    );
    assert_eq!(fs::read(dir_backup.join("sub/b.txt")).unwrap(), b"b");
    assert!(verify_backup(&dir_backup));

    // Restore folder over an existing destination; files replaced.
    write_file(&source_dir.join("extra.txt"), b"extra");
    assert!(restore_backup(&dir_backup, &source_dir));
    assert_eq!(fs::read(source_dir.join("a.txt")).unwrap(), b"a");
    assert!(!source_dir.join("extra.txt").exists());

    // Restore a file over an existing one.
    write_file(&source_file, b"changed");
    assert!(restore_backup(&created, &source_file));
    assert_eq!(fs::read(&source_file).unwrap(), b"binary-data");
    assert!(!restore_backup(
        &tmp.path().join("missing-backup"),
        &source_file
    ));
}

#[test]
fn backup_listing_cleanup_verify_and_size() {
    let tmp = TempDir::new("bk-list");
    let backups = tmp.path().join("backups");
    fs::create_dir_all(&backups).unwrap();
    let source = tmp.path().join("appmanifest_730.acf");
    write_file(&source, b"acf");

    for (index, stamp) in ["20250101_000001", "20250101_000002", "20250101_000003"]
        .iter()
        .enumerate()
    {
        let backup = create_backup(&backups, &source, None, stamp, 5).unwrap();
        // Ensure deterministic mtimes for sorting: older stamps get older times.
        let time = std::time::SystemTime::UNIX_EPOCH
            + std::time::Duration::from_secs(1_700_000_000 + index as u64);
        fs::File::options()
            .write(true)
            .open(&backup)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }
    let other = backups.join("other_20240101_000000");
    write_file(&other, b"12345");
    fs::File::options()
        .write(true)
        .open(&other)
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(100))
        .unwrap();

    let listed = list_backups(&backups, None);
    assert_eq!(listed.len(), 4);
    assert_eq!(
        listed[0].file_name().unwrap().to_str().unwrap(),
        "appmanifest_730.acf_20250101_000003"
    );
    let filtered = list_backups(&backups, Some("appmanifest_730.acf"));
    assert_eq!(filtered.len(), 3);
    assert_eq!(backup_size(&backups), 3 * 3 + 5);

    // Retention 2 removes the oldest matching backup only.
    cleanup_old_backups(&backups, "appmanifest_730.acf", 2);
    let remaining = list_backups(&backups, Some("appmanifest_730.acf"));
    assert_eq!(remaining.len(), 2);
    assert!(backups.join("other_20240101_000000").exists());
    assert!(!backups.join("appmanifest_730.acf_20250101_000001").exists());

    // Verify rejects empty files / empty dirs.
    write_file(&backups.join("empty_file"), b"");
    assert!(!verify_backup(&backups.join("empty_file")));
    fs::create_dir_all(backups.join("empty_dir")).unwrap();
    assert!(!verify_backup(&backups.join("empty_dir")));
    assert!(!verify_backup(&tmp.path().join("missing")));
}

#[test]
fn parse_midra_uris() {
    assert_eq!(
        parse_uri("midra://download/12345"),
        Some(ParsedUri {
            action: "download".to_string(),
            app_id: 12345
        })
    );
    assert_eq!(
        parse_uri("  MIDRA://INSTALL/730  "),
        Some(ParsedUri {
            action: "install".to_string(),
            app_id: 730
        })
    );
    assert_eq!(
        parse_uri("midra://download/install/440"),
        Some(ParsedUri {
            action: "download_install".to_string(),
            app_id: 440
        })
    );
    assert_eq!(
        parse_uri("midra://Download/Install/999"),
        Some(ParsedUri {
            action: "download_install".to_string(),
            app_id: 999
        })
    );
    for bad in [
        "",
        "steam://run/730",
        "midra://download/",
        "midra://download/abc",
        "midra://download/730/extra",
        "midra://remove/730",
        "midra://download/730?x=1",
    ] {
        assert_eq!(parse_uri(bad), None, "expected {bad} to be rejected");
    }
}

#[test]
fn uri_args_and_registry_values() {
    let args = vec![
        "--flag".to_string(),
        "midra://download/730".to_string(),
        "midra://install/1".to_string(),
    ];
    assert_eq!(
        check_args_for_uri(&args),
        Some(ParsedUri {
            action: "download".to_string(),
            app_id: 730
        })
    );
    assert_eq!(check_args_for_uri(&["--open".to_string()]), None);
    assert_eq!(check_args_for_uri(&[]), None);

    let values = registry_values_for_exe("C:/Apps/SteaMidra.exe");
    assert_eq!(
        values,
        vec![
            ("".to_string(), "URL:SteaMidra Protocol".to_string()),
            ("URL Protocol".to_string(), String::new()),
            (
                "DefaultIcon".to_string(),
                "\"C:/Apps/SteaMidra.exe\",1".to_string()
            ),
            (
                "shell\\open\\command".to_string(),
                "\"C:/Apps/SteaMidra.exe\" \"%1\"".to_string()
            ),
        ]
    );
    assert_eq!(PROTOCOL_NAME, "midra");
    assert_eq!(registry_key_path(), r"Software\Classes\midra");
}
