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

//! Tests for the Goldberg config generator (port of
//! `sff/game/fix_game/config_generator.py`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::{FakeHttp, TempDir};
use serde_json::{Value, json};
use sff_core::config_generator::{
    ConfigGenerator, DEFAULT_CONTROLLER_MAPPINGS, DEFAULT_LANGUAGES, GenerateOptions,
    STEAM_WEB_API_URL, STEAMCMD_API_URL, fetch_achievements, fetch_depots, fetch_dlcs,
    fetch_languages, gbe_saves_root_with, parse_baselanguages, parse_depots,
    parse_steamcmd_dlc_ids, render_app_config, render_global_main_config,
    render_global_user_config, render_main_config, render_overlay_config, render_user_config,
    transform_achievements, transform_stats,
};

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn render_main_overlay_and_global_templates() {
    let main = render_main_config();
    assert!(main.starts_with("# ##############################################################################\n\n[main::general]"));
    assert!(main.contains("allow_unknown_stats=1\n"));
    assert!(main.contains("listen_port=47584\n"));
    assert!(main.contains("force_steamhttp_success=0\n"));

    let overlay_off = render_overlay_config(false);
    assert!(overlay_off.contains("enable_experimental_overlay=0\n"));
    assert!(overlay_off.contains("Achievement_Unlock_Datetime_Format=%Y/%m/%d - %H:%M:%S\n"));
    assert!(overlay_off.ends_with("# ############################# #\n"));
    assert!(render_overlay_config(true).contains("enable_experimental_overlay=1\n"));

    assert_eq!(
        render_global_main_config(true),
        "[main::general]\nenable_account_avatar=1\n\n[main::connectivity]\nlisten_port=47584\n"
    );
    assert!(render_global_main_config(false).contains("enable_account_avatar=0\n"));

    let user = render_global_user_config("Bob", "76561198001737783", "french");
    assert!(user.starts_with("[user::general]\n\n# user account name\naccount_name=Bob\n"));
    assert!(user.contains("account_steamid=76561198001737783\n"));
    assert!(user.contains("language=french\n"));
    assert!(user.contains("ip_country=US\n"));
}

#[test]
fn render_app_config_with_dlcs_and_cloud_saves() {
    let dlcs = BTreeMap::from([("100".to_string(), "DLC One".to_string())]);
    let cloud = BTreeMap::from([
        (
            "win".to_string(),
            vec!["{::WinAppDataRoaming::}/Game".to_string()],
        ),
        (
            "linux".to_string(),
            vec!["{::LinuxXdgDataHome::}/Game".to_string()],
        ),
    ]);
    let content = render_app_config(&dlcs, Some(&cloud));
    assert!(content.contains("[app::dlcs]\n100=DLC One\n\n# 1=report all DLCs as unlocked"));
    assert!(content.contains(
        "[app::cloud_save::linux]\ndir1={::LinuxXdgDataHome::}/Game\n\n[app::cloud_save::win]\ndir1={::WinAppDataRoaming::}/Game"
    ));
    assert!(content.contains("unlock_all=1\n"));
    assert!(content.contains("type=XBOX360\n"));

    let empty = render_app_config(&BTreeMap::new(), None);
    assert!(empty.contains("[app::dlcs]\n\n# 1=report all DLCs as unlocked"));
    assert!(empty.contains("# Example cloud save paths (edit as needed):"));
    assert!(!empty.contains("[app::cloud_save::win]\ndir1="));
}

#[test]
fn user_config_and_controller_constants() {
    let user = render_user_config("76561198001737783", "Bob", "french");
    assert!(user.contains("account_name=Bob\n"));
    assert!(user.contains("account_steamid=76561198001737783\n"));
    assert!(user.contains("language=french\n"));
    assert!(user.contains("saves_folder_name=GSE Saves\n"));
    assert!(DEFAULT_CONTROLLER_MAPPINGS.starts_with("AxisL=LJOY=joystick_move\n"));
    assert!(DEFAULT_CONTROLLER_MAPPINGS.ends_with("RTrigTop=RBUMPER"));
    assert_eq!(DEFAULT_LANGUAGES.len(), 14);
    assert_eq!(DEFAULT_LANGUAGES[0], "english");
    assert_eq!(DEFAULT_LANGUAGES[13], "tchinese");
}

