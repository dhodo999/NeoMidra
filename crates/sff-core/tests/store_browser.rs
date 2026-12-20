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

//! Tests for the Hubcap Manifest store browser API client
//! (`sff/network/store_browser.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;

use common::{FakeHttp, TempDir};
use serde_json::json;
use sff_core::settings::SettingsStore;
use sff_core::store_browser::{
    BASE_URL, GameInfo, LibraryPage, StoreApiClient, coerce_show_software, list_games,
    list_games_for_settings, parse_platforms, validate_api_key,
};

fn client<'a>(http: &'a FakeHttp, log: &'a RefCell<Vec<String>>) -> StoreApiClient<'a> {
    StoreApiClient::new(http, "smm_key", 8.0, |line| {
        log.borrow_mut().push(line.to_string());
    })
}

#[test]
fn parse_platforms_handles_all_shapes() {
    assert_eq!(
        parse_platforms(&json!({"platforms": ["Windows", "macos", "win", "Windows"]})),
        vec!["windows", "macos"]
    );
    assert_eq!(
        parse_platforms(&json!({"platforms": "windows,macos|osx"})),
        vec!["windows", "macos"]
    );
    assert_eq!(
        parse_platforms(&json!({"oslist": "win32,linux64"})),
        vec!["windows", "linux"]
    );
    assert_eq!(
        parse_platforms(&json!({"Windows": true, "Mac": "yes", "LINUX": "1"})),
        vec!["windows", "macos", "linux"]
    );
    assert_eq!(
        parse_platforms(&json!({"os_list": ["SteamOS", "os x"], "linux": "false"})),
        vec!["linux", "macos"]
    );
    assert_eq!(
        parse_platforms(&json!({"platforms": []})),
        Vec::<String>::new()
    );
    assert_eq!(
        parse_platforms(&json!({"platforms": [123]})),
        Vec::<String>::new()
    );
    assert_eq!(parse_platforms(&json!("windows")), Vec::<String>::new());
}

#[test]
fn library_page_pagination_and_software_setting() {
    let page = LibraryPage {
        games: Vec::new(),
        total: 201,
        offset: 0,
        limit: 100,
    };
    assert_eq!(page.total_pages(), 3);
    let zero = LibraryPage {
        games: Vec::new(),
        total: 50,
        offset: 0,
        limit: 0,
    };
    assert_eq!(zero.total_pages(), 1);
    let empty = LibraryPage::default();
    assert_eq!(empty.total_pages(), 1);
    assert_eq!(empty.limit, 100);

    assert!(!coerce_show_software(None));
    assert!(!coerce_show_software(Some(&json!(""))));
    assert!(coerce_show_software(Some(&json!(true))));
    assert!(!coerce_show_software(Some(&json!(false))));
    assert!(coerce_show_software(Some(&json!("yes"))));
    assert!(!coerce_show_software(Some(&json!(" false "))));
    assert!(!coerce_show_software(Some(&json!("off"))));
    assert!(!coerce_show_software(Some(&json!("NO"))));
    assert!(!coerce_show_software(Some(&json!("0"))));

    let entries = vec![
        json!({"id": 1, "type": "game"}),
        json!({"id": 2, "type": "software"}),
        json!({"id": 3, "type": " Software "}),
        json!({"id": 4}),
        json!({"id": 5, "type": 7}),
    ];
    let hidden = list_games(&entries, false);
    assert_eq!(hidden.len(), 3);
    assert_eq!(hidden[0]["id"], 1);
    assert_eq!(hidden[1]["id"], 4);
    assert_eq!(hidden[2]["id"], 5);
    let shown = list_games(&entries, true);
    assert_eq!(shown.len(), 5);
}

#[test]
fn list_games_for_settings_reads_setting_or_defaults_hidden() {
    let tmp = TempDir::new("sb-settings");
    let entries = vec![json!({"id": 1, "type": "software"}), json!({"id": 2})];
    let settings = SettingsStore::new(tmp.path().join("settings.bin"), tmp.path().join("key.bin"));
    // Missing setting => conservative hide-software default.
    assert_eq!(list_games_for_settings(&entries, Some(&settings)).len(), 1);
    settings
        .set("store_show_software", rmpv::Value::Boolean(true))
        .unwrap();
    assert_eq!(list_games_for_settings(&entries, Some(&settings)).len(), 2);
    settings
        .set("store_show_software", rmpv::Value::String("off".into()))
        .unwrap();
    assert_eq!(list_games_for_settings(&entries, Some(&settings)).len(), 1);
    assert_eq!(list_games_for_settings(&entries, None).len(), 1);
}

