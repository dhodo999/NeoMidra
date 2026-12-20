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

//! Tests for CreamAPI and SmokeAPI unlockers (port of
//! `sff/dlc_unlockers/creamapi.py` and `smokeapi.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::PathBuf;

use common::TempDir;
use sff_core::dlc_unlockers::{
    creamapi_generate_ini, creamapi_install, creamapi_is_installed, creamapi_uninstall,
    smokeapi_config_json, smokeapi_detect_proxy_mode, smokeapi_install, smokeapi_is_installed,
    smokeapi_uninstall,
};

#[test]
fn creamapi_ini_matches_the_predecessor_layout() {
    let ini = creamapi_generate_ini(&[100, 200], 730);
    assert_eq!(
        ini,
        "; CreamAPI Configuration for App ID 730\n\
         \n\
         [steam]\n\
         appid = 730\n\
         unlockall = false\n\
         orgapi = steam_api_o.dll\n\
         orgapi64 = steam_api64_o.dll\n\
         extraprotection = false\n\
         forceoffline = false\n\
         \n\
         [steam_misc]\n\
         disableuserinterface = false\n\
         \n\
         [dlc]\n\
         100 = DLC_100\n\
         200 = DLC_200"
    );
    assert!(creamapi_generate_ini(&[], 10).ends_with("[dlc]"));
}

#[test]
fn creamapi_install_and_uninstall_roundtrip() {
    let tmp = TempDir::new("creamapi");
    let game = tmp.path().join("game");
    let pack = tmp.path().join("pack");
    fs::create_dir_all(&game).unwrap();
    fs::create_dir_all(&pack).unwrap();
    fs::write(game.join("steam_api64.dll"), b"orig64").unwrap();
    fs::write(pack.join("cream.dll"), b"cream64").unwrap();
    assert!(!creamapi_is_installed(&game));

    let provider = |arch: &str| {
        if arch == "64" {
            Some(pack.join("cream.dll"))
        } else {
            None
        }
    };
    creamapi_install(&game, &[100, 200], 730, &provider).unwrap();
    assert!(creamapi_is_installed(&game));
    assert_eq!(fs::read(game.join("steam_api64.dll")).unwrap(), b"cream64");
    assert_eq!(fs::read(game.join("steam_api64_o.dll")).unwrap(), b"orig64");
    assert_eq!(
        fs::read_to_string(game.join("cream_api.ini")).unwrap(),
        creamapi_generate_ini(&[100, 200], 730)
    );

    creamapi_uninstall(&game).unwrap();
    assert!(!creamapi_is_installed(&game));
    assert_eq!(fs::read(game.join("steam_api64.dll")).unwrap(), b"orig64");
    assert!(!game.join("steam_api64_o.dll").exists());
    assert!(!game.join("cream_api.ini").exists());
}

#[test]
fn creamapi_install_reports_validation_and_dll_errors() {
    let tmp = TempDir::new("creamapi-errors");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let none = |_: &str| None::<PathBuf>;
    let err = creamapi_install(&game, &[1], 0, &none).unwrap_err();
    assert!(err.contains("Invalid App ID"));
    let err = creamapi_install(&game, &[0], 730, &none).unwrap_err();
    assert!(err.contains("Invalid DLC ID"));
    let err = creamapi_install(&game, &[1], 730, &none).unwrap_err();
    assert!(err.starts_with("Could not detect game architecture"));

    fs::write(game.join("steam_api.dll"), b"orig32").unwrap();
    let err = creamapi_install(&game, &[1], 730, &none).unwrap_err();
    assert_eq!(err, "Could not find CreamAPI DLL for architecture 32");
    // Backup is created before the DLL provider is consulted.
    assert_eq!(fs::read(game.join("steam_api_o.dll")).unwrap(), b"orig32");
}

#[test]
fn creamapi_is_installed_detects_nested_config() {
    let tmp = TempDir::new("creamapi-installed");
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("bin")).unwrap();
    fs::write(game.join("bin").join("cream_api.ini"), "x").unwrap();
    assert!(creamapi_is_installed(&game));
}

#[test]
fn smokeapi_config_json_matches_python_indent_format() {
    assert_eq!(
        smokeapi_config_json(&[]),
        "{\n  \"$version\": 4,\n  \"logging\": false,\n  \"log_steam_http\": false,\n  \
         \"default_app_status\": \"unlocked\",\n  \"override_app_status\": {},\n  \
         \"override_dlc_status\": {},\n  \"auto_inject_inventory\": true,\n  \
         \"extra_inventory_items\": [],\n  \"extra_dlcs\": {}\n}"
    );
    let with_dlcs = smokeapi_config_json(&[100, 200]);
    assert!(with_dlcs.ends_with("  \"extra_dlcs\": {\n    \"100\": {},\n    \"200\": {}\n  }\n}"));
}