#[test]
fn steamcmd_parsing_helpers() {
    let data = json!({
        "data": {
            "730": {
                "extended": {"listofdlc": "100, 200,bad"},
                "depots": {
                    "731": {"dlcappid": "300"},
                    "732": {"dlcappid": 400},
                    "733": {"dlcappid": "x"},
                    "734": {},
                    "baselanguages": "english, french ,, german"
                }
            }
        }
    });
    assert_eq!(
        parse_steamcmd_dlc_ids(&data, 730),
        [100, 200, 300, 400].into_iter().collect()
    );
    assert_eq!(
        parse_baselanguages(&data, 730),
        Some(vec![
            "english".to_string(),
            "french".to_string(),
            "german".to_string()
        ])
    );
    assert_eq!(
        parse_depots(&data, 730),
        vec![
            "731".to_string(),
            "732".to_string(),
            "733".to_string(),
            "734".to_string()
        ]
    );
    let empty = json!({});
    assert!(parse_steamcmd_dlc_ids(&empty, 1).is_empty());
    assert_eq!(parse_baselanguages(&empty, 1), None);
    assert!(parse_depots(&empty, 1).is_empty());
}

#[test]
fn transform_achievements_and_stats() {
    let achievements = vec![
        json!({"name": "A", "hidden": 1}),
        json!({"name": "B", "hidden": "1"}),
        json!({"name": "C", "hidden": false}),
        json!({"name": "D"}),
    ];
    let transformed = transform_achievements(&achievements);
    assert_eq!(transformed[0]["hidden"], json!("1"));
    assert_eq!(transformed[1]["hidden"], json!("1"));
    assert_eq!(transformed[2]["hidden"], json!("0"));
    assert!(transformed[3].get("hidden").is_none());

    let stats = transform_stats(&[
        json!({"name": "s1", "type": 1, "defaultvalue": 0}),
        json!({"name": "s2", "type": 2, "defaultvalue": 1.5}),
        json!({"name": "s3", "type": 3}),
        json!({"name": "s4", "type": "float", "defaultvalue": "5"}),
        json!({"name": "s5", "type": 9}),
    ]);
    assert_eq!(
        stats,
        vec![
            json!({"name": "s1", "type": "int", "default": "0", "global": "0"}),
            json!({"name": "s2", "type": "float", "default": "1.5", "global": "0"}),
            json!({"name": "s3", "type": "avgrate", "default": "0", "global": "0"}),
            json!({"name": "s4", "type": "float", "default": "5", "global": "0"}),
            json!({"name": "s5", "type": "int", "default": "0", "global": "0"}),
        ]
    );
}

#[test]
fn fetch_achievements_languages_and_depots() {
    let tmp = TempDir::new("cfg-fetch");
    let settings = tmp.path().join("steam_settings");
    fs::create_dir_all(&settings).unwrap();
    let generator = ConfigGenerator::new(Some("KEY".to_string()));
    let http = FakeHttp::new()
        .route(
            &format!("{STEAM_WEB_API_URL}/ISteamUserStats/GetSchemaForGame/v2/?key=KEY&appid=730&l=english"),
            200,
            json!({"game":{"availableGameStats":{
                "achievements":[{"name":"A","hidden":1}],
                "stats":[{"name":"s1","type":1,"defaultvalue":0}]
            }}})
            .to_string(),
        )
        .route(
            &format!("{STEAMCMD_API_URL}/730"),
            200,
            json!({"data":{"730":{
                "extended":{"listofdlc":"100"},
                "depots":{"731":{},"baselanguages":"english, german"}
            }}})
            .to_string(),
        );
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    fetch_achievements(&generator, &http, 730, &settings, &log);
    fetch_languages(&http, 730, &settings, &log);
    fetch_depots(&http, 730, &settings, &log);
    let achievements: Value =
        serde_json::from_str(&fs::read_to_string(settings.join("achievements.json")).unwrap())
            .unwrap();
    assert_eq!(achievements[0]["hidden"], json!("1"));
    let stats: Value =
        serde_json::from_str(&fs::read_to_string(settings.join("stats.json")).unwrap()).unwrap();
    assert_eq!(stats[0]["default"], json!("0"));
    assert_eq!(
        fs::read_to_string(settings.join("supported_languages.txt")).unwrap(),
        "english\ngerman"
    );
    assert_eq!(
        fs::read_to_string(settings.join("depots.txt")).unwrap(),
        "731"
    );
    let logged = logs.borrow().clone();
    assert!(logged.iter().any(|line| line == "✓ Saved 1 achievements"));
    assert!(logged.iter().any(|line| line == "✓ Saved 1 stats"));
    assert!(logged.iter().any(|line| line == "✓ Fetched 2 languages"));
    assert!(logged.iter().any(|line| line == "✓ Fetched 1 depots"));

    // Failures fall back to defaults / log errors.
    let failing = FakeHttp::new()
        .route(
            &format!("{STEAM_WEB_API_URL}/ISteamUserStats/GetSchemaForGame/v2/?key=KEY&appid=731&l=english"),
            500,
            "boom",
        )
        .route(&format!("{STEAMCMD_API_URL}/731"), 500, "boom");
    logs.borrow_mut().clear();
    fetch_achievements(&generator, &failing, 731, &settings, &log);
    fetch_languages(&failing, 731, &settings, &log);
    fetch_depots(&failing, 731, &settings, &log);
    assert_eq!(
        fs::read_to_string(settings.join("supported_languages.txt")).unwrap(),
        DEFAULT_LANGUAGES.join("\n")
    );
    assert!(
        !settings.join("depots.txt").exists()
            || fs::read_to_string(settings.join("depots.txt")).unwrap() == "731"
    );
    let logged = logs.borrow().clone();
    assert!(
        logged
            .iter()
            .any(|line| line.starts_with("Could not fetch achievements:"))
    );
    assert!(
        logged
            .iter()
            .any(|line| line.starts_with("Could not fetch languages:"))
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "✓ Created languages file with defaults")
    );
    assert!(
        logged
            .iter()
            .any(|line| line.starts_with("Could not fetch depots:"))
    );
}

