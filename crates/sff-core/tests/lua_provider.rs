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

//! Tests for the Lua provider database helpers and contributor pipeline
//! (`sff/lua/provider.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use common::{FakeHttp, TempDir};
use serde_json::{Value, json};
use sff_core::lua::{Provider, ProviderEntry, is_valid_id, is_valid_key};
use sff_core::lua_provider::{
    ALLOWED_KINDS, MAX_ITEMS_PER_REQUEST, PROVIDER_REFRESH_INTERVAL_SECONDS, PROVIDER_URLS,
    SUBMIT_URL, SubmitItem, bundled_provider_path, cache_dir, cache_path_seeded,
    chunk_submit_items, collect_submit_candidates, contributor_due, download_provider_update,
    enrich_submit_items_with_steam_appinfo, filter_attributed_source, installed_provider_path,
    load_provider, mark_contributor_run, provider_file_candidates, provider_update_due,
    provider_update_state, reset_contributor_state, strip_provider_metadata, submit_items,
    update_cache_from_lua_bytes,
};
use sff_core::resolve::AppInfoProvider;
use sff_core::settings::SettingsStore;

fn key(ch: char) -> String {
    ch.to_string().repeat(64)
}

fn temp_settings(tmp: &TempDir) -> SettingsStore {
    SettingsStore::new(tmp.path().join("settings.bin"), tmp.path().join("key.bin"))
}

struct FakeInfo(HashMap<u64, Value>);

impl AppInfoProvider for FakeInfo {
    fn apps_info(&self, app_ids: &[u64]) -> HashMap<u64, Value> {
        app_ids
            .iter()
            .filter_map(|id| self.0.get(id).map(|v| (*id, v.clone())))
            .collect()
    }

    fn app_info(&self, app_id: u64) -> Option<Value> {
        self.0.get(&app_id).cloned()
    }
}

#[test]
fn paths_candidates_and_loading_merge_corrupt_files_skipped() {
    let tmp = TempDir::new("lp-paths");
    let data_dir = tmp.path().join("data");
    let lua_dir = tmp.path().join("sff").join("lua");
    fs::create_dir_all(&lua_dir).unwrap();

    assert_eq!(
        bundled_provider_path(&lua_dir),
        lua_dir.join("fallback_depotkeys.json")
    );
    assert_eq!(
        installed_provider_path(&data_dir),
        data_dir
            .join("_internal")
            .join("sff")
            .join("lua")
            .join("fallback_depotkeys.json")
    );
    let dir = cache_dir(&data_dir, &lua_dir, true).unwrap();
    assert_eq!(dir, data_dir.join("provider_cache"));
    assert!(dir.is_dir());
    assert_eq!(cache_dir(&data_dir, &lua_dir, false).unwrap(), lua_dir);
    let linux_cache = cache_path_seeded(&data_dir, &lua_dir, true).unwrap();
    assert_eq!(
        linux_cache,
        data_dir
            .join("provider_cache")
            .join("fallback_depotkeys.json")
    );
    fs::write(
        bundled_provider_path(&lua_dir),
        json!({"730": {"key": key('a'), "name": "CS2", "kind": "game"}}).to_string(),
    )
    .unwrap();
    let seeded = cache_path_seeded(&data_dir, &lua_dir, true).unwrap();
    assert!(seeded.exists());
    let candidates = provider_file_candidates(&data_dir, &lua_dir, true);
    assert_eq!(candidates.len(), 3);
    assert_eq!(candidates[0], bundled_provider_path(&lua_dir));
    assert_eq!(candidates[1], installed_provider_path(&data_dir));
    assert_eq!(candidates[2], seeded);

    let second = tmp.path().join("second.json");
    fs::write(
        &second,
        json!({"730": {"key": key('b'), "kind": "game"}, "100": "nothex"}).to_string(),
    )
    .unwrap();
    let broken = tmp.path().join("broken.json");
    fs::write(&broken, "{not json").unwrap();
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let loaded = load_provider(&[bundled_provider_path(&lua_dir), broken, second], &log);
    assert_eq!(loaded.get("730").unwrap().key, key('b'));
    assert_eq!(loaded.get("100").unwrap().key, "nothex");
    assert_eq!(loaded.get("100").unwrap().kind, "unknown");
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.starts_with("provider load failed for"))
    );

    let stripped = strip_provider_metadata(&loaded);
    assert_eq!(
        stripped.get("730").map(String::as_str),
        Some(key('b').as_str())
    );
    assert_eq!(stripped.get("100").map(String::as_str), Some("nothex"));
    assert!(is_valid_id("730"));
    assert!(!is_valid_id("7a"));
    assert!(is_valid_key(&key('a')));
    assert!(ALLOWED_KINDS.contains(&"dlc_depot"));
    assert_eq!(PROVIDER_URLS.len(), 2);
    assert_eq!(PROVIDER_REFRESH_INTERVAL_SECONDS, 6 * 60 * 60);
}

