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

//! Tests for the Fix Game cache (port of `sff/game/fix_game/cache.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;

use common::TempDir;
use serde_json::json;
use sff_core::fix_game_cache::{CachedAppInfo, FixGameCache, parse_lua_for_cache};

#[test]
fn new_creates_cache_subdirectories() {
    let tmp = TempDir::new("fg-cache");
    let cache = FixGameCache::new(&tmp.path().join("fix_game_cache"));
    assert!(cache.goldberg_dir().is_dir());
    assert!(cache.apps_dir().is_dir());
    assert!(cache.pics_dir().is_dir());
}

#[test]
fn save_and_load_app_info_roundtrip() {
    let tmp = TempDir::new("fg-appinfo");
    let cache = FixGameCache::new(tmp.path());
    let info = CachedAppInfo {
        app_id: 730,
        name: "Hades".to_string(),
        dlc_list: BTreeMap::from([
            ("100".to_string(), "DLC One".to_string()),
            ("200".to_string(), "DLC Two".to_string()),
        ]),
        cloud_save_paths: BTreeMap::from([("steam".to_string(), vec!["C:/Saves".to_string()])]),
        launch_configs: vec![json!({"exe": "game.exe", "oslist": ["windows"]})],
        build_id: 42,
        depots: vec![json!(730)],
    };
    cache.save_app_info(&info);
    let raw = fs::read_to_string(cache.apps_dir().join("730.json")).unwrap();
    assert!(raw.starts_with("{\n  \"app_id\": 730,"));
    assert!(raw.contains("\n  \"name\": \"Hades\","));
    assert!(raw.contains("    \"100\": \"DLC One\","));
    assert_eq!(cache.load_app_info(730), Some(info));
}

#[test]
fn load_app_info_tolerates_unknown_fields_and_bad_files() {
    let tmp = TempDir::new("fg-appinfo-bad");
    let cache = FixGameCache::new(tmp.path());
    assert!(cache.load_app_info(1).is_none());

    fs::write(
        cache.apps_dir().join("2.json"),
        r#"{"app_id": 2, "name": "Old", "future_field": true}"#,
    )
    .unwrap();
    let loaded = cache.load_app_info(2).unwrap();
    assert_eq!(loaded.name, "Old");
    assert!(loaded.dlc_list.is_empty());
    assert_eq!(loaded.build_id, 0);

    fs::write(cache.apps_dir().join("3.json"), "{broken").unwrap();
    assert!(cache.load_app_info(3).is_none());
    fs::write(cache.apps_dir().join("4.json"), r#"{"name": "No Id"}"#).unwrap();
    assert!(cache.load_app_info(4).is_none());
}

#[test]
fn parse_lua_for_cache_extracts_dlc_pairs() {
    let lua = r#"addappid(730)
addappid(1000,0,"abc")
"1000" = "DLC One"
2000: 'DLC Two'
999 = "Too short"
"1000" = "Override"
3000 = "No Quotes Wrong"
"4000" = 'DLC Four'
"#;
    let info = parse_lua_for_cache(lua, 730);
    assert_eq!(info.app_id, 730);
    assert_eq!(
        info.dlc_list,
        BTreeMap::from([
            ("1000".to_string(), "Override".to_string()),
            ("2000".to_string(), "DLC Two".to_string()),
            ("3000".to_string(), "No Quotes Wrong".to_string()),
            ("4000".to_string(), "DLC Four".to_string()),
        ])
    );
    assert!(parse_lua_for_cache("", 1).dlc_list.is_empty());
}

#[test]
fn goldberg_version_and_dll_checks() {
    let tmp = TempDir::new("fg-goldberg");
    let cache = FixGameCache::new(tmp.path());
    let goldberg = cache.goldberg_dir().to_path_buf();
    assert_eq!(cache.get_goldberg_version(), None);
    cache.set_goldberg_version("  v1.2.3  ");
    assert_eq!(
        fs::read_to_string(goldberg.join("version.txt")).unwrap(),
        "v1.2.3"
    );
    assert_eq!(cache.get_goldberg_version(), Some("v1.2.3".to_string()));

    assert!(!cache.has_goldberg_dlls(false));
    assert!(!cache.has_goldberg_dlls(true));
    fs::write(goldberg.join("steam_api.dll"), b"x").unwrap();
    assert!(!cache.has_goldberg_dlls(false));
    assert_eq!(
        cache.get_goldberg_dll_path("steam_api.dll"),
        Some(goldberg.join("steam_api.dll"))
    );
    assert_eq!(cache.get_goldberg_dll_path("steam_api64.dll"), None);
    fs::write(goldberg.join("steam_api64.dll"), b"x").unwrap();
    assert!(cache.has_goldberg_dlls(false));
    assert!(!cache.has_goldberg_dlls(true));
    fs::write(goldberg.join("libsteam_api.so"), b"x").unwrap();
    assert!(cache.has_goldberg_dlls(true));
}

#[test]
fn pics_data_roundtrip_and_error_handling() {
    let tmp = TempDir::new("fg-pics");
    let cache = FixGameCache::new(tmp.path());
    assert_eq!(cache.load_pics_data(730), None);
    let data = json!({"common": {"name": "Hades"}, "depots": {"100": {}}});
    cache.save_pics_data(730, &data);
    assert_eq!(cache.load_pics_data(730), Some(data));
    fs::write(cache.pics_dir().join("731.json"), "broken").unwrap();
    assert_eq!(cache.load_pics_data(731), None);
}

#[test]
fn clear_removes_json_files_but_keeps_goldberg() {
    let tmp = TempDir::new("fg-clear");
    let cache = FixGameCache::new(tmp.path());
    cache.save_app_info(&CachedAppInfo {
        app_id: 730,
        ..CachedAppInfo::default()
    });
    cache.save_pics_data(730, &json!({}));
    cache.set_goldberg_version("v1");
    fs::write(cache.goldberg_dir().join("steam_api.dll"), b"x").unwrap();

    cache.clear();
    assert!(cache.load_app_info(730).is_none());
    assert_eq!(cache.load_pics_data(730), None);
    assert_eq!(cache.get_goldberg_version(), Some("v1".to_string()));
    assert!(cache.goldberg_dir().join("steam_api.dll").exists());
}