#[test]
fn fetch_dlcs_prefers_steamcmd_then_store_fallback() {
    let http = FakeHttp::new().route(
        &format!("{STEAMCMD_API_URL}/730"),
        200,
        json!({"data":{"730":{
            "extended":{"listofdlc":"100,200"},
            "depots":{"731":{"dlcappid":"300"}}
        }}})
        .to_string(),
    );
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let store = |_: i64| -> Option<Vec<i64>> { panic!("store should not be called") };
    let names = |ids: &[i64]| -> BTreeMap<i64, String> {
        ids.iter().map(|id| (*id, format!("Name {id}"))).collect()
    };
    let dlcs = fetch_dlcs(&http, 730, &store, &names, &log);
    assert_eq!(dlcs.len(), 3);
    assert_eq!(dlcs["100"], "Name 100");
    assert_eq!(dlcs["300"], "Name 300");
    let logged = logs.borrow().clone();
    assert!(
        logged
            .iter()
            .any(|line| line == "  DLC: trying SteamCMD API for 730...")
    );
    assert!(
        logged.iter().any(
            |line| line == "  DLC: SteamCMD found 3 IDs (listofdlc+depots) — fetching names..."
        )
    );

    // SteamCMD fails, store fallback returns IDs.
    logs.borrow_mut().clear();
    let failing = FakeHttp::new().route(&format!("{STEAMCMD_API_URL}/731"), 500, "boom");
    let store = |app: i64| -> Option<Vec<i64>> { (app == 731).then(|| vec![400, 500]) };
    let dlcs = fetch_dlcs(&failing, 731, &store, &names, &log);
    assert_eq!(dlcs.len(), 2);
    assert_eq!(dlcs["500"], "Name 500");
    let logged = logs.borrow().clone();
    assert!(
        logged
            .iter()
            .any(|line| line.starts_with("  DLC: SteamCMD API failed"))
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "  DLC: trying Steam Store API for 731...")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "  DLC: Steam Store found 2 IDs — fetching names...")
    );

    // Both sources fail / return nothing.
    logs.borrow_mut().clear();
    let none_store = |_: i64| -> Option<Vec<i64>> { None };
    let empty_store = |_: i64| -> Option<Vec<i64>> { Some(Vec::new()) };
    assert!(fetch_dlcs(&failing, 732, &none_store, &names, &log).is_empty());
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "  DLC: Steam Store returned no data for 732")
    );
    assert!(fetch_dlcs(&failing, 733, &empty_store, &names, &log).is_empty());
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "  DLC: Steam Store returned empty DLC list for 733")
    );
}

#[test]
fn gbe_saves_root_is_platform_aware() {
    let tmp = TempDir::new("cfg-root");
    let home = tmp.path().join("home");
    let appdata = tmp.path().join("appdata");
    let xdg = tmp.path().join("xdg");
    assert_eq!(
        gbe_saves_root_with(true, &home, Some(&appdata), Some(&xdg)),
        appdata.join("GSE Saves")
    );
    assert_eq!(
        gbe_saves_root_with(true, &home, None, None),
        home.join("AppData").join("Roaming").join("GSE Saves")
    );
    assert_eq!(
        gbe_saves_root_with(false, &home, Some(&appdata), Some(&xdg)),
        xdg.join("GSE Saves")
    );
    assert_eq!(
        gbe_saves_root_with(false, &home, None, None),
        home.join(".local").join("share").join("GSE Saves")
    );
}