#[test]
fn update_cache_from_lua_bytes_adds_missing_keys_and_metadata() {
    let mut provider = Provider::new();
    provider.insert(
        "100".to_string(),
        ProviderEntry {
            key: key('c'),
            name: "Existing".to_string(),
            kind: "depot".to_string(),
            parent_appid: "730".to_string(),
            parent_name: "CS2".to_string(),
        },
    );
    let lua = format!(
        "-- comment\naddappid(730, 1, \"{}\")\naddappid(100, 1, \"{}\")\naddappid(101, 0, \"{}\")\naddappid(102, 1, \"bad\")\n",
        key('a').to_uppercase(),
        key('d'),
        key('e')
    );
    let added =
        update_cache_from_lua_bytes(&mut provider, lua.as_bytes(), "730", "Counter-Strike 2");
    assert_eq!(added, 2);
    let root = provider.get("730").unwrap();
    assert_eq!(root.key, key('a'));
    assert_eq!(root.name, "Counter-Strike 2");
    assert_eq!(root.kind, "game");
    assert!(root.parent_appid.is_empty());
    assert!(root.parent_name.is_empty());
    let depot = provider.get("101").unwrap();
    assert_eq!(depot.key, key('e'));
    assert_eq!(depot.name, "Depot 101");
    assert_eq!(depot.kind, "depot");
    assert_eq!(depot.parent_appid, "730");
    assert_eq!(depot.parent_name, "Counter-Strike 2");
    assert_eq!(provider.get("100").unwrap().key, key('c'));
    assert_eq!(provider.get("100").unwrap().name, "Existing");
    assert!(!provider.contains_key("102"));
    assert_eq!(
        update_cache_from_lua_bytes(&mut provider, lua.as_bytes(), "730", "Counter-Strike 2"),
        0
    );
}

#[test]
fn update_state_and_download_provider_update() {
    let tmp = TempDir::new("lp-update");
    let settings = temp_settings(&tmp);
    let initial = provider_update_state(&settings, 1_000);
    assert_eq!(initial["due"], true);
    assert_eq!(initial["last_attempt_at"], 0);
    assert_eq!(initial["next_due_at"], 0);
    assert_eq!(
        initial["interval_seconds"],
        PROVIDER_REFRESH_INTERVAL_SECONDS
    );
    assert!(provider_update_due(&settings, 1_000));

    let target = tmp.path().join("cache").join("fallback_depotkeys.json");
    let other = tmp.path().join("other.json");
    let http = FakeHttp::new().route(PROVIDER_URLS[0], 500, "").route(
        PROVIDER_URLS[1],
        200,
        json!({"730": {"key": key('a'), "name": "CS2", "kind": "game"}}).to_string(),
    );
    let result = download_provider_update(
        &http,
        &PROVIDER_URLS,
        20_000,
        &[target.clone(), other.clone()],
        &settings,
        5_000,
    );
    assert_eq!(result["ok"], true);
    assert_eq!(result["url"], PROVIDER_URLS[1]);
    assert_eq!(result["count"], 1);
    assert_eq!(result["paths"].as_array().unwrap().len(), 2);
    assert_eq!(
        result["errors"],
        json!([format!("{}: HTTP 500", PROVIDER_URLS[0])])
    );
    assert_eq!(result["save_errors"], json!([]));
    assert_eq!(result["last_attempt_at"], 5_000);
    assert_eq!(result["last_success_at"], 5_000);
    assert_eq!(result["last_error"], "");
    assert_eq!(result["due"], false);
    assert_eq!(
        result["next_due_at"],
        5_000 + PROVIDER_REFRESH_INTERVAL_SECONDS
    );
    assert_eq!(
        settings
            .get("provider_last_update_check")
            .unwrap()
            .unwrap()
            .as_str(),
        Some("5000")
    );
    assert_eq!(
        settings
            .get("provider_last_update_attempt")
            .unwrap()
            .unwrap()
            .as_str(),
        Some("5000")
    );
    let saved: Value = serde_json::from_str(&fs::read_to_string(&target).unwrap()).unwrap();
    assert_eq!(saved["730"]["key"], key('a'));
    assert_eq!(
        provider_update_state(&settings, 5_000 + PROVIDER_REFRESH_INTERVAL_SECONDS)["due"],
        true
    );

    let failing = FakeHttp::new().route(PROVIDER_URLS[0], 404, "");
    let failed = download_provider_update(
        &failing,
        &PROVIDER_URLS[..1],
        1_000,
        &[tmp.path().join("never.json")],
        &settings,
        9_000,
    );
    assert_eq!(failed["ok"], false);
    assert_eq!(
        failed["errors"],
        json!([format!("{}: HTTP 404", PROVIDER_URLS[0])])
    );
    assert_eq!(
        failed["last_error"],
        format!("{}: HTTP 404", PROVIDER_URLS[0])
    );
    assert_eq!(failed["last_success_at"], 5_000);
}

