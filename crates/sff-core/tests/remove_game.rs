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

//! Tests for the remove-game metadata cleanup pipeline.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;

use common::TempDir;
use sff_core::remove_game::{
    RemoveGameError, RemoveGameExtras, RemoveGameScope, remove_game, remove_game_with_extras,
};

fn config_vdf() -> &'static str {
    "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"depots\"\n\t\t\t\t{\n\t\t\t\t\t\"731\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"DecryptionKey\"\t\t\"key731\"\n\t\t\t\t\t}\n\t\t\t\t\t\"732\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"DecryptionKey\"\t\t\"key732\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n"
}

fn acf_text(mounted: bool) -> String {
    if mounted {
        "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"name\"\t\t\"Test Game\"\n\t\"MountedDepots\"\n\t{\n\t\t\"731\"\t\t\"555\"\n\t}\n}\n".to_string()
    } else {
        "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"name\"\t\t\"Test Game\"\n\t\"InstalledDepots\"\n\t{\n\t\t\"732\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"666\"\n\t\t\t\"size\"\t\t\"0\"\n\t\t}\n\t}\n}\n".to_string()
    }
}

fn seed_steam(steam: &Path, acf: Option<bool>) {
    fs::create_dir_all(steam.join("config").join("stplug-in")).unwrap();
    fs::create_dir_all(steam.join("config").join("depotcache")).unwrap();
    fs::create_dir_all(steam.join("depotcache")).unwrap();
    fs::create_dir_all(steam.join("steamapps")).unwrap();
    fs::write(steam.join("config").join("config.vdf"), config_vdf()).unwrap();
    fs::write(
        steam.join("config").join("stplug-in").join("730.lua"),
        "-- lua",
    )
    .unwrap();
    fs::write(steam.join("depotcache").join("731_555.manifest"), b"m1").unwrap();
    fs::write(
        steam
            .join("config")
            .join("depotcache")
            .join("731_555.manifest"),
        b"m1",
    )
    .unwrap();
    fs::write(steam.join("depotcache").join("732_666.manifest"), b"m2").unwrap();
    fs::write(
        steam
            .join("config")
            .join("depotcache")
            .join("732_666.manifest"),
        b"m2",
    )
    .unwrap();
    if let Some(mounted) = acf {
        fs::write(
            steam.join("steamapps").join("appmanifest_730.acf"),
            acf_text(mounted),
        )
        .unwrap();
    }
}

#[test]
fn remove_game_lua_only_keeps_acf_manifests_and_keys() {
    let dir = TempDir::new("remove-lua-only");
    let steam = dir.path().join("steam");
    seed_steam(&steam, Some(true));
    let report = remove_game(&steam, "730", RemoveGameScope::LuaOnly).unwrap();
    assert!(report.lua_removed);
    assert_eq!(report.acf_path, None);
    assert_eq!(report.manifests_deleted, 0);
    assert_eq!(report.keys_removed, 0);
    assert!(
        !steam
            .join("config")
            .join("stplug-in")
            .join("730.lua")
            .exists()
    );
    assert!(steam.join("steamapps").join("appmanifest_730.acf").exists());
    assert!(steam.join("depotcache").join("731_555.manifest").exists());
    let config = fs::read_to_string(steam.join("config").join("config.vdf")).unwrap();
    assert!(config.contains("key731"), "{config}");
}

#[test]
fn remove_game_full_deletes_lua_acf_and_mounted_manifests_but_keeps_keys() {
    let dir = TempDir::new("remove-full");
    let steam = dir.path().join("steam");
    seed_steam(&steam, Some(true));
    let report = remove_game(&steam, "730", RemoveGameScope::Full).unwrap();
    assert!(report.lua_removed);
    assert_eq!(
        report.acf_path,
        Some(steam.join("steamapps").join("appmanifest_730.acf"))
    );
    assert_eq!(report.manifests_deleted, 2);
    assert_eq!(report.keys_removed, 0);
    assert!(!steam.join("steamapps").join("appmanifest_730.acf").exists());
    assert!(!steam.join("depotcache").join("731_555.manifest").exists());
    assert!(
        !steam
            .join("config")
            .join("depotcache")
            .join("731_555.manifest")
            .exists()
    );
    assert!(steam.join("depotcache").join("732_666.manifest").exists());
    let config = fs::read_to_string(steam.join("config").join("config.vdf")).unwrap();
    assert!(config.contains("key731"), "{config}");
}

#[test]
fn remove_game_full_with_keys_removes_mounted_and_installed_depots_and_stray_lua() {
    let dir = TempDir::new("remove-keys");
    let steam = dir.path().join("steam");
    seed_steam(&steam, Some(false));
    fs::write(steam.join("config").join("730.lua"), "-- stray").unwrap();
    let report = remove_game(&steam, "730", RemoveGameScope::FullWithKeys).unwrap();
    assert!(report.lua_removed);
    assert!(report.acf_path.is_some());
    assert_eq!(report.manifests_deleted, 2, "installed depots are included");
    assert_eq!(report.keys_removed, 1);
    assert!(!steam.join("config").join("730.lua").exists());
    assert!(!steam.join("depotcache").join("732_666.manifest").exists());
    let config = fs::read_to_string(steam.join("config").join("config.vdf")).unwrap();
    assert!(!config.contains("\"732\""), "{config}");
    assert!(config.contains("\"731\""), "{config}");
}

