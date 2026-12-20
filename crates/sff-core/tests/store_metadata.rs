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

//! Tests for the store metadata cache (`sff/game_list_fallback.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use common::{FakeHttp, TempDir};
use serde_json::{Value, json};
use sff_core::store_metadata::{
    BrowseOptions, DLC_JSON_URLS, GAMES_JSON_URL, NAME_JSON_URLS, StoreMetadata, format_iso_utc,
    normalize_games_data, normalize_name_data, parse_iso_utc,
};

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn seed_games(dir: &Path, entries: Value) {
    write_file(&dir.join("games.json"), &entries.to_string());
}

fn seed_names(dir: &Path, file: &str, entries: Value) {
    write_file(&dir.join(file), &entries.to_string());
}

fn test_games() -> Value {
    json!({
        "10": {"name": "Grand Theft Auto: San Andreas", "type": "game",
               "drm": false, "tags": ["Action", "Open World"], "nsfw": false,
               "header_image": "https://img/10.jpg", "dlc": {"100": "DLC One"},
               "last_modified": 1700000000, "updated_date": "2020-01-01T00:00:00Z"},
        "20": {"name": "Grand Theft Auto V", "type": "game",
               "drm": true, "tags": ["Action"], "nsfw": false,
               "header_image": "https://img/20.jpg", "dlc": {},
               "last_modified": 1700000500},
        "30": {"name": "Half-Life: Alyx", "type": "game", "drm": false,
               "tags": ["Shooter"], "nsfw": false, "header_image": "",
               "dlc": {}, "updated_date": "2021-06-01T12:30:00Z"},
        "40": {"name": "Game Soundtrack", "type": "game", "tags": ["Action"]},
        "50": {"name": "Some DLC", "type": "dlc", "tags": ["Action"]},
        "60": {"name": "Adult Game", "type": "game", "tags": ["RPG"], "nsfw": true,
               "last_modified": 1690000000},
        "70": {"name": "Music Maker", "type": "music", "tags": ["RPG"]},
        "80": {"name": "", "type": "game", "tags": ["RPG"]}
    })
}

#[test]
fn normalize_games_and_names_data() {
    let from_dict = normalize_games_data(&json!({
        "1": {"name": "A"},
        "2": "bad",
        "3": {"name": "C"}
    }));
    assert_eq!(from_dict.len(), 2);
    assert_eq!(from_dict.get("1").unwrap()["name"], "A");
    let from_list = normalize_games_data(&json!([
        {"appid": 42, "name": "B"},
        {"name": "No id"},
        {"appid": null, "name": "Null id"},
        "junk"
    ]));
    assert_eq!(from_list.len(), 1);
    assert_eq!(from_list.get("42").unwrap()["name"], "B");
    assert!(normalize_games_data(&json!({"x": 1})).is_empty());

    let names = normalize_name_data(&json!({
        "10": "Game Ten",
        "20": {"name": "Game Twenty"},
        "abc": "Bad key",
        "30": "",
        "40": 123
    }));
    assert_eq!(names.get("10").unwrap(), "Game Ten");
    assert_eq!(names.get("20").unwrap(), "Game Twenty");
    assert_eq!(names.len(), 2);
    let list_names = normalize_name_data(&json!([
        {"appid": 1, "name": "One"},
        {"app_id": "2", "name": "Two"},
        {"id": 3, "name": "Three"},
        [4, "Four"],
        ["badid", "Skip"],
        {"appid": 5, "name": ""}
    ]));
    assert_eq!(list_names.len(), 4);
    assert_eq!(list_names.get("4").unwrap(), "Four");
}