#[test]
fn filter_attributed_source_rejects_casefolded_banner() {
    assert!(filter_attributed_source(
        "-- downloaded using depotbox\naddappid(1)"
    ));
    assert!(filter_attributed_source("Downloaded using DepotBox"));
    assert!(!filter_attributed_source("-- clean lua\naddappid(1)"));
}

#[test]
fn collect_candidates_scans_saved_lua_and_steam_dirs() {
    let tmp = TempDir::new("lp-collect");
    let saved = tmp.path().join("saved_lua");
    let steam = tmp.path().join("steam");
    let stplug = steam.join("config").join("stplug-in");
    let lua_dir = steam.join("config").join("lua");
    fs::create_dir_all(&saved).unwrap();
    fs::create_dir_all(&stplug).unwrap();
    fs::create_dir_all(&lua_dir).unwrap();
    let state = tmp.path().join("state.json");
    fs::write(
        &state,
        json!({"sent_items": [format!("730:{}", key('a'))]}).to_string(),
    )
    .unwrap();
    let body = format!(
        "-- header\naddappid(730) -- Counter-Strike 2\naddappid(730, 1, \"{}\") -- CS2 root\naddappid(100, 1, \"{}\") -- Game content\naddappid(101, 0, \"{}\")\naddappid(102, 1, \"{}\")\naddappid(200, 1, \"{}\")\n",
        key('a'),
        key('b'),
        key('c'),
        key('c'),
        key('d'),
    );
    fs::write(saved.join("730.lua"), &body).unwrap();
    fs::write(stplug.join("731.lua"), &body).unwrap();
    fs::write(
        stplug.join("attributed.lua"),
        "Downloaded using DepotBox\naddappid(900, 1, \"bad\")",
    )
    .unwrap();
    fs::write(lua_dir.join("b.json"), "{}").unwrap();
    fs::write(
        steam.join("config").join("config.vdf"),
        "\"InstallConfigStore\" {}",
    )
    .unwrap();

    let report = collect_submit_candidates(Some(&steam), &saved, &state);
    assert_eq!(report.valid, 4);
    assert_eq!(report.invalid, 0);
    assert_eq!(report.duplicates, 4);
    assert_eq!(report.already_submitted, 2);
    let ids: Vec<&str> = report.items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, vec!["100", "101", "102", "200"]);
    assert_eq!(report.items[0].name, "Game content");
    assert_eq!(report.items[0].parent_appid.as_deref(), Some("730"));
    assert_eq!(
        report.items[0].parent_name.as_deref(),
        Some("Counter-Strike 2")
    );
    assert_eq!(report.items[1].name, "Depot 101");
    assert_eq!(report.items[1].kind, "depot");
    assert!(report.items[1].parent_appid.is_some());

    let dup_root = tmp.path().join("dup");
    fs::create_dir_all(&dup_root).unwrap();
    fs::write(
        dup_root.join("1.lua"),
        format!(
            "addappid(1, 1, \"{k}\")\naddappid(1, 1, \"{k}\")\naddappid(2, 1, \"bad\")\n",
            k = key('f')
        ),
    )
    .unwrap();
    let dup_report = collect_submit_candidates(None, &dup_root, &tmp.path().join("none.json"));
    assert_eq!(dup_report.valid, 1);
    assert_eq!(dup_report.duplicates, 1);
    assert_eq!(dup_report.items[0].kind, "depot");
}