#[test]
fn smokeapi_install_multi_location_and_uninstall_roundtrip() {
    let tmp = TempDir::new("smokeapi");
    let game = tmp.path().join("game");
    let pack = tmp.path().join("pack");
    fs::create_dir_all(game.join("bin").join("x64")).unwrap();
    fs::create_dir_all(&pack).unwrap();
    fs::write(game.join("steam_api.dll"), b"orig32").unwrap();
    fs::write(
        game.join("bin").join("x64").join("steam_api64.dll"),
        b"orig64",
    )
    .unwrap();
    fs::write(pack.join("smoke_api32.dll"), b"smoke32").unwrap();
    fs::write(pack.join("smoke_api64.dll"), b"smoke64").unwrap();
    assert!(!smokeapi_is_installed(&game));

    smokeapi_install(&game, &[100], 730, Some(&pack)).unwrap();
    assert!(smokeapi_is_installed(&game));
    assert_eq!(fs::read(game.join("steam_api.dll")).unwrap(), b"smoke32");
    assert_eq!(fs::read(game.join("steam_api_o.dll")).unwrap(), b"orig32");
    assert_eq!(
        fs::read(game.join("bin").join("x64").join("steam_api64.dll")).unwrap(),
        b"smoke64"
    );
    assert_eq!(
        fs::read(game.join("bin").join("x64").join("steam_api64_o.dll")).unwrap(),
        b"orig64"
    );
    let config = fs::read_to_string(game.join("SmokeAPI.config.json")).unwrap();
    assert_eq!(config, smokeapi_config_json(&[100]));
    assert!(
        game.join("bin")
            .join("x64")
            .join("SmokeAPI.config.json")
            .exists()
    );

    // Stray release DLLs are removed by uninstall.
    fs::write(game.join("smoke_api64.dll"), b"stray").unwrap();
    smokeapi_uninstall(&game).unwrap();
    assert!(!smokeapi_is_installed(&game));
    assert_eq!(fs::read(game.join("steam_api.dll")).unwrap(), b"orig32");
    assert_eq!(
        fs::read(game.join("bin").join("x64").join("steam_api64.dll")).unwrap(),
        b"orig64"
    );
    assert!(!game.join("SmokeAPI.config.json").exists());
    assert!(!game.join("smoke_api64.dll").exists());
}

#[test]
fn smokeapi_prefers_creaminstaller_dll_names() {
    let tmp = TempDir::new("smokeapi-names");
    let game = tmp.path().join("game");
    let pack = tmp.path().join("pack");
    fs::create_dir_all(&game).unwrap();
    fs::create_dir_all(&pack).unwrap();
    fs::write(game.join("steam_api64.dll"), b"orig64").unwrap();
    fs::write(pack.join("steam_api64.dll"), b"creaminstaller").unwrap();
    fs::write(pack.join("smoke_api64.dll"), b"github").unwrap();

    smokeapi_install(&game, &[], 730, Some(&pack)).unwrap();
    assert_eq!(
        fs::read(game.join("steam_api64.dll")).unwrap(),
        b"creaminstaller"
    );
}

#[test]
fn smokeapi_install_reports_missing_locations_and_dlls() {
    let tmp = TempDir::new("smokeapi-errors");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let err = smokeapi_install(&game, &[1], 730, None).unwrap_err();
    assert!(err.contains("Could not find any steam_api DLL files"));

    fs::write(game.join("steam_api64.dll"), b"orig64").unwrap();
    let err = smokeapi_install(&game, &[1], 730, Some(&tmp.path().join("nopack"))).unwrap_err();
    assert!(err.contains("SmokeAPI DLL not found"));
}

#[test]
fn smokeapi_proxy_detection_and_cleanup_before_install() {
    let tmp = TempDir::new("smokeapi-proxy");
    let game = tmp.path().join("game");
    let pack = tmp.path().join("pack");
    fs::create_dir_all(game.join("sub")).unwrap();
    fs::create_dir_all(&pack).unwrap();
    let good_config = r#"{"modules": [{"path": "SmokeAPI.dll"}]}"#;
    let other_config = r#"{"modules": [{"path": "SomethingElse.dll"}]}"#;
    fs::write(game.join("koaloader_config.json"), good_config).unwrap();
    fs::write(game.join("Koaloader.config.json"), "{broken").unwrap();
    fs::write(game.join("sub").join("koaloader_config.json"), other_config).unwrap();
    fs::write(game.join("version.dll"), b"proxy").unwrap();
    fs::write(game.join("sub").join("winmm.dll"), b"proxy2").unwrap();
    fs::write(game.join("sub").join("dsound.dll"), b"proxy3").unwrap();

    let found = smokeapi_detect_proxy_mode(&game);
    let expected = vec![
        game.join("koaloader_config.json"),
        game.join("Koaloader.config.json"),
        game.join("version.dll"),
        game.join("sub").join("winmm.dll"),
        game.join("sub").join("dsound.dll"),
    ];
    assert_eq!(found, expected);

    // Install runs proxy cleanup first, which deletes orphaned configs.
    fs::write(game.join("steam_api64.dll"), b"orig64").unwrap();
    fs::write(game.join("SmokeAPI.config.json"), "stale").unwrap();
    fs::write(pack.join("smoke_api64.dll"), b"smoke64").unwrap();
    smokeapi_install(&game, &[5], 730, Some(&pack)).unwrap();
    assert_eq!(
        fs::read_to_string(game.join("SmokeAPI.config.json")).unwrap(),
        smokeapi_config_json(&[5])
    );
    assert_eq!(fs::read(game.join("version.dll")).unwrap(), b"proxy");
}
