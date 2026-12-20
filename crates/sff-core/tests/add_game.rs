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

//! End-to-end add-game pipeline tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::{FakeHttp, TempDir, zip_bytes};
use sff_core::add_game::{
    AddGameContext, AddGameError, AddGameLuaSource, AddGameOptions, add_game_with,
};
use sff_core::download_plan::DownloadPlan;

const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn seed_steam(steam: &Path, manifest: Option<(&str, &str)>) {
    fs::create_dir_all(steam.join("config")).unwrap();
    fs::create_dir_all(steam.join("steamapps")).unwrap();
    fs::write(
        steam.join("config").join("config.vdf"),
        "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"depots\"\n\t\t\t\t{\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n",
    )
    .unwrap();
    fs::write(
        steam.join("config").join("libraryfolders.vdf"),
        format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\"\n\t\t{{\n\t\t}}\n\t}}\n}}\n",
            steam.display()
        ),
    )
    .unwrap();
    if let Some((depot, gid)) = manifest {
        fs::create_dir_all(steam.join("depotcache")).unwrap();
        fs::write(
            steam
                .join("depotcache")
                .join(format!("{depot}_{gid}.manifest")),
            b"fake",
        )
        .unwrap();
    }
}

#[test]
fn add_game_installs_local_lua_keys_manifest_pin_and_acf() {
    let dir = TempDir::new("add-game-local");
    let steam = dir.path().join("steam");
    let data = dir.path().join("data");
    seed_steam(&steam, Some(("731", "555")));
    let source = dir.path().join("source.lua");
    fs::write(
        &source,
        format!("-- test lua\naddappid(730)\naddappid(731, 0, \"{KEY}\")\n"),
    )
    .unwrap();
    let http = FakeHttp::new();
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let options = AddGameOptions {
        steam_path: steam.clone(),
        app_id: Some("730".to_string()),
        data_dir: data.clone(),
        library_path: None,
        lua_source: AddGameLuaSource::Local(source),
        game_name: Some("Test Game".to_string()),
        build_id: Some("42".to_string()),
        manifest_overrides: BTreeMap::new(),
        decrypt_manifests: false,
        pin_manifests: true,
        write_acf: true,
        use_hubcap: false,
        hubcap_key: None,
        manifesthub_key: None,
        now_secs: 1_700_000_000,
    };
    let report = add_game_with(
        &options,
        &AddGameContext {
            http: &http,
            log: &log,
        },
    )
    .unwrap();

    assert_eq!(report.app_id, "730");
    assert_eq!(report.game_name, "Test Game");
    assert_eq!(report.lua_path, data.join("saved_lua").join("730.lua"));
    assert!(report.lua_installed);
    assert_eq!(
        report.manifest_ids.get("731").map(String::as_str),
        Some("555")
    );
    assert_eq!(report.manifest_paths.len(), 1);
    assert_eq!(report.pins_written, 1);
    assert_eq!(report.keys_added, 1);
    assert!(report.missing_depots.is_empty());
    let acf = report.acf_path.as_ref().unwrap();
    assert_eq!(acf, &steam.join("steamapps").join("appmanifest_730.acf"));

    let saved = fs::read_to_string(data.join("saved_lua").join("730.lua")).unwrap();
    assert!(saved.contains("setManifestid(731, \"555\")"), "{saved}");
    let installed =
        fs::read_to_string(steam.join("config").join("stplug-in").join("730.lua")).unwrap();
    assert!(
        installed.contains("setManifestid(731, \"555\")"),
        "{installed}"
    );
    let config = fs::read_to_string(steam.join("config").join("config.vdf")).unwrap();
    assert!(config.contains("731"), "{config}");
    assert!(config.contains("DecryptionKey"), "{config}");
    let acf_text = fs::read_to_string(acf).unwrap();
    assert!(acf_text.contains("\"appid\"\t\t\"730\""), "{acf_text}");
    assert!(acf_text.contains("\"name\"\t\t\"Test Game\""), "{acf_text}");
    assert!(acf_text.contains("\"buildid\"\t\t\"42\""), "{acf_text}");
    assert!(acf_text.contains("\"555\""), "{acf_text}");
    assert!(report.library_added);
    let plan_path = report.plan_path.clone().expect("download plan");
    assert_eq!(plan_path, data.join("plans").join("730.json"));
    let plan = DownloadPlan::load(&plan_path).unwrap();
    assert_eq!(plan.output_subdir.as_deref(), Some("Test Game"));
    assert_eq!(plan.depots.len(), 1);
    assert_eq!(plan.depots[0].depot_id, 731);
    assert_eq!(plan.depots[0].manifest_gid, 555);
    assert_eq!(plan.depots[0].depot_key_hex, KEY);
    assert_eq!(
        plan.depots[0].manifest_path.as_deref(),
        Some(steam.join("depotcache").join("731_555.manifest").as_path())
    );
    assert_eq!(
        http.request_count(),
        0,
        "offline local flow should not hit the network"
    );
    assert!(!logs.borrow().is_empty());
}