#[test]
fn enrich_items_fills_metadata_and_orphan_parents() {
    let mut provider = Provider::new();
    provider.insert(
        "228980".to_string(),
        ProviderEntry {
            key: key('a'),
            name: "Steamworks Shared".to_string(),
            kind: "game".to_string(),
            parent_appid: String::new(),
            parent_name: String::new(),
        },
    );
    provider.insert(
        "228988".to_string(),
        ProviderEntry {
            key: key('b'),
            name: "Shared Depot".to_string(),
            kind: "depot".to_string(),
            parent_appid: "228980".to_string(),
            parent_name: "Steamworks Shared".to_string(),
        },
    );
    let mut items = vec![
        SubmitItem {
            id: "228988".to_string(),
            key: key('b'),
            name: "Depot 228988".to_string(),
            kind: "depot".to_string(),
            parent_appid: None,
            parent_name: None,
        },
        SubmitItem {
            id: "111".to_string(),
            key: key('c'),
            name: "Depot 111".to_string(),
            kind: "depot".to_string(),
            parent_appid: Some("730".to_string()),
            parent_name: None,
        },
        SubmitItem {
            id: "730".to_string(),
            key: key('d'),
            name: "CS2".to_string(),
            kind: "game".to_string(),
            parent_appid: Some("999".to_string()),
            parent_name: Some("Bogus".to_string()),
        },
    ];
    let info = FakeInfo(HashMap::from([(
        730,
        json!({
            "common": {"name": "Counter-Strike 2"},
            "depots": {
                "111": {"name": "CS2 Content", "dlcappid": "222"},
                "730": {"name": "CS2"},
            }
        }),
    )]));
    let stats = enrich_submit_items_with_steam_appinfo(&mut items, &provider, &info, 120);
    assert_eq!(stats["enabled"], true);
    assert_eq!(stats["parents_checked"], 1);
    assert_eq!(stats["error_samples"], json!([]));
    assert_eq!(stats["limited"], false);
    assert_eq!(items[0].parent_appid.as_deref(), Some("228980"));
    assert_eq!(items[1].name, "CS2 Content");
    assert_eq!(items[1].kind, "dlc_depot");
    assert_eq!(items[1].parent_appid.as_deref(), Some("730"));
    assert_eq!(items[1].parent_name.as_deref(), Some("Counter-Strike 2"));
    assert_eq!(items[2].parent_appid, None);
    assert_eq!(items[2].parent_name, None);
    // The root item is transiently enriched before its parents are stripped,
    // matching the Python counter.
    assert_eq!(stats["items_enriched"], 2);
    assert_eq!(stats["errors"], 0);

    let many: Vec<SubmitItem> = (0..1_500)
        .map(|i| SubmitItem {
            id: format!("{}", 10_000 + i),
            key: key('e'),
            name: format!("Depot {}", 10_000 + i),
            kind: "depot".to_string(),
            parent_appid: Some("730".to_string()),
            parent_name: None,
        })
        .collect();
    let chunks = chunk_submit_items(&many, "6.10.1");
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].len(), MAX_ITEMS_PER_REQUEST);
    assert_eq!(chunks[1].len(), 500);
    let root_item = SubmitItem {
        id: "730".to_string(),
        key: key('a'),
        name: "CS2".to_string(),
        kind: "game".to_string(),
        parent_appid: Some("1".to_string()),
        parent_name: Some("X".to_string()),
    };
    let one = chunk_submit_items(&[root_item], "6.10.1");
    assert_eq!(one[0][0].parent_appid, None);
    assert_eq!(one[0][0].parent_name, None);
}

