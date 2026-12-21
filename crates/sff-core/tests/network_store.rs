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

//! Tests for Steam Store helpers, Pixeldrain downloads and Lua choice
//! helpers (`sff/network/steam_store.py`, `sff/network/pixeldrain.py`,
//! `sff/lua/choices.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::{FakeHttp, TempDir};
use serde_json::json;
use sff_core::lua_choices::{
    app_search_lines, fallback_apps_from_json, normalize_app_id, parse_steam_apps_response,
    saved_lua_options, selected_app_id, valid_app_id,
};
use sff_core::pixeldrain::{
    PROXY_LIST_URL, download_pixeldrain_with, extract_pixeldrain_id, fetch_fresh_proxies,
    load_cached_proxies, normalize_proxy, parse_content_disposition, proxy_list,
    save_cached_proxies, validate_archive,
};
use sff_core::steam_store::{
    app_details_url, fetch_store_items_batch, fetch_store_platforms_batch, get_app_details,
    get_app_name_from_store, get_dlc_list, get_dlc_names, get_game_name_with,
    load_official_items_cache, parse_store_platforms, save_official_items_cache, search_store,
    store_items_url, store_page_url, store_platforms_url, store_search_url,
};

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn steam_store_app_details_dlc_and_names() {
    let details_url = app_details_url(730);
    assert_eq!(
        details_url,
        "https://store.steampowered.com/api/appdetails?appids=730&l=english"
    );
    let http = FakeHttp::new()
        .route(
            &details_url,
            200,
            json!({"730": {"success": true, "data": {"name": "Counter-Strike 2",
                   "header_image": "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/730/hash/header.jpg",
                   "dlc": [731, "732", "bad", 733]}}})
            .to_string(),
        )
        .route(
            &app_details_url(999),
            200,
            json!({"999": {"success": false}}).to_string(),
        )
        .route(
            &app_details_url(900),
            200,
            json!({"900": {"success": true, "data": {"name": "No Dlc"}}}).to_string(),
        )
        .route(
            "https://store.steampowered.com/api/appdetails/?appids=900",
            200,
            json!({"900": {"data": {"name": "No Dlc"}}}).to_string(),
        );

    let details = get_app_details(&http, 730).unwrap();
    assert_eq!(details.name, "Counter-Strike 2");
    assert_eq!(
        details.header_image,
        "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/730/hash/header.jpg"
    );
    assert_eq!(details.dlc, vec![731, 732, 733]);
    assert!(get_app_details(&http, 999).is_none());
    assert!(get_app_details(&http, 900).unwrap().dlc.is_empty());
    assert!(get_app_details(&http, 12345).is_none());

    let (name, dlc) = get_dlc_list(&http, 730).unwrap();
    assert_eq!(name, "Counter-Strike 2");
    assert_eq!(dlc.len(), 3);
    let (name, _) = get_dlc_list(&http, 900).unwrap();
    assert_eq!(name, "No Dlc");
    assert!(get_dlc_list(&http, 999).is_none());

    let names_http = FakeHttp::new()
        .route(
            &app_details_url(731),
            200,
            json!({"731": {"success": true, "data": {"name": "DLC A"}}}).to_string(),
        )
        .route(&app_details_url(732), 500, "err");
    let names = get_dlc_names(&names_http, &[731, 732, 733]);
    assert_eq!(names.get(&731).unwrap(), "DLC A");
    assert_eq!(names.get(&732).unwrap(), "DLC 732");
    assert_eq!(names.get(&733).unwrap(), "DLC 733");

    // Name resolution helper: local cache first.
    assert_eq!(
        get_game_name_with(Some("Local Name"), &http, 730).as_deref(),
        Some("Local Name")
    );
    assert_eq!(
        get_game_name_with(None, &http, 900).as_deref(),
        Some("No Dlc")
    );
    assert_eq!(get_game_name_with(Some(""), &http, 555), None);
}

#[test]
fn steam_store_page_title_parsing() {
    let url = store_page_url(730);
    assert_eq!(url, "https://store.steampowered.com/app/730/");
    let http = FakeHttp::new()
        .route(
            &url,
            200,
            "<html><head><title>Counter-Strike 2 on Steam</title></head></html>",
        )
        .route(
            &store_page_url(10),
            200,
            "<title>Save 60% on Game Name on Steam</title>",
        )
        .route(&store_page_url(20), 200, "<title>Juego en Steam</title>")
        .route(&store_page_url(30), 200, "<title>No title tag</title>")
        .route(&store_page_url(40), 404, "missing");
    assert_eq!(
        get_app_name_from_store(&http, 730).as_deref(),
        Some("Counter-Strike 2")
    );
    assert_eq!(
        get_app_name_from_store(&http, 10).as_deref(),
        Some("Game Name")
    );
    assert_eq!(get_app_name_from_store(&http, 20).as_deref(), Some("Juego"));
    assert_eq!(get_app_name_from_store(&http, 30), None);
    assert_eq!(get_app_name_from_store(&http, 40), None);
    assert_eq!(get_app_name_from_store(&http, 50), None);
}