#[test]
fn validate_api_key_distinguishes_invalid_server_and_network() {
    let log: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let http = FakeHttp::new().route(
        &format!("{BASE_URL}/user/stats"),
        200,
        json!({"ok": true}).to_string(),
    );
    let c = client(&http, &log);
    assert_eq!(c.test_api_key(), (true, ""));
    let request = &http.requests()[0];
    assert_eq!(request.url, "https://hubcapmanifest.com/api/v1/user/stats");
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer smm_key")
    );
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "User-Agent" && v == "SteaMidra/1.0")
    );

    let http_401 = FakeHttp::new().route(&format!("{BASE_URL}/user/stats"), 401, "");
    let log_401: RefCell<Vec<String>> = RefCell::new(Vec::new());
    assert_eq!(
        client(&http_401, &log_401).test_api_key(),
        (false, "invalid")
    );
    let http_403 = FakeHttp::new().route(&format!("{BASE_URL}/user/stats"), 403, "");
    let log_403: RefCell<Vec<String>> = RefCell::new(Vec::new());
    assert_eq!(
        client(&http_403, &log_403).test_api_key(),
        (false, "invalid")
    );
    let http_500 = FakeHttp::new().route(&format!("{BASE_URL}/user/stats"), 500, "");
    let log_500: RefCell<Vec<String>> = RefCell::new(Vec::new());
    assert_eq!(
        client(&http_500, &log_500).test_api_key(),
        (false, "server")
    );
    let http_400 = FakeHttp::new().route(&format!("{BASE_URL}/user/stats"), 400, "");
    let log_400: RefCell<Vec<String>> = RefCell::new(Vec::new());
    assert_eq!(
        client(&http_400, &log_400).test_api_key(),
        (false, "invalid")
    );
    let http_err = FakeHttp::new();
    let log_err: RefCell<Vec<String>> = RefCell::new(Vec::new());
    assert_eq!(
        client(&http_err, &log_err).test_api_key(),
        (false, "network")
    );
    assert!(log_err.borrow().iter().any(|line| line.contains("network")));

    let empty = FakeHttp::new();
    let log_empty: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let logger = |line: &str| log_empty.borrow_mut().push(line.to_string());
    assert_eq!(validate_api_key(&empty, "  ", &logger), (false, "invalid"));
    assert_eq!(empty.request_count(), 0);
    let ok_http = FakeHttp::new().route(&format!("{BASE_URL}/user/stats"), 200, "");
    assert_eq!(validate_api_key(&ok_http, " smm_ok ", &logger), (true, ""));
}

#[test]
fn get_library_parses_games_and_quietly_skips_errors() {
    let log: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let body = json!({
        "total_count": 3,
        "games": [
            {
                "game_id": 730,
                "game_name": "Counter-Strike 2",
                "uploaded_date": "2026-01-01",
                "manifest_available": true,
                "manifest_size": 1234,
                "platforms": ["windows", "linux"]
            },
            {
                "appid": "570",
                "name": "Dota 2",
                "last_updated": "2025-12-31",
                "manifest_available": false,
                "manifest_size": "55",
                "oslist": "windows"
            },
            {
                "appid": "abc",
                "manifest_size": 0
            }
        ]
    })
    .to_string();
    let url = format!("{BASE_URL}/library?limit=50&offset=10&sort_by=name&search=dota+2");
    let http = FakeHttp::new().route(&url, 200, body);
    let c = client(&http, &log);
    let page = c.get_library(50, 10, Some("dota 2"), "name");
    assert_eq!(page.total, 3);
    assert_eq!(page.offset, 10);
    assert_eq!(page.limit, 50);
    assert_eq!(page.games.len(), 3);
    assert_eq!(
        page.games[0],
        GameInfo {
            app_id: 730,
            name: "Counter-Strike 2".to_string(),
            last_updated: "2026-01-01".to_string(),
            status: "available".to_string(),
            size: 1234,
            platforms: vec!["windows".to_string(), "linux".to_string()],
        }
    );
    assert_eq!(page.games[1].app_id, 570);
    assert_eq!(page.games[1].size, 55);
    assert_eq!(page.games[1].status, "");
    assert_eq!(page.games[1].platforms, vec!["windows"]);
    assert_eq!(page.games[2].app_id, 0);
    assert_eq!(page.games[2].name, "App abc");
    assert_eq!(http.requests()[0].url, url);

    // Missing total_count falls back to the game count, and omitted search is
    // not appended.
    let http_min = FakeHttp::new().route(
        &format!("{BASE_URL}/library?limit=5&offset=0&sort_by=updated"),
        200,
        json!({"games": [{"game_id": 1, "game_name": "One"}]}).to_string(),
    );
    let log_min: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let page = client(&http_min, &log_min).get_library(5, 0, None, "updated");
    assert_eq!(page.total, 1);
    assert_eq!(page.games[0].name, "One");

    // Quiet-skip statuses return an empty page keeping offset/limit.
    for status in [400, 500, 503] {
        let http_skip = FakeHttp::new().route(&url, status, "");
        let log_skip: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let page = client(&http_skip, &log_skip).get_library(50, 10, Some("dota 2"), "name");
        assert!(page.games.is_empty());
        assert_eq!(page.offset, 10);
        assert_eq!(page.limit, 50);
        assert_eq!(page.total, 0);
        assert!(
            log_skip
                .borrow()
                .iter()
                .any(|line| line.contains("hubcap library api 500")
                    || line.contains("hubcap library api 503")
                    || line.contains("hubcap library api 400"))
        );
    }
    // Other HTTP errors keep offset/limit; transport errors use defaults.
    let http_404 = FakeHttp::new().route(&url, 404, "");
    let log_404: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let page = client(&http_404, &log_404).get_library(50, 10, Some("dota 2"), "name");
    assert!(page.games.is_empty());
    assert_eq!(page.offset, 10);
    let http_err = FakeHttp::new();
    let log_err: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let page = client(&http_err, &log_err).get_library(50, 10, None, "updated");
    assert!(page.games.is_empty());
    assert_eq!(page.offset, 0);
    assert_eq!(page.limit, 100);
    assert!(
        log_err
            .borrow()
            .iter()
            .any(|line| line.starts_with("hubcap library unreachable"))
    );
}