#[test]
fn submit_items_posts_chunks_and_tracks_state() {
    let tmp = TempDir::new("lp-submit");
    let state = tmp.path().join("contributor_state.json");
    let items: Vec<SubmitItem> = (0..3)
        .map(|i| SubmitItem {
            id: format!("{}", 100 + i),
            key: key('a'),
            name: format!("Depot {}", 100 + i),
            kind: "depot".to_string(),
            parent_appid: Some("730".to_string()),
            parent_name: Some("CS2".to_string()),
        })
        .collect();
    let http = FakeHttp::new().route(SUBMIT_URL, 200, json!({"id": "abc"}).to_string());
    let result = submit_items(&http, &items, "6.10.1", &state);
    assert_eq!(result["ok"], true);
    assert_eq!(result["accepted"], 3);
    assert_eq!(result["already_submitted"], false);
    assert_eq!(result["submission_ids"], json!(["abc"]));
    assert_eq!(result["chunks"], 1);
    let request = &http.requests()[0];
    assert_eq!(request.method, sff_core::http::HttpMethod::Post);
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "content-type" && v == "application/json")
    );
    let body: Value = serde_json::from_str(request.json.as_ref().unwrap()).unwrap();
    assert_eq!(body["tool_version"], "6.10.1");
    assert_eq!(body["type"], "tool_keys");
    assert_eq!(body["items"].as_array().unwrap().len(), 3);
    assert_eq!(body["items"][0]["id"], "100");
    assert_eq!(body["items"][0]["parent_appid"], "730");
    let stored: Value = serde_json::from_str(&fs::read_to_string(&state).unwrap()).unwrap();
    assert_eq!(stored["sent_items"].as_array().unwrap().len(), 3);

    let http_dup = FakeHttp::new().route(SUBMIT_URL, 409, json!({"duplicate": true}).to_string());
    let dup = submit_items(&http_dup, &items, "6.10.1", &tmp.path().join("state2.json"));
    assert_eq!(dup["ok"], true);
    assert_eq!(dup["accepted"], 0);
    assert_eq!(dup["already_submitted"], true);

    let http_409 = FakeHttp::new().route(SUBMIT_URL, 409, "conflict details");
    let err409 = submit_items(&http_409, &items, "6.10.1", &tmp.path().join("state3.json"));
    assert_eq!(err409["ok"], false);
    assert_eq!(err409["error"], "HTTP 409: conflict details");
    let http_400 = FakeHttp::new().route(SUBMIT_URL, 400, "bad request");
    let err400 = submit_items(&http_400, &items, "6.10.1", &tmp.path().join("state4.json"));
    assert_eq!(err400["ok"], false);
    assert_eq!(err400["error"], "HTTP 400: bad request");
    let http_500 = FakeHttp::new().route(SUBMIT_URL, 500, "");
    let err500 = submit_items(&http_500, &items, "6.10.1", &tmp.path().join("state5.json"));
    assert_eq!(err500["ok"], false);
    assert_eq!(err500["error"], "HTTP 500: ");
}

#[test]
fn contributor_state_due_reset_and_invalid_state() {
    let tmp = TempDir::new("lp-state");
    let state = tmp.path().join("nested").join("contributor_state.json");
    assert!(contributor_due(&state, 20_000.0));
    mark_contributor_run(&state, 20_000.0).unwrap();
    assert!(!contributor_due(&state, 20_001.0));
    assert!(contributor_due(&state, 20_000.0 + 3.0 * 3600.0));
    let stored: Value = serde_json::from_str(&fs::read_to_string(&state).unwrap()).unwrap();
    assert_eq!(stored["last_submit_at"], 20_000.0);
    fs::write(
        &state,
        json!({"last_submit_at": 20_000.0, "sent_items": ["1:aa"]}).to_string(),
    )
    .unwrap();
    reset_contributor_state(&state).unwrap();
    let reset: Value = serde_json::from_str(&fs::read_to_string(&state).unwrap()).unwrap();
    assert_eq!(reset["last_submit_at"], 20_000.0);
    assert!(reset.get("sent_items").is_none());
    fs::write(&state, "{broken").unwrap();
    assert!(contributor_due(&state, 50_000.0));
    let path = PathBuf::from(&state);
    assert_eq!(path.file_name().unwrap(), "contributor_state.json");
}