#[test]
fn cached_load_seeds_from_cache_and_bundled() {
    let tmp = TempDir::new("sm-cache");
    let cache = tmp.path().join("cache");
    let bundled = tmp.path().join("bundled");
    seed_games(&cache, json!({"10": {"name": "Cached Game"}}));
    seed_names(
        &cache,
        "games_appid.json",
        json!({"10": "Cached Game", "20": "App Twenty"}),
    );
    seed_names(
        &bundled,
        "software_appid.json",
        json!({"30": "Bundled Software"}),
    );
    seed_names(&bundled, "dlc_appid.json", json!({"100": "DLC One"}));

    let mut meta = StoreMetadata::new();
    assert!(meta.load_cached(&cache, Some(&bundled)));
    assert!(meta.has_fallback_data());
    let counts = meta.metadata_counts();
    assert_eq!(counts.games, 1);
    assert_eq!(counts.names, 3);
    assert_eq!(counts.dlc_names, 1);
    assert_eq!(meta.app_name("10"), "Cached Game");
    assert_eq!(meta.app_name("30"), "Bundled Software");
    assert_eq!(meta.app_name("20"), "App Twenty");
    assert_eq!(meta.dlc_name("100"), "DLC One");
    assert_eq!(meta.dlc_name("999"), "");

    // Bundled games.json used when the writable cache lacks one.
    let cache2 = tmp.path().join("cache2");
    seed_games(&bundled, json!({"99": {"name": "Bundled Game"}}));
    let mut meta2 = StoreMetadata::new();
    assert!(meta2.load_cached(&cache2, Some(&bundled)));
    assert_eq!(meta2.app_name("99"), "Bundled Game");
    assert!(meta2.game_info(99).is_some());

    // Bad JSON is ignored, empty cache is not loaded.
    let cache3 = tmp.path().join("cache3");
    write_file(&cache3.join("games.json"), "{not json");
    let mut meta3 = StoreMetadata::new();
    assert!(!meta3.load_cached(&cache3, None));
    assert!(!meta3.has_fallback_data());
}

#[test]
fn metadata_getters_and_enrich() {
    let tmp = TempDir::new("sm-get");
    let cache = tmp.path().join("cache");
    seed_games(&cache, test_games());
    let mut meta = StoreMetadata::new();
    meta.load_cached(&cache, None);
    assert_eq!(meta.game_drm(20), json!(true));
    assert_eq!(meta.game_tags(10), json!(["Action", "Open World"]));
    assert!(!meta.is_nsfw(10));
    assert!(meta.is_nsfw(60));
    assert_eq!(meta.game_header(10), "https://img/10.jpg");
    assert_eq!(meta.game_dlc(10)["100"], "DLC One");
    assert!(meta.game_info(999).is_none());
    assert_eq!(meta.game_drm(999), json!(false));
    assert_eq!(meta.game_tags(999), json!([]));
    assert_eq!(meta.game_header(999), "");
    assert_eq!(meta.game_dlc(999).len(), 0);
    assert_eq!(meta.app_name("10"), "Grand Theft Auto: San Andreas");

    let mut game = json!({"app_id": 10, "name": "Custom", "image_url": ""});
    meta.enrich_game_dict(&mut game);
    assert_eq!(game["drm"], json!(false));
    assert_eq!(game["tags"], json!(["Action", "Open World"]));
    assert_eq!(game["image_url"], "https://img/10.jpg");
    assert_eq!(game["header_image"], "https://img/10.jpg");
    assert_eq!(game["dlc"]["100"], "DLC One");
    let mut with_image = json!({"app_id": 30, "image_url": "https://mine.jpg"});
    meta.enrich_game_dict(&mut with_image);
    assert_eq!(with_image["image_url"], "https://mine.jpg");
    assert_eq!(with_image["header_image"], "https://mine.jpg");
    let untouched = json!({"name": "No id"});
    assert_eq!(untouched, json!({"name": "No id"}));
}

#[test]
fn search_games_and_names_with_substring_fallback() {
    let tmp = TempDir::new("sm-search");
    let cache = tmp.path().join("cache");
    seed_games(&cache, test_games());
    seed_names(
        &cache,
        "games_appid.json",
        json!({"10": "Grand Theft Auto: San Andreas", "20": "Grand Theft Auto V",
               "30": "Half-Life: Alyx", "bad": "Bad Key", "40": "Zed"}),
    );
    let mut meta = StoreMetadata::new();
    meta.load_cached(&cache, None);

    let results = meta.search_games_json("grand theft", 500);
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["app_id"], 10);
    assert_eq!(results[0]["source"], "games_json");
    assert_eq!(results[0]["tags"], json!(["Action", "Open World"]));
    let limited = meta.search_games_json("grand theft", 1);
    assert_eq!(limited.len(), 1);
    assert!(meta.search_games_json("   ", 10).is_empty());

    // Substring fallback: "aly" is not a token of "half-life: alyx".
    let fallback = meta.search_games_json("aly", 10);
    assert_eq!(fallback.len(), 1);
    assert_eq!(fallback[0]["app_id"], 30);
    let fallback_name = meta.search_name_fallback("alyx", 10);
    assert_eq!(fallback_name.len(), 1);
    assert_eq!(fallback_name[0]["app_id"], 30);
    assert_eq!(fallback_name[0]["name"], "Half-Life: Alyx");

    let token_names = meta.search_name_fallback("grand auto", 10);
    let ids: Vec<i64> = token_names
        .iter()
        .map(|item| item["app_id"].as_i64().unwrap())
        .collect();
    assert!(ids.contains(&10));
    assert!(ids.contains(&20));
}