#[test]
fn add_game_accepts_zip_lua_and_explicit_manifest_override() {
    let dir = TempDir::new("add-game-zip");
    let steam = dir.path().join("steam");
    let data = dir.path().join("data");
    seed_steam(&steam, Some(("731", "777")));
    let zip = dir.path().join("bundle.zip");
    let lua = format!("addappid(730)\naddappid(731, 0, \"{KEY}\")\n");
    fs::write(&zip, zip_bytes(&[("730.lua", lua.as_bytes())])).unwrap();
    let http = FakeHttp::new();
    let mut overrides = BTreeMap::new();
    overrides.insert("731".to_string(), "777".to_string());
    let log = |_line: &str| {};
    let options = AddGameOptions {
        steam_path: steam.clone(),
        app_id: None,
        data_dir: data.clone(),
        library_path: None,
        lua_source: AddGameLuaSource::Local(zip),
        game_name: Some("Zip Game".to_string()),
        build_id: None,
        manifest_overrides: overrides,
        decrypt_manifests: false,
        pin_manifests: true,
        write_acf: true,
        use_hubcap: false,
        hubcap_key: None,
        manifesthub_key: None,
        now_secs: 1,
    };
    let report = add_game_with(
        &options,
        &AddGameContext {
            http: &http,
            log: &log,
        },
    )
    .unwrap();
    assert_eq!(report.app_id, "730");
    assert_eq!(
        report.manifest_ids.get("731").map(String::as_str),
        Some("777")
    );
    assert_eq!(report.pins_written, 1);
    let plan = DownloadPlan::load(&report.plan_path.clone().unwrap()).unwrap();
    assert_eq!(plan.output_subdir.as_deref(), Some("Zip Game"));
    assert_eq!(plan.depots.len(), 1);
    let saved = fs::read_to_string(data.join("saved_lua").join("730.lua")).unwrap();
    assert!(saved.contains("setManifestid(731, \"777\")"), "{saved}");
    assert_eq!(http.request_count(), 0);
}

#[test]
fn add_game_fetches_lua_from_depotbox_provider() {
    let dir = TempDir::new("add-game-provider");
    let steam = dir.path().join("steam");
    let data = dir.path().join("data");
    seed_steam(&steam, Some(("731", "888")));
    let lua = format!(
        "-- DepotBox\naddappid(730)\naddappid(731, 0, \"{KEY}\")\nsetManifestid(731, \"888\")\n"
    );
    let http = FakeHttp::new().route(
        "https://depotbox.org/api/direct-lua?appid=730",
        200,
        lua.as_bytes().to_vec(),
    );
    let log = |_line: &str| {};
    let options = AddGameOptions {
        steam_path: steam.clone(),
        app_id: Some("730".to_string()),
        data_dir: data.clone(),
        library_path: None,
        lua_source: AddGameLuaSource::Depotbox {
            key: "test-key".to_string(),
        },
        game_name: Some("Provider Game".to_string()),
        build_id: None,
        manifest_overrides: BTreeMap::new(),
        decrypt_manifests: false,
        pin_manifests: false,
        write_acf: true,
        use_hubcap: false,
        hubcap_key: None,
        manifesthub_key: None,
        now_secs: 1,
    };
    let report = add_game_with(
        &options,
        &AddGameContext {
            http: &http,
            log: &log,
        },
    )
    .unwrap();
    assert_eq!(report.app_id, "730");
    assert_eq!(
        report.manifest_ids.get("731").map(String::as_str),
        Some("888")
    );
    assert!(data.join("saved_lua").join("730.lua").exists());
    assert_eq!(http.request_count(), 1, "depotbox direct request only");
    assert!(
        steam
            .join("config")
            .join("stplug-in")
            .join("730.lua")
            .exists()
    );
}

