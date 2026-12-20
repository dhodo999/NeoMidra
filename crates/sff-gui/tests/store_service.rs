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

//! GUI store browsing service tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;
use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_core::steam_store::{app_details_url, store_items_url, store_search_url};
use sff_core::store_browser::BASE_URL;
use sff_core::store_metadata::{DLC_JSON_URLS, GAMES_JSON_URL, NAME_JSON_URLS};
use sff_gui::{StoreRequest, StoreService};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("sff-gui-store-{label}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

struct FakeHttp {
    routes: HashMap<String, (u16, String)>,
    requests: Mutex<Vec<String>>,
}

impl FakeHttp {
    fn new() -> FakeHttp {
        FakeHttp {
            routes: HashMap::new(),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn route(mut self, url: &str, status: u16, body: impl Into<String>) -> FakeHttp {
        self.routes.insert(url.to_string(), (status, body.into()));
        self
    }
}

impl HttpClient for FakeHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        self.requests.lock().unwrap().push(request.url.clone());
        match self.routes.get(&request.url) {
            Some((status, body)) => Ok(HttpResponse {
                status: *status,
                headers: Vec::new(),
                body: body.clone().into_bytes(),
            }),
            None => Err(HttpError::Request(format!("offline: {}", request.url))),
        }
    }
}

fn seed_metadata(data: &Path) {
    let dir = data.join("store_metadata");
    write(
        &dir.join("games.json"),
        json!({
            "10": {"name": "Grand Theft Auto: San Andreas", "type": "game",
                   "drm": false, "tags": ["Action", "Open World"], "nsfw": false,
                   "header_image": "https://img/10.jpg",
                   "last_modified": 1700000000},
            "20": {"name": "Grand Theft Auto V", "type": "game",
                   "drm": true, "tags": ["Action"], "nsfw": false,
                   "header_image": "https://img/20.jpg",
                   "last_modified": 1700000500},
            "30": {"name": "Half-Life: Alyx", "type": "game", "drm": false,
                   "tags": ["Shooter"], "nsfw": false, "header_image": "",
                   "updated_date": "2021-06-01T12:30:00Z"},
            "60": {"name": "Adult Game", "type": "game", "tags": ["RPG"], "nsfw": true,
                   "last_modified": 1690000000},
            "70": {"name": "Music Maker", "type": "music", "tags": ["RPG"]}
        })
        .to_string()
        .as_bytes(),
    );
}

#[test]
fn store_service_browses_search_filters_and_resolves_numeric_ids() {
    let tmp = TempDir::new("local");
    let data = tmp.path().join("data");
    seed_metadata(&data);
    let service = StoreService::new(&data, tmp.path().join("root"));

    let status = service.status();
    assert_eq!(status.games, 5);
    assert!(status.has_fallback_data);
    assert!(!status.has_hubcap);

    let page = service
        .browse(
            &StoreRequest {
                sort_by: "name_asc".to_string(),
                per_page: 2,
                block_nsfw: true,
                ..StoreRequest::default()
            },
            &FakeHttp::new(),
            1000,
            &|_| {},
        )
        .unwrap();
    assert!(page.has_fallback_data);
    assert_eq!(page.total, 3);
    assert_eq!(page.games.len(), 2);
    assert_eq!(page.games[0].name, "Grand Theft Auto V");
    assert_eq!(page.games[1].name, "Grand Theft Auto: San Andreas");
    assert!(page.games.iter().all(|game| !game.nsfw));

    let unfiltered = service
        .browse(
            &StoreRequest {
                sort_by: "name_asc".to_string(),
                per_page: 10,
                block_nsfw: false,
                ..StoreRequest::default()
            },
            &FakeHttp::new(),
            1000,
            &|_| {},
        )
        .unwrap();
    assert_eq!(unfiltered.total, 4);
    assert!(
        unfiltered
            .games
            .iter()
            .any(|game| game.name == "Adult Game")
    );

    let search = service
        .browse(
            &StoreRequest {
                query: "grand theft".to_string(),
                per_page: 10,
                block_nsfw: true,
                ..StoreRequest::default()
            },
            &FakeHttp::new(),
            1000,
            &|_| {},
        )
        .unwrap();
    assert_eq!(search.total, 2);
    assert!(search.games.iter().all(|game| game.source == "games_json"));
    assert_eq!(search.games[0].app_id, 10);

    let substring = service
        .browse(
            &StoreRequest {
                query: "aly".to_string(),
                per_page: 10,
                block_nsfw: true,
                ..StoreRequest::default()
            },
            &FakeHttp::new(),
            1000,
            &|_| {},
        )
        .unwrap();
    assert_eq!(substring.total, 1);
    assert_eq!(substring.games[0].app_id, 30);

    let store_url = app_details_url(999);
    let http = FakeHttp::new().route(
        &store_url,
        200,
        json!({"999": {"success": true, "data": {"name": "Live Store Game"}}}).to_string(),
    );
    let live = service
        .browse(
            &StoreRequest {
                query: "999".to_string(),
                per_page: 10,
                block_nsfw: true,
                ..StoreRequest::default()
            },
            &http,
            1000,
            &|_| {},
        )
        .unwrap();
    assert_eq!(live.total, 1);
    assert_eq!(live.games[0].name, "Live Store Game");
    assert_eq!(live.games[0].source, "steam_store");
    assert!(live.games[0].image_url.contains("/999/"));
}

#[test]
fn store_service_connects_hubcap_and_falls_back_when_catalog_is_empty() {
    let tmp = TempDir::new("hubcap");
    let data = tmp.path().join("data");
    let service = StoreService::new(&data, tmp.path().join("root"));
    let stats_url = format!("{BASE_URL}/user/stats");
    let library_url = format!("{BASE_URL}/library?limit=20&offset=0&sort_by=updated");
    let http = FakeHttp::new().route(&stats_url, 200, "{}").route(
        &library_url,
        200,
        json!({
            "games": [
                {"game_id": 730, "game_name": "Counter-Strike 2",
                 "manifest_available": true, "platforms": ["windows", "linux"],
                 "manifest_size": 12345, "uploaded_date": "2026-01-01"}
            ],
            "total_count": 1
        })
        .to_string(),
    );

    let invalid = FakeHttp::new().route(&stats_url, 401, "{}");
    let err = service
        .connect_hubcap("bad-key", &invalid, &|_| {})
        .unwrap_err();
    assert!(err.contains("rejected"), "err: {err}");
    assert!(!service.status().has_hubcap);

    let connected = service
        .connect_hubcap("smm_test_key", &http, &|_| {})
        .unwrap();
    assert!(connected.has_hubcap);
    assert_eq!(
        service
            .settings_service()
            .get_value("morrenus_key")
            .unwrap(),
        "smm_test_key"
    );

    let page = service
        .browse(
            &StoreRequest {
                per_page: 20,
                block_nsfw: true,
                ..StoreRequest::default()
            },
            &http,
            1000,
            &|_| {},
        )
        .unwrap();
    assert!(!page.has_fallback_data);
    assert!(page.has_hubcap);
    assert_eq!(page.total, 1);
    assert_eq!(page.games[0].app_id, 730);
    assert_eq!(page.games[0].name, "Counter-Strike 2");
    assert_eq!(page.games[0].source, "hubcap");

    let disconnected = service.disconnect_hubcap().unwrap();
    assert!(!disconnected.has_hubcap);
    let empty = service
        .browse(&StoreRequest::default(), &http, 1000, &|_| {})
        .unwrap();
    assert!(empty.games.is_empty());
    assert!(!empty.has_hubcap);

    let reconnected = service
        .connect_hubcap("smm_test_key", &http, &|_| {})
        .unwrap();
    assert!(reconnected.has_hubcap);
}

#[test]
fn store_service_filters_categories_by_tag() {
    let tmp = TempDir::new("tags");
    let data = tmp.path().join("data");
    seed_metadata(&data);
    let service = StoreService::new(&data, tmp.path().join("root"));

    let action = service
        .browse(
            &StoreRequest {
                tag: "Action".to_string(),
                sort_by: "oldest".to_string(),
                per_page: 10,
                block_nsfw: true,
                ..StoreRequest::default()
            },
            &FakeHttp::new(),
            1000,
            &|_| {},
        )
        .unwrap();
    assert_eq!(action.total, 2);
    assert!(action.has_fallback_data);
    let names: Vec<&str> = action.games.iter().map(|game| game.name.as_str()).collect();
    assert!(names.contains(&"Grand Theft Auto V"));
    assert!(names.contains(&"Grand Theft Auto: San Andreas"));
    assert!(
        action
            .games
            .iter()
            .all(|game| game.tags.iter().any(|tag| tag == "Action"))
    );
    let action_ids: Vec<i64> = action.games.iter().map(|game| game.app_id).collect();
    assert_eq!(action_ids, vec![10, 20]);

    let action_desc = service
        .browse(
            &StoreRequest {
                tag: "Action".to_string(),
                sort_by: "newest".to_string(),
                per_page: 10,
                block_nsfw: true,
                ..StoreRequest::default()
            },
            &FakeHttp::new(),
            1000,
            &|_| {},
        )
        .unwrap();
    let desc_ids: Vec<i64> = action_desc.games.iter().map(|game| game.app_id).collect();
    assert_eq!(desc_ids, vec![20, 10]);

    let shooter = service
        .browse(
            &StoreRequest {
                tag: "shooter".to_string(),
                per_page: 10,
                block_nsfw: true,
                ..StoreRequest::default()
            },
            &FakeHttp::new(),
            1000,
            &|_| {},
        )
        .unwrap();
    assert_eq!(shooter.total, 1);
    assert_eq!(shooter.games[0].app_id, 30);

    let rpg = service
        .browse(
            &StoreRequest {
                tag: "RPG".to_string(),
                per_page: 10,
                block_nsfw: true,
                ..StoreRequest::default()
            },
            &FakeHttp::new(),
            1000,
            &|_| {},
        )
        .unwrap();
    assert_eq!(rpg.total, 0);
    assert!(rpg.games.is_empty());

    let nsfw_rpg = service
        .browse(
            &StoreRequest {
                tag: "RPG".to_string(),
                per_page: 10,
                block_nsfw: false,
                ..StoreRequest::default()
            },
            &FakeHttp::new(),
            1000,
            &|_| {},
        )
        .unwrap();
    assert_eq!(nsfw_rpg.total, 1);
    assert_eq!(nsfw_rpg.games[0].name, "Adult Game");
}

#[test]
fn store_service_auto_loads_catalog_when_cache_is_missing() {
    let tmp = TempDir::new("autoload");
    let data = tmp.path().join("data");
    let service = StoreService::new(&data, tmp.path().join("root"));
    let games_body = json!({
        "730": {"name": "Counter-Strike 2", "type": "game", "drm": false,
                "tags": ["Action", "Shooter"], "nsfw": false,
                "header_image": "https://img/730.jpg",
                "last_modified": 1700000000}
    })
    .to_string();
    let mut http = FakeHttp::new().route(GAMES_JSON_URL, 200, games_body);
    for (file, url) in NAME_JSON_URLS {
        let body = match file {
            "games_appid.json" => json!({"730": "Counter-Strike 2"}).to_string(),
            _ => json!({"900": "Some Software"}).to_string(),
        };
        http = http.route(url, 200, body);
    }
    for (_, url) in DLC_JSON_URLS {
        http = http.route(url, 200, json!({"100": "DLC Name"}).to_string());
    }

    let page = service
        .browse(&StoreRequest::default(), &http, 1000, &|_| {})
        .unwrap();
    assert!(page.has_fallback_data);
    assert_eq!(page.total, 1);
    assert_eq!(page.games[0].name, "Counter-Strike 2");
    assert!(data.join("store_metadata/games.json").exists());
    assert_eq!(service.status().games, 1);
}

#[test]
fn store_service_resolves_and_caches_store_cover() {
    let tmp = TempDir::new("cover");
    let data = tmp.path().join("data");
    let service = StoreService::new(&data, tmp.path().join("root"));
    let header = "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/4150720/hash/header.jpg";
    let http = FakeHttp::new().route(
        &app_details_url(4150720),
        200,
        json!({"4150720": {"success": true, "data": {
            "name": "Drunken Goddess Reflux", "header_image": header}}})
        .to_string(),
    );

    assert_eq!(service.cover_url(4150720, &http), header);
    assert_eq!(service.cover_url(4150720, &http), header);
    assert_eq!(http.requests.lock().unwrap().len(), 1);

    let missing = FakeHttp::new();
    assert_eq!(service.cover_url(999, &missing), "");
    assert_eq!(missing.requests.lock().unwrap().len(), 1);
    assert_eq!(service.cover_url(0, &missing), "");
    assert_eq!(missing.requests.lock().unwrap().len(), 1);
}

#[test]
fn store_service_refreshes_metadata_into_cache() {
    let tmp = TempDir::new("refresh");
    let data = tmp.path().join("data");
    let service = StoreService::new(&data, tmp.path().join("root"));
    let games_body = json!({
        "730": {"name": "Refreshed Game", "type": "game", "drm": false,
                "tags": ["Shooter"], "nsfw": false, "header_image": "https://img/730.jpg"}
    })
    .to_string();
    let mut http = FakeHttp::new().route(GAMES_JSON_URL, 200, games_body);
    for (file, url) in NAME_JSON_URLS {
        let body = match file {
            "games_appid.json" => json!({"730": "Refreshed Game"}).to_string(),
            _ => json!({"900": "Some Software"}).to_string(),
        };
        http = http.route(url, 200, body);
    }
    for (file, url) in DLC_JSON_URLS {
        let _ = file;
        http = http.route(url, 200, json!({"100": "DLC Name"}).to_string());
    }
    let logs = Mutex::new(Vec::new());
    let log = |line: &str| logs.lock().unwrap().push(line.to_string());
    let status = service.refresh_metadata(&http, 1000, &log);
    assert_eq!(status.games, 1);
    assert_eq!(status.names, 2);
    assert_eq!(status.dlc_names, 1);
    assert!(status.has_fallback_data);
    assert!(data.join("store_metadata/games.json").exists());
    let logs = logs.lock().unwrap().clone();
    assert!(
        logs.iter()
            .any(|line| line.contains("Store metadata refreshed"))
    );
}

#[test]
fn store_service_uses_official_names_for_browse_and_search() {
    let tmp = TempDir::new("official-names");
    let data = tmp.path().join("data");
    write(
        &data.join("store_metadata").join("games.json"),
        json!({
            "4150720": {
                "name": "PUKEY GODDESS SHOT TRICK",
                "type": "game",
                "drm": false,
                "tags": ["Action"],
                "nsfw": false,
                "header_image": "https://img/old.jpg",
                "last_modified": 1700000000
            }
        })
        .to_string()
        .as_bytes(),
    );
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
                "tiny_image": "https://img/official.jpg"
            }]})
            .to_string(),
        );
    let service = StoreService::new(&data, tmp.path().join("root"));
    let search = service
        .browse(
            &StoreRequest {
                query: "Drunken Goddess Reflux".to_string(),
                per_page: 10,
                ..StoreRequest::default()
            },
            &http,
            1000,
            &|_| {},
        )
        .unwrap();
    assert_eq!(search.total, 1);
    assert_eq!(search.games[0].app_id, 4150720);
    assert_eq!(search.games[0].name, "Drunken Goddess Reflux");
    assert_eq!(search.games[0].source, "steam_store");

    let browse = service
        .browse(
            &StoreRequest {
                per_page: 10,
                ..StoreRequest::default()
            },
            &http,
            1000,
            &|_| {},
        )
        .unwrap();
    assert_eq!(browse.games[0].name, "Drunken Goddess Reflux");
    assert!(browse.games[0].image_url.contains("4150720"));
    assert!(data.join("official_store_items.json").exists());

    let offline = service
        .browse(
            &StoreRequest {
                query: "PUKEY".to_string(),
                per_page: 10,
                ..StoreRequest::default()
            },
            &FakeHttp::new(),
            1000,
            &|_| {},
        )
        .unwrap();
    assert_eq!(offline.games[0].name, "Drunken Goddess Reflux");
}