#[test]
fn search_and_all_games_map_shapes_and_failures() {
    let log: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let url_obj = format!("{BASE_URL}/search?q=cyber&limit=25&appid=true");
    let http_obj = FakeHttp::new().route(
        &url_obj,
        200,
        json!({"results": [{"game_id": 1091500, "name": "Cyberpunk 2077", "platforms": "windows"}]})
            .to_string(),
    );
    let results = client(&http_obj, &log).search_library("cyber", 25, true);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].app_id, 1091500);
    assert_eq!(results[0].name, "Cyberpunk 2077");
    assert_eq!(results[0].platforms, vec!["windows"]);
    let url_arr = format!("{BASE_URL}/search?q=cyber&limit=25");
    let http_arr = FakeHttp::new().route(
        &url_arr,
        200,
        json!([{"appid": 2, "game_name": "Two"}]).to_string(),
    );
    let log_arr: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let results = client(&http_arr, &log_arr).search_library("cyber", 25, false);
    assert_eq!(results[0].app_id, 2);
    assert_eq!(results[0].name, "Two");
    // Quiet skip and generic status error.
    let http_skip = FakeHttp::new().route(&url_obj, 500, "");
    let log_skip: RefCell<Vec<String>> = RefCell::new(Vec::new());
    assert!(
        client(&http_skip, &log_skip)
            .search_library("cyber", 25, true)
            .is_empty()
    );
    let http_404 = FakeHttp::new().route(&url_obj, 404, "");
    let log_404: RefCell<Vec<String>> = RefCell::new(Vec::new());
    assert!(
        client(&http_404, &log_404)
            .search_library("cyber", 25, true)
            .is_empty()
    );
    let http_err = FakeHttp::new();
    let log_err: RefCell<Vec<String>> = RefCell::new(Vec::new());
    assert!(
        client(&http_err, &log_err)
            .search_library("cyber", 25, true)
            .is_empty()
    );
    assert!(
        log_err
            .borrow()
            .iter()
            .any(|line| line.starts_with("Search failed"))
    );

    let http_games = FakeHttp::new().route(
        &format!("{BASE_URL}/games"),
        200,
        json!([{"game_id": 10, "game_name": "Ten"}, {"appid": 11, "name": "Eleven"}]).to_string(),
    );
    let log_games: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let games = client(&http_games, &log_games).get_all_games();
    assert_eq!(games.len(), 2);
    assert_eq!(games[0].app_id, 10);
    assert_eq!(games[0].name, "Ten");
    assert_eq!(games[1].app_id, 11);
    let http_games_obj = FakeHttp::new().route(
        &format!("{BASE_URL}/games"),
        200,
        json!({"games": [{"game_id": 12, "name": "Twelve"}]}).to_string(),
    );
    let log_obj: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let games = client(&http_games_obj, &log_obj).get_all_games();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].app_id, 12);
    let http_bad = FakeHttp::new().route(&format!("{BASE_URL}/games"), 500, "");
    let log_bad: RefCell<Vec<String>> = RefCell::new(Vec::new());
    assert!(client(&http_bad, &log_bad).get_all_games().is_empty());
    assert!(
        log_bad
            .borrow()
            .iter()
            .any(|line| line.starts_with("Failed to get all games"))
    );
}