#[test]
fn add_game_reports_missing_manifest_but_still_installs_lua_and_keys() {
    let dir = TempDir::new("add-game-missing-manifest");
    let steam = dir.path().join("steam");
    let data = dir.path().join("data");
    seed_steam(&steam, None);
    let source = dir.path().join("source.lua");
    fs::write(
        &source,
        format!("addappid(730)\naddappid(731, 0, \"{KEY}\")\n"),
    )
    .unwrap();
    let http = FakeHttp::new();
    let log = |_line: &str| {};
    let options = AddGameOptions {
        steam_path: steam.clone(),
        app_id: Some("730".to_string()),
        data_dir: data,
        library_path: None,
        lua_source: AddGameLuaSource::Local(source),
        game_name: Some("Missing Mani".to_string()),
        build_id: None,
        manifest_overrides: BTreeMap::new(),
        decrypt_manifests: false,
        pin_manifests: true,
        write_acf: true,
        use_hubcap: false,
        hubcap_key: None,
        manifesthub_key: None,
        now_secs: 1,
    };
    let report = add_game_with(
        &options,
        &AddGameContext {
            http: &http,
            log: &log,
        },
    )
    .unwrap();
    assert!(report.manifest_ids.is_empty());
    assert!(report.missing_depots.contains(&"731".to_string()));
    assert!(report.lua_installed);
    assert_eq!(report.keys_added, 1);
    assert!(report.pins_written == 0);
    assert_eq!(report.plan_path, None);
    assert_eq!(
        report.acf_path.as_deref(),
        Some(
            steam
                .join("steamapps")
                .join("appmanifest_730.acf")
                .as_path()
        )
    );
}

#[test]
fn add_game_rejects_unparseable_lua() {
    let dir = TempDir::new("add-game-invalid");
    let steam = dir.path().join("steam");
    let source = dir.path().join("broken.lua");
    fs::write(&source, "this is not a lua file\n").unwrap();
    let http = FakeHttp::new();
    let log = |_line: &str| {};
    let options = AddGameOptions {
        steam_path: steam,
        app_id: Some("730".to_string()),
        data_dir: dir.path().join("data"),
        library_path: None,
        lua_source: AddGameLuaSource::Local(source),
        game_name: Some("Bad Lua".to_string()),
        build_id: None,
        manifest_overrides: BTreeMap::new(),
        decrypt_manifests: false,
        pin_manifests: true,
        write_acf: true,
        use_hubcap: false,
        hubcap_key: None,
        manifesthub_key: None,
        now_secs: 1,
    };
    let err = add_game_with(
        &options,
        &AddGameContext {
            http: &http,
            log: &log,
        },
    )
    .unwrap_err();
    assert!(matches!(err, AddGameError::LuaParse));
}