#[test]
fn pixeldrain_id_proxy_and_cache_helpers() {
    assert_eq!(
        extract_pixeldrain_id("https://pixeldrain.com/u/Abc123").as_deref(),
        Some("Abc123")
    );
    assert_eq!(
        extract_pixeldrain_id("https://pixeldrain.com/api/file/Abc123?download").as_deref(),
        Some("Abc123")
    );
    assert_eq!(
        extract_pixeldrain_id("https://pixeldra.in/u/Abc123/").as_deref(),
        Some("Abc123")
    );
    assert_eq!(
        extract_pixeldrain_id("https://pixeldrain.com/file/Abc123/x").as_deref(),
        Some("Abc123")
    );
    assert_eq!(
        extract_pixeldrain_id("rawid123").as_deref(),
        Some("rawid123")
    );
    assert_eq!(extract_pixeldrain_id(""), None);
    assert_eq!(extract_pixeldrain_id("abc"), None);
    assert_eq!(extract_pixeldrain_id("https://example.com/u/Abc123"), None);
    assert_eq!(extract_pixeldrain_id("https://pixeldrain.com/l/abc"), None);

    assert_eq!(
        normalize_proxy("proxy.example.com"),
        Some("https://proxy.example.com/".to_string())
    );
    assert_eq!(
        normalize_proxy(" http://p.example.com "),
        Some("http://p.example.com/".to_string())
    );
    assert_eq!(
        normalize_proxy("HTTPS://p.example.com/"),
        Some("HTTPS://p.example.com/".to_string())
    );
    assert_eq!(normalize_proxy("  "), None);

    let tmp = TempDir::new("pd-cache");
    let cache = tmp.path().join(".cache/pd_proxy.json");
    let (proxies, ts) = load_cached_proxies(&cache);
    assert!(proxies.is_empty());
    assert_eq!(ts, 0.0);
    save_cached_proxies(&cache, &["https://a/".to_string()], 5000);
    let (proxies, ts) = load_cached_proxies(&cache);
    assert_eq!(proxies, vec!["https://a/".to_string()]);
    assert_eq!(ts, 5000.0);
    write_file(&cache, b"{bad");
    let (proxies, ts) = load_cached_proxies(&cache);
    assert!(proxies.is_empty());
    assert_eq!(ts, 0.0);
}

#[test]
fn pixeldrain_fetch_and_pick_proxy_list() {
    let tmp = TempDir::new("pd-fetch");
    let cache = tmp.path().join("pd_proxy.json");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let http = FakeHttp::new().route(
        PROXY_LIST_URL,
        200,
        json!({"proxies": ["a.example.com", " https://b.example.com/ ", "", 5]}).to_string(),
    );
    let fresh = fetch_fresh_proxies(&http, &cache, 1000, &log);
    assert_eq!(
        fresh,
        vec![
            "https://a.example.com/".to_string(),
            "https://b.example.com/".to_string()
        ]
    );
    let (cached, ts) = load_cached_proxies(&cache);
    assert_eq!(cached, fresh);
    assert_eq!(ts, 1000.0);
    let request = &http.requests()[0];
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "Cache-Control" && v == "no-store")
    );
    assert!(request.headers.iter().any(|(k, _)| k == "User-Agent"));

    // Fresh cache short-circuits network.
    let empty = FakeHttp::new();
    let list = proxy_list(&empty, &cache, 1000 + 3600, &log);
    assert_eq!(list, fresh);
    assert_eq!(empty.request_count(), 0);

    // Stale cache refetches; failure keeps cached list.
    let stale_fail = FakeHttp::new().route(PROXY_LIST_URL, 500, "down");
    let list = proxy_list(&stale_fail, &cache, 100_000, &log);
    assert_eq!(list, fresh);
    assert!(logs.borrow().iter().any(|line| {
        line.contains("proxy list fetch failed (HTTP status 500), falling back to cache")
    }));

    // Single proxy field dict shape.
    let single = FakeHttp::new().route(
        PROXY_LIST_URL,
        200,
        json!({"proxy": "only.example.com"}).to_string(),
    );
    let cache2 = tmp.path().join("pd_proxy2.json");
    let fresh = fetch_fresh_proxies(&single, &cache2, 1000, &log);
    assert_eq!(fresh, vec!["https://only.example.com/".to_string()]);
}