#[test]
fn remove_game_handles_missing_files_gracefully() {
    let dir = TempDir::new("remove-missing");
    let steam = dir.path().join("steam");
    fs::create_dir_all(&steam).unwrap();
    let report = remove_game(&steam, "999", RemoveGameScope::FullWithKeys).unwrap();
    assert!(!report.lua_removed);
    assert_eq!(report.acf_path, None);
    assert_eq!(report.manifests_deleted, 0);
    assert_eq!(report.keys_removed, 0);
}

#[test]
fn remove_game_rejects_invalid_app_id() {
    let dir = TempDir::new("remove-invalid");
    let err = remove_game(dir.path(), "abc", RemoveGameScope::Full).unwrap_err();
    assert!(matches!(err, RemoveGameError::InvalidAppId(_)));
}

#[test]
fn remove_game_full_with_extras_cleans_saved_lua_depots_config_and_staging() {
    let dir = TempDir::new("remove-extras");
    let steam = dir.path().join("steam");
    seed_steam(&steam, Some(true));
    let data = dir.path().join("data");
    let saved = data.join("saved_lua");
    fs::create_dir_all(&saved).unwrap();
    fs::write(
        saved.join("730.lua"),
        "addappid(730)\naddappid(731, 1, \"KEY\")\naddappid(733, 1, \"KEY\")\nsetManifestid(733, \"888\")\n",
    )
    .unwrap();
    let staging = data.join("manifests");
    fs::create_dir_all(&staging).unwrap();
    for name in ["730_1.manifest", "731_777.manifest", "733_888.manifest"] {
        fs::write(staging.join(name), b"staged").unwrap();
    }
    fs::write(staging.join("999_1.manifest"), b"keep").unwrap();
    fs::write(steam.join("depotcache").join("730_1.manifest"), b"old").unwrap();
    fs::write(steam.join("depotcache").join("733_888.manifest"), b"old").unwrap();
    fs::write(steam.join("depotcache").join("42_1.manifest"), b"keep").unwrap();
    fs::write(
        steam
            .join("config")
            .join("depotcache")
            .join("733_888.manifest"),
        b"old",
    )
    .unwrap();
    let sls_config = dir.path().join("SLSsteam").join("config.yaml");
    fs::create_dir_all(sls_config.parent().unwrap()).unwrap();
    fs::write(
        &sls_config,
        "AdditionalApps:\n  - 730   # Game\n  - 42\nFakeOffline:\nManifestIds:\n  730: 1\n  731: 777\n  733: 888\n  42: 5\nTail:\n",
    )
    .unwrap();
    let extras = RemoveGameExtras {
        saved_lua_dir: Some(&saved),
        staging_dir: Some(&staging),
        slssteam_config: Some(&sls_config),
    };
    let report = remove_game_with_extras(&steam, "730", RemoveGameScope::Full, extras).unwrap();
    assert!(report.lua_removed);
    assert!(report.acf_path.is_some());
    assert_eq!(report.manifests_deleted, 8);
    assert_eq!(report.keys_removed, 0);
    assert!(
        saved.join("730.lua").exists(),
        "full removal keeps saved Lua"
    );
    for path in [
        staging.join("730_1.manifest"),
        staging.join("731_777.manifest"),
        staging.join("733_888.manifest"),
        steam.join("depotcache").join("730_1.manifest"),
        steam.join("depotcache").join("733_888.manifest"),
        steam
            .join("config")
            .join("depotcache")
            .join("733_888.manifest"),
    ] {
        assert!(!path.exists(), "expected purge: {}", path.display());
    }
    assert!(staging.join("999_1.manifest").exists());
    assert!(steam.join("depotcache").join("42_1.manifest").exists());
    assert!(steam.join("depotcache").join("732_666.manifest").exists());
    let config_text = fs::read_to_string(&sls_config).unwrap();
    assert!(!config_text.contains("- 730\n"), "{config_text}");
    assert!(config_text.contains("- 42\n"), "{config_text}");
    assert!(!config_text.contains("730: 1"), "{config_text}");
    assert!(!config_text.contains("731: 777"), "{config_text}");
    assert!(!config_text.contains("733: 888"), "{config_text}");
    assert!(config_text.contains("42: 5"), "{config_text}");
}

#[test]
fn remove_game_lua_only_with_extras_leaves_config_staging_and_saved_lua() {
    let dir = TempDir::new("remove-lua-extras");
    let steam = dir.path().join("steam");
    seed_steam(&steam, Some(true));
    let data = dir.path().join("data");
    let saved = data.join("saved_lua");
    fs::create_dir_all(&saved).unwrap();
    let saved_lua = saved.join("730.lua");
    fs::write(&saved_lua, "addappid(730)\naddappid(733, 1, \"KEY\")\n").unwrap();
    let staging = data.join("manifests");
    fs::create_dir_all(&staging).unwrap();
    fs::write(staging.join("733_888.manifest"), b"staged").unwrap();
    let sls_config = dir.path().join("config.yaml");
    let original = "AdditionalApps:\n  - 730   # Game\nManifestIds:\n  733: 888\n";
    fs::write(&sls_config, original).unwrap();
    let extras = RemoveGameExtras {
        saved_lua_dir: Some(&saved),
        staging_dir: Some(&staging),
        slssteam_config: Some(&sls_config),
    };
    let report = remove_game_with_extras(&steam, "730", RemoveGameScope::LuaOnly, extras).unwrap();
    assert!(report.lua_removed);
    assert_eq!(report.manifests_deleted, 0);
    assert!(saved_lua.exists());
    assert!(staging.join("733_888.manifest").exists());
    assert_eq!(fs::read_to_string(&sls_config).unwrap(), original);
    assert!(steam.join("depotcache").join("731_555.manifest").exists());
    assert!(steam.join("steamapps").join("appmanifest_730.acf").exists());
}