#[test]
fn generate_simple_mode_writes_all_offline_files() {
    let tmp = TempDir::new("cfg-generate");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let gbe_root = tmp.path().join("gse");
    let default_avatar = tmp.path().join("SFF.png");
    write_file(&default_avatar, b"png-bytes");
    let options = GenerateOptions {
        app_id: 730,
        target_dir: game.clone(),
        language: "english".to_string(),
        steam_id: "76561198001737783".to_string(),
        player_name: "Player".to_string(),
        dlc_list: Some(BTreeMap::from([("100".to_string(), "DLC One".to_string())])),
        cloud_save_paths: None,
        avatar_path: None,
        simple_mode: true,
        gbe_saves_root: gbe_root.clone(),
        default_avatar_path: Some(default_avatar),
    };
    let generator = ConfigGenerator::new(None);
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let http = FakeHttp::new();
    assert!(generator.generate(&http, &options, None, &log));
    assert_eq!(http.request_count(), 0);
    let settings = game.join("steam_settings");
    assert_eq!(
        fs::read_to_string(game.join("steam_appid.txt")).unwrap(),
        "730"
    );
    assert!(
        fs::read_to_string(settings.join("configs.app.ini"))
            .unwrap()
            .contains("100=DLC One")
    );
    assert!(
        fs::read_to_string(settings.join("configs.overlay.ini"))
            .unwrap()
            .contains("enable_experimental_overlay=0")
    );
    assert!(settings.join("configs.main.ini").exists());
    assert_eq!(
        fs::read_to_string(settings.join("controller/controls.txt")).unwrap(),
        DEFAULT_CONTROLLER_MAPPINGS
    );
    assert!(!settings.join("achievements.json").exists());
    assert!(!settings.join("supported_languages.txt").exists());
    assert!(!settings.join("depots.txt").exists());
    let global = gbe_root.join("settings");
    assert_eq!(
        fs::read_to_string(global.join("configs.main.ini")).unwrap(),
        render_global_main_config(true)
    );
    assert!(global.join("account_avatar.png").exists());
    assert!(
        fs::read_to_string(global.join("configs.user.ini"))
            .unwrap()
            .contains("account_name=Player\n")
    );
    let logged = logs.borrow().clone();
    assert!(
        logged
            .iter()
            .any(|line| line == "Simple mode: skipping API calls (achievements/languages/depots)")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "Config generation complete")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "✓ Created steam_appid.txt")
    );
    assert!(logged.iter().any(|line| line == "✓ Added 1 DLCs to config"));
    assert!(
        logged
            .iter()
            .any(|line| line == "✓ Deployed default avatar (SFF.png) → global settings")
    );
}

#[test]
fn generate_non_simple_mode_fetches_and_handles_failures() {
    let tmp = TempDir::new("cfg-generate-full");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let gbe_root = tmp.path().join("gse");
    let custom_avatar = tmp.path().join("avatar.jpg");
    write_file(&custom_avatar, b"jpg-bytes");
    let options = GenerateOptions {
        app_id: 730,
        target_dir: game.clone(),
        language: "french".to_string(),
        steam_id: "765".to_string(),
        player_name: "Bob".to_string(),
        dlc_list: None,
        cloud_save_paths: None,
        avatar_path: Some(custom_avatar),
        simple_mode: false,
        gbe_saves_root: gbe_root.clone(),
        default_avatar_path: None,
    };
    let generator = ConfigGenerator::new(None);
    let http = FakeHttp::new().route(
        &format!("{STEAMCMD_API_URL}/730"),
        200,
        json!({"data":{"730":{
            "extended":{"listofdlc":"100"},
            "depots":{"731":{},"baselanguages":"english"}
        }}})
        .to_string(),
    );
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let dlc_fetcher = |_app: i64, _log: &dyn Fn(&str)| -> BTreeMap<String, String> {
        BTreeMap::from([("100".to_string(), "Fetched DLC".to_string())])
    };
    assert!(generator.generate(&http, &options, Some(&dlc_fetcher), &log));
    let settings = game.join("steam_settings");
    assert!(
        fs::read_to_string(settings.join("configs.app.ini"))
            .unwrap()
            .contains("100=Fetched DLC")
    );
    assert_eq!(
        fs::read_to_string(settings.join("supported_languages.txt")).unwrap(),
        "english"
    );
    assert_eq!(
        fs::read_to_string(settings.join("depots.txt")).unwrap(),
        "731"
    );
    assert!(gbe_root.join("settings/account_avatar.jpg").exists());
    let logged = logs.borrow().clone();
    assert!(
        logged
            .iter()
            .any(|line| line == "No Steam Web API key - skipping achievements")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "✓ Deployed custom avatar → global settings")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "✓ Fetched 1 DLCs from API")
    );

    // Failure path: target directory is a file, so creation fails gracefully.
    let bad_target = tmp.path().join("not-a-dir");
    write_file(&bad_target, b"x");
    let bad_options = GenerateOptions {
        target_dir: bad_target,
        ..options
    };
    logs.borrow_mut().clear();
    assert!(!generator.generate(&http, &bad_options, None, &log));
    assert!(logs.borrow().iter().any(|line| line.starts_with("Error: ")));
}