#[test]
fn pixeldrain_content_disposition_archive_validation_and_download() {
    assert_eq!(
        parse_content_disposition("attachment; filename=\"game.zip\"").as_deref(),
        Some("game.zip")
    );
    assert_eq!(
        parse_content_disposition("attachment; filename*=UTF-8''my%20file.7z").as_deref(),
        Some("my%20file.7z")
    );
    assert_eq!(parse_content_disposition(""), None);

    let tmp = TempDir::new("pd-dl");
    let zipish = tmp.path().join("file.bin");
    write_file(&zipish, b"PK\x03\x04rest");
    let renamed = validate_archive(&zipish).unwrap();
    assert_eq!(renamed.extension().unwrap(), "zip");
    assert!(!zipish.exists());
    let unknown = tmp.path().join("junk.bin");
    write_file(&unknown, b"<html>not archive</html>");
    assert!(validate_archive(&unknown).is_none());
    assert!(validate_archive(&tmp.path().join("missing")).is_none());

    let cache = tmp.path().join("pd_proxy.json");
    save_cached_proxies(&cache, &["https://proxy.example.com/".to_string()], 9000);
    let http = FakeHttp::new().route(
        "https://proxy.example.com/abc123def",
        200,
        b"PK\x03\x04lotsofzip".to_vec(),
    );
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let opened: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let browser = |url: &str| opened.borrow_mut().push(url.to_string());
    let out = tmp.path().join("out");
    let result = download_pixeldrain_with(&http, "abc123def", &out, &cache, 9000, &log, &browser);
    let path = result.unwrap();
    assert_eq!(path.extension().unwrap(), "zip");
    assert!(path.exists());
    assert!(opened.borrow().is_empty());

    // Content-Disposition filename is honoured.
    let named_http = FakeHttp::new().route_with_headers(
        "https://proxy.example.com/namedfile",
        200,
        &[("Content-Disposition", "attachment; filename=Named.rar")],
        b"Rar!rest".to_vec(),
    );
    let out_named = tmp.path().join("out_named");
    let named = download_pixeldrain_with(
        &named_http,
        "namedfile",
        &out_named,
        &cache,
        9000,
        &log,
        &browser,
    )
    .unwrap();
    assert_eq!(named.file_name().unwrap().to_str().unwrap(), "Named.rar");

    // Proxy fails -> direct fallback used.
    let http_direct = FakeHttp::new().route(
        "https://pixeldrain.com/api/file/xyz78901?download",
        200,
        b"7z\xbc\xafrest".to_vec(),
    );
    let out2 = tmp.path().join("out2");
    let result = download_pixeldrain_with(
        &http_direct,
        "xyz78901",
        &out2,
        &cache,
        9000,
        &log,
        &browser,
    );
    let path = result.unwrap();
    assert_eq!(path.extension().unwrap(), "7z");
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "  All proxies failed. Trying direct pixeldrain...")
    );

    // Both fail -> browser opens share page.
    let http_fail = FakeHttp::new();
    let out3 = tmp.path().join("out3");
    assert!(
        download_pixeldrain_with(&http_fail, "none1234", &out3, &cache, 9000, &log, &browser)
            .is_none()
    );
    assert_eq!(
        opened.borrow().last().unwrap(),
        "https://pixeldrain.com/u/none1234"
    );
    assert!(logs.borrow().iter().any(|line| line
        == "Could not download from pixeldrain. Opening the share page in your browser."));

    // Invalid archive -> deleted and browser opened.
    let http_junk = FakeHttp::new().route(
        "https://proxy.example.com/junkfile",
        200,
        b"<html>not an archive</html>".to_vec(),
    );
    let out4 = tmp.path().join("out4");
    assert!(
        download_pixeldrain_with(&http_junk, "junkfile", &out4, &cache, 9000, &log, &browser)
            .is_none()
    );
    assert!(!out4.join("junkfile.bin").exists());
    assert!(logs
        .borrow()
        .iter()
        .any(|line| line == "Downloaded file isn't a valid archive (got HTML or junk). Opening the share page in your browser."));
}

