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

//! Tests for the Uplay R1/R2 DLC unlockers (port of
//! `sff/dlc_unlockers/uplay_r1.py` and `uplay_r2.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use sff_core::uplay_unlockers::{UplayVariant, config_json, install, is_installed, uninstall};

#[test]
fn config_json_matches_the_indent_two_python_format() {
    assert_eq!(
        config_json(),
        "{\n  \"logging\": false,\n  \"lang\": \"default\",\n  \"blacklist\": []\n}"
    );
}

#[test]
fn r1_install_and_uninstall_roundtrip() {
    let tmp = TempDir::new("uplay-r1");
    let game = tmp.path().join("game");
    let pack = tmp.path().join("pack");
    fs::create_dir_all(&game).unwrap();
    fs::create_dir_all(&pack).unwrap();
    let original = b"original-loader";
    let unlocker = b"uplay-r1-unlocker";
    fs::write(game.join("uplay_r1_loader.dll"), original).unwrap();
    fs::write(pack.join("uplay_r1_loader.dll"), unlocker).unwrap();
    assert!(!is_installed(UplayVariant::R1, &game));

    install(UplayVariant::R1, &game, Some(&pack)).unwrap();
    assert!(is_installed(UplayVariant::R1, &game));
    assert_eq!(
        fs::read(game.join("uplay_r1_loader.dll")).unwrap(),
        unlocker
    );
    assert_eq!(
        fs::read(game.join("uplay_r1_loader_o.dll")).unwrap(),
        original
    );
    assert_eq!(
        fs::read_to_string(game.join("UplayR1Unlocker.jsonc")).unwrap(),
        config_json()
    );

    uninstall(UplayVariant::R1, &game).unwrap();
    assert!(!is_installed(UplayVariant::R1, &game));
    assert_eq!(
        fs::read(game.join("uplay_r1_loader.dll")).unwrap(),
        original
    );
    assert!(!game.join("uplay_r1_loader_o.dll").exists());
    assert!(!game.join("UplayR1Unlocker.jsonc").exists());
}

#[test]
fn r1_install_reports_missing_dlls() {
    let tmp = TempDir::new("uplay-r1-missing");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let err = install(UplayVariant::R1, &game, None).unwrap_err();
    assert!(err.starts_with("Original DLL not found:"));

    fs::write(game.join("uplay_r1_loader.dll"), b"orig").unwrap();
    let err = install(UplayVariant::R1, &game, Some(&tmp.path().join("nopack"))).unwrap_err();
    assert!(err.starts_with("Uplay R1 Unlocker DLL not found:"));
    // Backup was created before the unlocker DLL check failed.
    assert!(game.join("uplay_r1_loader_o.dll").exists());
}

#[test]
fn r2_install_accepts_backup_only_and_removes_stray_pack_dll() {
    let tmp = TempDir::new("uplay-r2");
    let game = tmp.path().join("game");
    let pack = tmp.path().join("pack");
    fs::create_dir_all(&game).unwrap();
    fs::create_dir_all(&pack).unwrap();
    fs::write(game.join("upc_r2_loader_o.dll"), b"orig-r2").unwrap();
    fs::write(pack.join("UplayR2Unlocker.dll"), b"r2-unlocker").unwrap();

    install(UplayVariant::R2, &game, Some(&pack)).unwrap();
    assert!(is_installed(UplayVariant::R2, &game));
    assert_eq!(
        fs::read(game.join("upc_r2_loader.dll")).unwrap(),
        b"r2-unlocker"
    );
    assert_eq!(
        fs::read_to_string(game.join("UplayR2Unlocker.jsonc")).unwrap(),
        config_json()
    );

    fs::write(game.join("UplayR2Unlocker.dll"), b"stray").unwrap();
    uninstall(UplayVariant::R2, &game).unwrap();
    assert_eq!(
        fs::read(game.join("upc_r2_loader.dll")).unwrap(),
        b"orig-r2"
    );
    assert!(!game.join("UplayR2Unlocker.dll").exists());
    assert!(!game.join("upc_r2_loader_o.dll").exists());
}

#[test]
fn r2_install_requires_target_or_backup() {
    let tmp = TempDir::new("uplay-r2-missing");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let err = install(UplayVariant::R2, &game, None).unwrap_err();
    assert!(err.starts_with("Target DLL not found:"));
}

#[test]
fn is_installed_requires_config_and_backup() {
    let tmp = TempDir::new("uplay-installed");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("UplayR2Unlocker.jsonc"), config_json()).unwrap();
    assert!(!is_installed(UplayVariant::R2, &game));
    fs::remove_file(game.join("UplayR2Unlocker.jsonc")).unwrap();
    fs::write(game.join("upc_r2_loader_o.dll"), b"orig").unwrap();
    assert!(!is_installed(UplayVariant::R2, &game));
}
