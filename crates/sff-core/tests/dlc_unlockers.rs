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

//! Tests for the shared DLC unlocker helpers (port of
//! `sff/dlc_unlockers/validation.py` and `steam_dll_utils.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use sff_core::dlc_unlockers::{
    check_disk_space, check_file_in_use, detect_steam_architecture, find_all_steam_api_locations,
    find_steam_api_dll, validate_app_id, validate_dlc_ids, validate_dll_file,
    validate_game_directory, validate_write_permissions,
};

#[test]
fn directory_and_write_validation() {
    let tmp = TempDir::new("dlc-validate");
    let game = tmp.path().join("game");
    assert!(validate_game_directory(&game).is_err());
    fs::write(&game, "file").unwrap();
    assert!(validate_game_directory(&game).is_err());
    fs::remove_file(&game).unwrap();
    fs::create_dir_all(&game).unwrap();
    assert!(validate_game_directory(&game).is_ok());

    assert!(validate_write_permissions(&game).is_ok());
    assert!(!game.join(".sff_write_test").exists());
    assert!(validate_write_permissions(&tmp.path().join("missing")).is_err());

    let dll = game.join("steam_api64.dll");
    assert!(validate_dll_file(&dll).is_err());
    fs::write(&dll, b"MZ").unwrap();
    assert!(validate_dll_file(&dll).is_ok());
    assert!(validate_dll_file(&game).is_err());
}

#[test]
fn disk_space_check_accepts_small_requirement() {
    let tmp = TempDir::new("dlc-space");
    assert!(check_disk_space(tmp.path(), 1).is_ok());
    assert!(check_disk_space(tmp.path(), u64::MAX).is_err());
}

#[test]
fn app_and_dlc_id_validation() {
    assert!(validate_app_id(730).is_ok());
    assert_eq!(
        validate_app_id(0).unwrap_err(),
        "Invalid App ID: 0 (must be positive)"
    );
    assert_eq!(
        validate_app_id(2_147_483_648).unwrap_err(),
        "App ID too large: 2147483648"
    );
    assert!(validate_dlc_ids(&[1, 730, 2_147_483_647]).is_ok());
    assert!(validate_dlc_ids(&[]).is_ok());
    assert_eq!(
        validate_dlc_ids(&[0]).unwrap_err(),
        "Invalid DLC ID: 0 (must be positive)"
    );
    assert_eq!(
        validate_dlc_ids(&[2_147_483_648]).unwrap_err(),
        "DLC ID too large: 2147483648"
    );
}

#[test]
fn file_in_use_check_is_ok_for_missing_or_openable_files() {
    let tmp = TempDir::new("dlc-inuse");
    assert!(check_file_in_use(&tmp.path().join("missing.dll")).is_ok());
    let file = tmp.path().join("open.dll");
    fs::write(&file, b"x").unwrap();
    assert!(check_file_in_use(&file).is_ok());
}

#[test]
fn steam_api_dll_discovery_and_architecture() {
    let tmp = TempDir::new("dlc-dll");
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("bin").join("x64")).unwrap();
    assert!(detect_steam_architecture(&game, "_o").is_none());
    assert!(find_steam_api_dll(&game, "steam_api64.dll", true).is_none());

    fs::write(game.join("bin").join("x64").join("steam_api64.dll"), b"x").unwrap();
    assert_eq!(detect_steam_architecture(&game, "_o"), Some("64"));
    let found = find_steam_api_dll(&game, "steam_api64.dll", true).unwrap();
    assert_eq!(found, game.join("bin").join("x64").join("steam_api64.dll"));

    // Root-level backups are checked before subdirectories (predecessor order).
    fs::write(game.join("steam_api_o.dll"), b"x").unwrap();
    assert_eq!(detect_steam_architecture(&game, "_o"), Some("32"));
    assert_eq!(
        detect_steam_architecture(&tmp.path().join("empty"), "_o"),
        None
    );

    let backup_only = tmp.path().join("backup_only");
    fs::create_dir_all(&backup_only).unwrap();
    fs::write(backup_only.join("steam_api_o.dll"), b"x").unwrap();
    assert_eq!(detect_steam_architecture(&backup_only, "_o"), Some("32"));
    assert!(find_steam_api_dll(&backup_only, "steam_api.dll", true).is_none());
    assert!(find_steam_api_dll(&backup_only, "steam_api_o.dll", true).is_none());
    assert!(find_steam_api_dll(&backup_only, "steam_api_o.dll", false).is_some());
}

#[test]
fn find_all_locations_sorts_by_depth_then_path() {
    let tmp = TempDir::new("dlc-locations");
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("deep").join("bin")).unwrap();
    fs::write(game.join("steam_api.dll"), b"x").unwrap();
    fs::write(game.join("steam_api64.dll"), b"x").unwrap();
    fs::write(game.join("deep").join("steam_api.dll"), b"x").unwrap();
    fs::write(game.join("deep").join("bin").join("steam_api64.dll"), b"x").unwrap();
    fs::write(game.join("deep").join("steam_api64_o.dll"), b"x").unwrap();

    let locations = find_all_steam_api_locations(&game, "_o");
    let summary: Vec<(String, &str)> = locations
        .iter()
        .map(|loc| {
            (
                loc.directory
                    .strip_prefix(&game)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
                loc.arch,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("".to_string(), "32"),
            ("".to_string(), "64"),
            ("deep".to_string(), "32"),
            ("deep/bin".to_string(), "64"),
        ]
    );
    assert!(find_all_steam_api_locations(&tmp.path().join("empty"), "_o").is_empty());
}