#[test]
fn lua_choices_helpers() {
    let mut names = BTreeMap::new();
    names.insert("730".to_string(), "CS2".to_string());
    names.insert("440".to_string(), "TF2".to_string());
    let options = saved_lua_options(Path::new("/saved"), &names);
    assert_eq!(
        options[0],
        ("TF2".to_string(), Path::new("/saved").join("440.lua"))
    );
    assert_eq!(options[1].0, "CS2");

    assert_eq!(normalize_app_id("730"), "730");
    assert_eq!(
        normalize_app_id("https://store.steampowered.com/app/730/Counter_Strike_2/"),
        "730"
    );
    assert_eq!(normalize_app_id("try game 12345 please"), "12345");
    assert_eq!(normalize_app_id("no digits"), "");
    assert_eq!(normalize_app_id(""), "");
    assert!(valid_app_id(""));
    assert!(valid_app_id("abc 123"));
    assert!(!valid_app_id("abc"));

    let apps = vec![
        json!({"appid": 730, "name": "Counter-Strike 2"}),
        json!({"appid": 440}),
    ];
    let lines = app_search_lines(&apps);
    assert_eq!(
        lines,
        vec![
            "Counter-Strike 2 [ID=730]".to_string(),
            "UNKNOWN GAME [ID=440]".to_string()
        ]
    );
    assert_eq!(
        selected_app_id(Some("Counter-Strike 2 [ID=730]")).as_deref(),
        Some("730")
    );
    assert_eq!(selected_app_id(Some("no match")), None);
    assert_eq!(selected_app_id(None), None);

    let response =
        json!({"response": {"apps": [{"appid": 10}], "have_more_results": true, "last_appid": 99}});
    let parsed = parse_steam_apps_response(&response);
    assert_eq!(parsed.apps.len(), 1);
    assert!(parsed.have_more);
    assert_eq!(parsed.last_appid, Some(json!(99)));
    let done = parse_steam_apps_response(&json!({"response": {"apps": []}}));
    assert!(!done.have_more);
    assert_eq!(done.last_appid, None);

    let dict_fallback = fallback_apps_from_json(&json!({"10": "Ten", "20": "Twenty"}));
    assert_eq!(dict_fallback.len(), 2);
    assert_eq!(dict_fallback[0]["appid"], 10);
    assert_eq!(dict_fallback[0]["name"], "Ten");
    let list_fallback =
        fallback_apps_from_json(&json!([{"appid": 30, "name": "Thirty"}, {"name": "skip"}]));
    assert_eq!(list_fallback.len(), 1);
    assert_eq!(list_fallback[0]["appid"], 30);
    assert!(fallback_apps_from_json(&json!({"x": {"nested": true}})).is_empty());
}

#[test]
fn steam_store_resolves_batch_items_and_searches_official_names() {
    let items_url = store_items_url(&[4150720]);
    let search_url = store_search_url("Drunken Goddess Reflux");
    let http = FakeHttp::new()
        .route(
            &items_url,
            200,
            json!({"response": {"store_items": [{
                "appid": 4150720,
                "name": "Drunken Goddess Reflux",
                "assets": {
                    "asset_url_format": "steam/apps/4150720/${FILENAME}?t=1",
                    "header": "hash/header.jpg"
                }
            }]}})
            .to_string(),
        )
        .route(
            &search_url,
            200,
            json!({"items": [{
                "id": 4150720,
                "name": "Drunken Goddess Reflux",
                "tiny_image": "https://img/tiny.jpg"
            }]})
            .to_string(),
        );
    let items = fetch_store_items_batch(&http, &[4150720]);
    let item = items.get(&4150720).unwrap();
    assert_eq!(item.name, "Drunken Goddess Reflux");
    assert_eq!(
        item.header_image,
        "https://shared.steamstatic.com/store_item_assets/steam/apps/4150720/hash/header.jpg?t=1"
    );
    let results = search_store(&http, "Drunken Goddess Reflux");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].name, "Drunken Goddess Reflux");
    assert_eq!(results[0].header_image, "https://img/tiny.jpg");

    let tmp = TempDir::new("official-cache");
    let mut cache = BTreeMap::new();
    cache.insert(4150720, item.clone());
    save_official_items_cache(tmp.path(), &cache).unwrap();
    let loaded = load_official_items_cache(tmp.path());
    assert_eq!(loaded.get(&4150720).unwrap().name, "Drunken Goddess Reflux");
}

#[test]
fn steam_store_platforms_batch_extracts_os_tags() {
    let url = store_platforms_url(&[730, 440]);
    assert!(url.contains("include_platforms"));
    let http = FakeHttp::new().route(
        &url,
        200,
        json!({"response": {"store_items": [
            {"appid": 730, "platforms": {"windows": true, "mac": true, "steamos_linux": true}},
            {"appid": 440, "platforms": {"linux": true}}
        ]}})
        .to_string(),
    );
    let platforms = fetch_store_platforms_batch(&http, &[730, 440]);
    assert_eq!(
        platforms.get(&730),
        Some(&vec![
            "linux".to_string(),
            "macos".to_string(),
            "windows".to_string()
        ])
    );
    assert_eq!(platforms.get(&440), Some(&vec!["linux".to_string()]));
    assert!(fetch_store_platforms_batch(&FakeHttp::new(), &[730]).is_empty());
    assert!(fetch_store_platforms_batch(&http, &[0, -5]).is_empty());
    assert!(parse_store_platforms(&json!({})).is_empty());
}
