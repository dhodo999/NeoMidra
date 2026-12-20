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

//! Tests for the Linux download helper flows
//! (`sff/linux/linux_download.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;

use common::TempDir;
use serde_json::json;
use sff_core::linux_download::{
    GameData, add_selected_depots_to_config, build_game_data, format_depot_choices,
    manifests_from_staging, move_manifests_to_depotcache, parse_manifest_ids,
};
use sff_core::lua_manager::LuaDepotPair;
use sff_core::yaml_config::{get_app_tokens, get_manifest_ids};

fn depots() -> Vec<LuaDepotPair> {
    vec![
        LuaDepotPair {
            depot_id: "730".to_string(),
            key: "aaaa1111bbbb2222".to_string(),
        },
        LuaDepotPair {
            depot_id: "731".to_string(),
            key: "cccc3333dddd4444".to_string(),
        },
        LuaDepotPair {
            depot_id: "732".to_string(),
            key: String::new(),
        },
    ]
}

#[test]
fn parse_manifest_ids_extracts_hex_gids() {
    let text = "-- comment\nsetManifestid(100, \"500\")\nsetManifestid(200, 'abcdefABCDEF')\nsetManifestid( 300 , \"007\" )\nsetManifestid(400, \"nothex\")\nsetManifestid(100, \"600\")\n";
    let map = parse_manifest_ids(text);
    assert_eq!(map.len(), 3);
    assert_eq!(map.get("100").map(String::as_str), Some("600"));
    assert_eq!(map.get("200").map(String::as_str), Some("abcdefABCDEF"));
    assert_eq!(map.get("300").map(String::as_str), Some("007"));
    assert!(parse_manifest_ids("").is_empty());
}

#[test]
fn staging_manifests_are_indexed_by_depot() {
    let tmp = TempDir::new("ld-stage");
    let staging = tmp.path().join("staging");
    assert!(manifests_from_staging(&staging).is_empty());
    fs::create_dir_all(staging.join("nested")).unwrap();
    fs::write(staging.join("730_100.manifest"), b"a").unwrap();
    fs::write(staging.join("730_200.manifest"), b"b").unwrap();
    fs::write(staging.join("740_abc.manifest"), b"c").unwrap();
    fs::write(staging.join("bad.manifest"), b"d").unwrap();
    fs::write(staging.join("100_200_300.manifest"), b"e").unwrap();
    fs::write(staging.join("nested").join("750_1.manifest"), b"f").unwrap();
    let map = manifests_from_staging(&staging);
    assert_eq!(map.len(), 1);
    assert_eq!(map.get("730").map(String::as_str), Some("200"));
}

#[test]
fn build_game_data_uses_staging_then_overrides_and_pics_buildid() {
    let tmp = TempDir::new("ld-build");
    let staging = tmp.path().join("staging");
    fs::create_dir_all(&staging).unwrap();
    let overrides = BTreeMap::from([("100".to_string(), "500".to_string())]);
    // Staging empty -> lua manifest overrides are used.
    let lookup = |appid: u64| {
        if appid == 730 {
            Some("Counter-Strike: 2".to_string())
        } else {
            None
        }
    };
    let info = json!({
        "depots": {
            "branches": {
                "public": {"buildid": 12345}
            }
        }
    });
    let data = build_game_data("730", &depots(), &overrides, &staging, &lookup, Some(&info));
    assert_eq!(
        data,
        GameData {
            appid: "730".to_string(),
            game_name: "Counter-Strike: 2".to_string(),
            installdir: "Counter-Strike_ 2".to_string(),
            buildid: "12345".to_string(),
            depots: BTreeMap::from([
                (
                    "730".to_string(),
                    BTreeMap::from([("key".to_string(), "aaaa1111bbbb2222".to_string())])
                ),
                (
                    "731".to_string(),
                    BTreeMap::from([("key".to_string(), "cccc3333dddd4444".to_string())])
                ),
                (
                    "732".to_string(),
                    BTreeMap::from([("key".to_string(), String::new())])
                ),
            ]),
            manifests: overrides.clone(),
        }
    );

    // Staging manifests take precedence over lua overrides.
    fs::write(staging.join("730_999.manifest"), b"m").unwrap();
    let no_lookup = |_: u64| None;
    let fallback = build_game_data("999", &depots(), &overrides, &staging, &no_lookup, None);
    assert_eq!(fallback.game_name, "App 999");
    assert_eq!(fallback.installdir, "App 999");
    assert_eq!(fallback.buildid, "0");
    assert_eq!(
        fallback.manifests.get("730").map(String::as_str),
        Some("999")
    );
    assert!(!fallback.manifests.contains_key("100"));

    // Invalid/blank names fall back to App_<appid>.
    let blank = |_: u64| Some("   ".to_string());
    let blank_data = build_game_data("10", &[], &BTreeMap::new(), &staging, &blank, None);
    assert_eq!(blank_data.installdir, "App_10");
    let info_zero = json!({"depots": {"branches": {"public": {"buildid": 0}}}});
    let info_str = json!({"depots": {"branches": {"public": {"buildid": "0"}}}});
    let zero = build_game_data(
        "10",
        &[],
        &BTreeMap::new(),
        &staging,
        &no_lookup,
        Some(&info_zero),
    );
    let str_zero = build_game_data(
        "10",
        &[],
        &BTreeMap::new(),
        &staging,
        &no_lookup,
        Some(&info_str),
    );
    assert_eq!(zero.buildid, "0");
    assert_eq!(str_zero.buildid, "0");
    let invalid_info = json!({"depots": {}});
    let invalid = build_game_data(
        "10",
        &[],
        &BTreeMap::new(),
        &staging,
        &no_lookup,
        Some(&invalid_info),
    );
    assert_eq!(invalid.buildid, "0");
}