#[test]
fn status_cache_ttl_force_refresh_and_eviction() {
    let log: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let http = FakeHttp::new()
        .route(
            &format!("{BASE_URL}/status/730"),
            200,
            json!({"status": "available", "message": "ready"}).to_string(),
        )
        .route(&format!("{BASE_URL}/status/999"), 500, "");
    let mut client = StoreApiClient::new(&http, "k", 8.0, |line| {
        log.borrow_mut().push(line.to_string());
    });
    let first = client.get_game_status(730, false, 100.0);
    assert_eq!(first.status, "available");
    assert_eq!(first.message, "ready");
    assert_eq!(first.cached_at, 100.0);
    assert_eq!(http.request_count(), 1);
    let cached = client.get_game_status(730, false, 399.0);
    assert_eq!(cached.status, "available");
    assert_eq!(cached.cached_at, 100.0);
    assert_eq!(http.request_count(), 1);
    let refreshed = client.get_game_status(730, false, 400.0);
    assert_eq!(refreshed.cached_at, 400.0);
    assert_eq!(http.request_count(), 2);
    let _forced = client.get_game_status(730, true, 401.0);
    assert_eq!(http.request_count(), 3);

    let error = client.get_game_status(999, false, 402.0);
    assert_eq!(error.status, "error");
    assert!(error.message.contains("500"));
    // Errors are not cached.
    let error2 = client.get_game_status(999, false, 403.0);
    assert_eq!(error2.status, "error");
    assert_eq!(http.request_count(), 5);

    // Cache eviction: inserting the 501st drops the oldest half.
    let mut builder = FakeHttp::new();
    for id in 1..=501u64 {
        builder = builder.route(
            &format!("{BASE_URL}/status/{id}"),
            200,
            json!({"status": "ok", "message": ""}).to_string(),
        );
    }
    let log_evict: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let mut evict = StoreApiClient::new(&builder, "k", 8.0, |line| {
        log_evict.borrow_mut().push(line.to_string());
    });
    for id in 1..=501u64 {
        let _ = evict.get_game_status(id, false, id as f64);
    }
    assert_eq!(builder.request_count(), 501);
    // Newest entry still cached.
    let _ = evict.get_game_status(501, false, 502.0);
    assert_eq!(builder.request_count(), 501);
    // Oldest entry was dropped and is refetched.
    let _ = evict.get_game_status(1, false, 502.0);
    assert_eq!(builder.request_count(), 502);
}

#[test]
fn downloads_depots_and_user_stats() {
    let log: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let http = FakeHttp::new()
        .route(
            &format!("{BASE_URL}/manifest/730"),
            200,
            b"MANIFEST".to_vec(),
        )
        .route(
            &format!("{BASE_URL}/lua/730"),
            200,
            "-- lua\naddappid(730)\n",
        )
        .route(
            &format!("{BASE_URL}/generate/workshopmanifest/55"),
            200,
            b"WORKSHOP".to_vec(),
        )
        .route(
            &format!("{BASE_URL}/generate/manifest/730"),
            200,
            json!({"depots": [101, "102", "bad"]}).to_string(),
        )
        .route(
            &format!("{BASE_URL}/generate/manifest/731"),
            200,
            json!([103, "104"]).to_string(),
        )
        .route(&format!("{BASE_URL}/generate/manifest/732"), 500, "")
        .route(
            &format!("{BASE_URL}/user/stats"),
            200,
            json!({"daily_usage": 2, "daily_limit": 10}).to_string(),
        );
    let c = client(&http, &log);
    assert_eq!(c.get_manifest(730).as_deref(), Some(&b"MANIFEST"[..]));
    assert_eq!(
        c.get_lua_content(730).as_deref(),
        Some("-- lua\naddappid(730)\n")
    );
    assert_eq!(
        c.get_workshop_manifest(55).as_deref(),
        Some(&b"WORKSHOP"[..])
    );
    assert_eq!(c.get_game_depots(730), vec![101, 102]);
    assert_eq!(c.get_game_depots(731), vec![103, 104]);
    assert_eq!(c.get_game_depots(732), Vec::<u64>::new());
    assert_eq!(c.get_game_depots(999), Vec::<u64>::new());
    assert_eq!(c.get_user_stats().unwrap()["daily_usage"], 2);
    assert!(c.get_manifest(999).is_none());
    assert!(c.get_lua_content(999).is_none());
    assert!(c.get_workshop_manifest(999).is_none());
    let http_empty = FakeHttp::new();
    let log_empty: RefCell<Vec<String>> = RefCell::new(Vec::new());
    assert!(client(&http_empty, &log_empty).get_user_stats().is_none());
    assert!(
        log.borrow()
            .iter()
            .any(|line| line.starts_with("Failed to download manifest for 999"))
    );
    assert!(
        log.borrow()
            .iter()
            .any(|line| line.starts_with("Failed to get lua for 999"))
    );
    assert!(
        log.borrow()
            .iter()
            .any(|line| line.starts_with("Morrenus depot list failed for 732"))
    );
}