#[test]
fn add_game_freelua_uses_local_provider_database() {
    let dir = TempDir::new("add-game-midra-db");
    let steam = dir.path().join("steam");
    let data = dir.path().join("data");
    seed_steam(&steam, Some(("731", "111")));
    fs::create_dir_all(data.join("provider_cache")).unwrap();
    fs::write(
        data.join("provider_cache").join("fallback_depotkeys.json"),
        format!(
            r#"{{"731":{{"key":"{KEY}","name":"Depot 731","kind":"depot","parent_appid":"730","parent_name":"Provider Game"}}}}"#
        ),
    )
    .unwrap();
    let appinfo = r#"{"status":"success","data":{"730":{"common":{"name":"Provider Game"},"depots":{"731":{"manifests":{"public":{"gid":"111"}}}},"extended":{"listofdlc":"400"}}}}"#;
    let http = FakeHttp::new()
        .route(
            "https://api.steamcmd.net/v1/info/730",
            200,
            appinfo.as_bytes().to_vec(),
        )
        .route(
            "https://raw.githubusercontent.com/fylsdy/ManifestHub/main/depotkeys.json",
            200,
            b"{}".to_vec(),
        );
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let options = AddGameOptions {
        steam_path: steam.clone(),
        app_id: Some("730".to_string()),
        data_dir: data.clone(),
        library_path: None,
        lua_source: AddGameLuaSource::Freelua,
        game_name: Some("Provider Game".to_string()),
        build_id: None,
        manifest_overrides: BTreeMap::new(),
        decrypt_manifests: false,
        pin_manifests: true,
        write_acf: true,
        use_hubcap: false,
        hubcap_key: None,
        manifesthub_key: None,
        now_secs: 1,
    };
    let report = add_game_with(
        &options,
        &AddGameContext {
            http: &http,
            log: &log,
        },
    )
    .unwrap();
    assert_eq!(
        report.manifest_ids.get("731").map(String::as_str),
        Some("111")
    );
    let saved = fs::read_to_string(data.join("saved_lua").join("730.lua")).unwrap();
    assert!(
        saved.contains(&format!("addappid(731,0,\"{KEY}\")")),
        "{saved}"
    );
    assert!(saved.contains("setManifestid(731,"), "{saved}");
    assert!(saved.contains("\"111\""), "{saved}");
    assert!(saved.contains("addappid(400)"), "{saved}");
    let logs_text = logs.borrow().join("\n");
    assert!(logs_text.contains("Loaded local provider key database"));
    assert!(logs_text.contains("MidraEveryDay"));
}

#[test]
fn add_game_freelua_refreshes_provider_when_keys_are_missing() {
    let dir = TempDir::new("add-game-midra-refresh");
    let steam = dir.path().join("steam");
    let data = dir.path().join("data");
    seed_steam(&steam, Some(("731", "111")));
    let appinfo = r#"{"status":"success","data":{"730":{"common":{"name":"Provider Game"},"depots":{"731":{"manifests":{"public":{"gid":"111"}}}}}}}"#;
    let provider_update = format!(
        r#"{{"731":{{"key":"{KEY}","name":"Depot 731","kind":"depot","parent_appid":"730","parent_name":"Provider Game"}}}}"#
    );
    let http = FakeHttp::new()
        .route(
            "https://api.steamcmd.net/v1/info/730",
            200,
            appinfo.as_bytes().to_vec(),
        )
        .route(
            "https://raw.githubusercontent.com/fylsdy/ManifestHub/main/depotkeys.json",
            200,
            b"{}".to_vec(),
        )
        .route(
            "https://raw.githubusercontent.com/KoriaPolis/Steam-Depot/main/fallback_depotkeys.json",
            200,
            provider_update.into_bytes(),
        );
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let options = AddGameOptions {
        steam_path: steam.clone(),
        app_id: Some("730".to_string()),
        data_dir: data.clone(),
        library_path: None,
        lua_source: AddGameLuaSource::Freelua,
        game_name: Some("Provider Game".to_string()),
        build_id: None,
        manifest_overrides: BTreeMap::new(),
        decrypt_manifests: false,
        pin_manifests: true,
        write_acf: true,
        use_hubcap: false,
        hubcap_key: None,
        manifesthub_key: None,
        now_secs: 1,
    };
    let report = add_game_with(
        &options,
        &AddGameContext {
            http: &http,
            log: &log,
        },
    )
    .unwrap();
    assert_eq!(
        report.manifest_ids.get("731").map(String::as_str),
        Some("111")
    );
    let saved = fs::read_to_string(data.join("saved_lua").join("730.lua")).unwrap();
    assert!(
        saved.contains(&format!("addappid(731,0,\"{KEY}\")")),
        "{saved}"
    );
    assert!(
        data.join("provider_cache")
            .join("fallback_depotkeys.json")
            .exists()
    );
    let logs_text = logs.borrow().join("\n");
    assert!(logs_text.contains("Provider refreshed"), "{logs_text}");
}