#[test]
fn move_manifests_to_depotcache_copies_and_cleans_tmp() {
    let tmp = TempDir::new("ld-move");
    let dest = tmp.path().join("lib");
    let tmp_manifests = tmp.path().join("staging_tmp");
    let staging = tmp.path().join("manifests");
    fs::create_dir_all(tmp_manifests.join("nested")).unwrap();
    fs::create_dir_all(&staging).unwrap();
    fs::write(tmp_manifests.join("730_100.manifest"), b"tmp-a").unwrap();
    fs::write(tmp_manifests.join("730_101.manifest"), b"tmp-b").unwrap();
    fs::write(tmp_manifests.join("ignore.txt"), b"skip").unwrap();
    fs::write(
        tmp_manifests.join("nested").join("730_999.manifest"),
        b"nested",
    )
    .unwrap();
    fs::write(staging.join("730_100.manifest"), b"stage-a").unwrap();
    fs::write(staging.join("730_102.manifest"), b"stage-c").unwrap();
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    move_manifests_to_depotcache(&dest, &tmp_manifests, &staging, &print_fn);
    let depotcache = dest.join("steamapps").join("depotcache");
    assert!(!tmp_manifests.exists());
    assert_eq!(
        fs::read(depotcache.join("730_100.manifest")).unwrap(),
        b"tmp-a"
    );
    assert_eq!(
        fs::read(depotcache.join("730_101.manifest")).unwrap(),
        b"tmp-b"
    );
    assert_eq!(
        fs::read(depotcache.join("730_102.manifest")).unwrap(),
        b"stage-c"
    );
    assert!(!depotcache.join("ignore.txt").exists());
    assert!(!depotcache.join("730_999.manifest").exists());
    // Staging files are left in place.
    assert!(staging.join("730_102.manifest").exists());
    assert_eq!(
        prints.borrow().as_slice(),
        [format!(
            "Manifests placed in depotcache: {}",
            depotcache.display()
        )]
    );
    // Missing tmp/staging dirs still produce the destination folder.
    let dest2 = tmp.path().join("lib2");
    move_manifests_to_depotcache(
        &dest2,
        &tmp.path().join("missing_tmp"),
        &tmp.path().join("missing_staging"),
        &print_fn,
    );
    assert!(dest2.join("steamapps").join("depotcache").is_dir());
}

#[test]
fn depot_choices_and_slssteam_config_additions() {
    let choices = format_depot_choices(&depots());
    assert_eq!(
        choices,
        vec![
            ("730 — aaaa1111bbbb...".to_string(), "730".to_string()),
            ("731 — cccc3333dddd...".to_string(), "731".to_string()),
        ]
    );

    let tmp = TempDir::new("ld-sls");
    let config = tmp.path().join("config.yaml");
    let selected: Vec<String> = (1..=65).map(|i| (730 + i).to_string()).collect();
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    add_selected_depots_to_config(&config, "730", &selected, Some("TOKEN123"), &print_fn);
    assert_eq!(
        get_app_tokens(&config).get("730").map(String::as_str),
        Some("TOKEN123")
    );
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Added 65 DLCs to SLSsteam DlcData.")
    );
    // Additional app entry exists.
    let text = fs::read_to_string(&config).unwrap();
    assert!(text.contains("AdditionalApps:\n  - 730"));
    assert!(text.contains("  731: \"\""));
    assert_eq!(get_manifest_ids(&config).len(), 0);

    // 64 or fewer dlcs does not touch DlcData.
    let config2 = tmp.path().join("config2.yaml");
    let prints2: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print2 = |line: &str| prints2.borrow_mut().push(line.to_string());
    add_selected_depots_to_config(&config2, "10", &vec!["11".to_string(); 64], None, &print2);
    assert!(!prints2.borrow().iter().any(|line| line.contains("DlcData")));
    let text2 = fs::read_to_string(&config2).unwrap();
    assert!(!text2.contains("DlcData:\n  10:\n"));
}