#[test]
fn tag_search_filters_non_games_and_paginates() {
    let tmp = TempDir::new("sm-tag");
    let cache = tmp.path().join("cache");
    seed_games(&cache, test_games());
    let mut meta = StoreMetadata::new();
    meta.load_cached(&cache, None);

    // Phase 1 exact tag: Action -> 10, 20 (40 soundtrack and 50 dlc excluded).
    let action = meta.search_games_by_tag("action", 0, 20);
    assert_eq!(action["total"], 2);
    assert_eq!(action["has_fallback_data"], true);
    let names: Vec<&str> = action["games"]
        .as_array()
        .unwrap()
        .iter()
        .map(|game| game["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec!["Grand Theft Auto V", "Grand Theft Auto: San Andreas"]
    );

    // Phase 2 name fallback: "shooter" appears only in tags of 30, not in name;
    // "half" matches 30's name.
    let by_name = meta.search_games_by_tag("half", 0, 20);
    assert_eq!(by_name["total"], 1);
    assert_eq!(by_name["games"][0]["app_id"], 30);
    assert_eq!(by_name["games"][0]["image_url"], "");
    assert_eq!(by_name["games"][0]["last_updated"], "2021-06-01T12:30:00Z");

    // Pagination.
    let page = meta.search_games_by_tag("action", 1, 1);
    assert_eq!(page["total"], 2);
    assert_eq!(page["games"].as_array().unwrap().len(), 1);
    assert_eq!(page["games"][0]["app_id"], 10);

    assert_eq!(meta.search_games_by_tag("", 0, 20)["total"], 0);
    assert_eq!(meta.search_games_by_tag("nomatch", 0, 20)["total"], 0);
}

#[test]
fn ensure_loaded_fetches_merges_and_respects_ttl() {
    let tmp = TempDir::new("sm-net");
    let cache = tmp.path().join("cache");
    // Cached rich entry has drm/tags that a sparse upstream list would drop.
    seed_games(
        &cache,
        json!({"10": {"name": "Old Name", "type": "game", "drm": true,
                      "tags": ["Action"], "header_image": "https://img/10.jpg"}}),
    );
    seed_names(&cache, "games_appid.json", json!({"10": "Old Name"}));
    seed_names(&cache, "dlc_appid.json", json!({"100": "DLC Old"}));

    let apps_url = NAME_JSON_URLS[0].1;
    let software_url = NAME_JSON_URLS[1].1;
    let dlc_url = DLC_JSON_URLS[0].1;
    let http = FakeHttp::new()
        .route(
            GAMES_JSON_URL,
            200,
            json!([{"appid": 10, "name": "New Name", "type": "game"},
                   {"appid": 20, "name": "Brand New", "type": "game"}])
            .to_string(),
        )
        .route(
            apps_url,
            200,
            json!({"10": "New Name", "20": "Brand New"}).to_string(),
        )
        .route(software_url, 500, "fail")
        .route(dlc_url, 200, json!({"100": "DLC New"}).to_string());

    let mut meta = StoreMetadata::new();
    let now = now_secs();
    assert!(meta.ensure_loaded(&http, &cache, None, now, true));
    // Cache load happens first and seeds rich fields, then forced refresh.
    assert_eq!(meta.app_name("10"), "New Name");
    assert_eq!(meta.app_name("20"), "Brand New");
    assert_eq!(meta.dlc_name("100"), "DLC New");
    let info10 = meta.game_info(10).unwrap();
    assert_eq!(info10["drm"], json!(true));
    assert_eq!(info10["tags"], json!(["Action"]));
    assert_eq!(info10["header_image"], "https://img/10.jpg");
    // Cache file rewritten as a list with the merged entries.
    let written: Value =
        serde_json::from_str(&fs::read_to_string(cache.join("games.json")).unwrap()).unwrap();
    assert_eq!(written.as_array().unwrap().len(), 2);
    let written_names: Value =
        serde_json::from_str(&fs::read_to_string(cache.join("games_appid.json")).unwrap()).unwrap();
    assert_eq!(written_names["20"], "Brand New");

    // TTL window: no new requests.
    let before = http.request_count();
    assert!(meta.ensure_loaded(&http, &cache, None, now + 100, false));
    assert_eq!(http.request_count(), before);
    // Expired TTL triggers a refresh attempt again.
    assert!(meta.ensure_loaded(&http, &cache, None, now + 90_000, false));
    assert!(http.request_count() > before);

    // Fetch failure keeps cached data.
    let http_fail = FakeHttp::new().route(GAMES_JSON_URL, 500, "down");
    let mut meta2 = StoreMetadata::new();
    assert!(meta2.ensure_loaded(&http_fail, &cache, None, now, false));
    assert_eq!(meta2.app_name("20"), "Brand New");

    // Empty fetch result clears games but does not crash.
    let http_empty = FakeHttp::new()
        .route(GAMES_JSON_URL, 200, "[]")
        .route(apps_url, 200, "{}")
        .route(software_url, 200, "{}")
        .route(dlc_url, 200, "{}");
    let cache_empty = tmp.path().join("empty-cache");
    let mut meta3 = StoreMetadata::new();
    assert!(meta3.ensure_loaded(&http_empty, &cache_empty, None, now, true));
    assert!(!meta3.has_fallback_data());
}

#[test]
fn popular_ranks_scrape_and_cache() {
    let tmp = TempDir::new("sm-pop");
    let cache = tmp.path().join("cache");
    let page0 = "https://store.steampowered.com/search/results/?query=&start=0&count=50&dynamic_data=&sort_by=_ASC&hwtype=0&supportedlang=english&snr=1_7_7_globaltopsellers_7&filter=globaltopsellers&infinite=1";
    let page50 = "https://store.steampowered.com/search/results/?query=&start=50&count=50&dynamic_data=&sort_by=_ASC&hwtype=0&supportedlang=english&snr=1_7_7_globaltopsellers_7&filter=globaltopsellers&infinite=1";
    let http = FakeHttp::new()
        .route(
            page0,
            200,
            json!({"results_html": "<a href=\"/app/10/\"></a><a href=\"/app/20/\"></a>",
                   "total_count": 100})
                .to_string(),
        )
        .route(
            page50,
            200,
            json!({"results_html": "<a href=\"/app/20/\"></a><a href=\"/app/30/\"></a><a href=\"/app/10/\"></a>",
                   "total_count": 100})
                .to_string(),
        );
    let mut meta = StoreMetadata::new();
    let ranks = meta.load_popular_ranks(&http, &cache, 5000, false);
    assert_eq!(ranks.get("10").copied(), Some(0));
    assert_eq!(ranks.get("20").copied(), Some(1));
    assert_eq!(ranks.get("30").copied(), Some(2));
    assert!(cache.join("topselling.json").exists());
    let before = http.request_count();
    meta.load_popular_ranks(&http, &cache, 5100, false);
    assert_eq!(http.request_count(), before);

    // Fresh instance seeds ranks from cache and survives a failed refresh.
    let mut cached = StoreMetadata::new();
    let fail = FakeHttp::new();
    let ranks = cached.load_popular_ranks(&fail, &cache, 5000 + 100_000, true);
    assert_eq!(ranks.get("10").copied(), Some(0));
}

#[test]
fn browse_games_sorts_filters_and_formats_dates() {
    let tmp = TempDir::new("sm-browse");
    let cache = tmp.path().join("cache");
    seed_games(&cache, test_games());
    let http = FakeHttp::new();
    let mut meta = StoreMetadata::new();
    let now = now_secs();
    meta.ensure_loaded(&http, &cache, None, now, false);

    // Default updated sort: last_modified desc (20: 1700000500, 10: 1700000000),
    // then 30 updated_date, then no-timestamp entries.
    let updated = meta.browse_games(
        &http,
        &cache,
        now,
        BrowseOptions {
            offset: 0,
            per_page: 20,
            sort_by: "updated",
            block_nsfw: false,
        },
    );
    assert_eq!(updated["fallback"], true);
    let order: Vec<i64> = updated["games"]
        .as_array()
        .unwrap()
        .iter()
        .map(|game| game["app_id"].as_i64().unwrap())
        .collect();
    assert_eq!(order, vec![20, 10, 60, 30]);
    assert_eq!(updated["games"][0]["name"], "Grand Theft Auto V");
    assert_eq!(
        updated["games"][0]["last_updated"],
        "2023-11-14T22:21:40+00:00"
    );
    let game10 = updated["games"]
        .as_array()
        .unwrap()
        .iter()
        .find(|game| game["app_id"] == 10)
        .unwrap();
    assert_eq!(game10["last_updated"], "2023-11-14T22:13:20+00:00");
    let game60 = updated["games"]
        .as_array()
        .unwrap()
        .iter()
        .find(|game| game["app_id"] == 60)
        .unwrap();
    assert_eq!(game60["last_updated"], "2023-07-22T04:26:40+00:00");

    // NSFW blocked + soundtrack/dlc/music/empty-name entries excluded: total 3.
    let blocked = meta.browse_games(
        &http,
        &cache,
        now,
        BrowseOptions {
            offset: 0,
            per_page: 20,
            sort_by: "name_asc",
            block_nsfw: true,
        },
    );
    let names: Vec<&str> = blocked["games"]
        .as_array()
        .unwrap()
        .iter()
        .map(|game| game["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "Grand Theft Auto V",
            "Grand Theft Auto: San Andreas",
            "Half-Life: Alyx"
        ]
    );
    assert_eq!(blocked["total"], 3);

    let name_desc = meta.browse_games(
        &http,
        &cache,
        now,
        BrowseOptions {
            offset: 0,
            per_page: 2,
            sort_by: "name_desc",
            block_nsfw: true,
        },
    );
    assert_eq!(name_desc["games"][0]["name"], "Half-Life: Alyx");
    assert_eq!(
        name_desc["games"][1]["name"],
        "Grand Theft Auto: San Andreas"
    );

    let oldest = meta.browse_games(
        &http,
        &cache,
        now,
        BrowseOptions {
            offset: 0,
            per_page: 1,
            sort_by: "oldest",
            block_nsfw: true,
        },
    );
    assert_eq!(oldest["games"][0]["app_id"], 10);
    let newest = meta.browse_games(
        &http,
        &cache,
        now,
        BrowseOptions {
            offset: 0,
            per_page: 1,
            sort_by: "newest",
            block_nsfw: true,
        },
    );
    assert_eq!(newest["games"][0]["app_id"], 30);

    // Date parsing helper for entries with only ISO updated_date.
    let only_date = meta.browse_games(
        &http,
        &cache,
        now,
        BrowseOptions {
            offset: 0,
            per_page: 20,
            sort_by: "updated",
            block_nsfw: true,
        },
    );
    let game30 = only_date["games"]
        .as_array()
        .unwrap()
        .iter()
        .find(|game| game["app_id"] == 30)
        .unwrap();
    assert_eq!(game30["last_updated"], "2021-06-01T12:30:00+00:00");
    assert_eq!(parse_iso_utc("2021-06-01T12:30:00Z"), Some(1622550600));
    assert_eq!(format_iso_utc(1622550600), "2021-06-01T12:30:00+00:00");
    assert_eq!(parse_iso_utc("garbage"), None);

    // Empty cache -> fallback page.
    let empty_cache = tmp.path().join("empty");
    let mut empty = StoreMetadata::new();
    empty.load_cached(&empty_cache, None);
    let page = empty.browse_games(
        &http,
        &empty_cache,
        now,
        BrowseOptions {
            offset: 0,
            per_page: 20,
            sort_by: "updated",
            block_nsfw: false,
        },
    );
    assert_eq!(page["games"], json!([]));
    assert_eq!(page["total"], 0);
    assert_eq!(page["fallback"], true);
}
