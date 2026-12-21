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

//! GUI library service integration tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_gui::{LibraryService, RemoveMode};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("sff-gui-{label}-{}-{id}", std::process::id()));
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

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

fn fixture(root: &Path) {
    let steam = root.join("steam");
    write(
        &steam.join("config").join("libraryfolders.vdf"),
        &format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\" \"{}\"\n\t}}\n}}\n",
            steam.display()
        ),
    );
    fs::create_dir_all(steam.join("steamapps").join("common").join("Game A")).unwrap();
    write(
        &steam.join("steamapps").join("appmanifest_730.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"name\"\t\t\"Game A\"\n\t\"installdir\"\t\t\"Game A\"\n}\n",
    );
    write(
        &steam.join("steamapps").join("appmanifest_228980.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"228980\"\n\t\"name\"\t\t\"Steamworks Common Redistributables\"\n\t\"installdir\"\t\t\"Steamworks Shared\"\n}\n",
    );
    fs::create_dir_all(
        steam
            .join("steamapps")
            .join("common")
            .join("Steamworks Shared"),
    )
    .unwrap();
    write(
        &root.join("data/store_metadata/games_appid.json"),
        r#"{"42":"Managed Name","3576350":"Sex, Secrets & Used Tech"}"#,
    );
    write(
        &steam.join("steamapps").join("appmanifest_999.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"999\"\n\t\"name\"\t\t\"Gone\"\n\t\"installdir\"\t\t\"Gone\"\n}\n",
    );
    write(
        &steam.join("config").join("stplug-in").join("730.lua"),
        "addappid(730)\n",
    );
    write(
        &steam.join("config").join("stplug-in").join("42.lua"),
        "addappid(42)\n",
    );
    write(
        &steam.join("config").join("stplug-in").join("3576350.lua"),
        "-- MAIN APPLICATION\naddappid(3576350) -- Sex, Secrets & Used Tech\n",
    );
}

struct FakeHttp {
    body: Vec<u8>,
}

impl HttpClient for FakeHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        if request.url.contains("/730/header.jpg") {
            Ok(HttpResponse {
                status: 200,
                body: self.body.clone(),
                headers: Vec::new(),
            })
        } else {
            Err(HttpError::Request(format!(
                "unexpected url: {}",
                request.url
            )))
        }
    }
}

#[test]
fn scan_library_lists_installed_and_managed_games() {
    let tmp = TempDir::new("scan");
    fixture(tmp.path());
    let service = LibraryService::new(tmp.path().join("steam"), tmp.path().join("data"));
    let games = service.scan();
    assert_eq!(games.len(), 3, "games: {games:?}");

    let installed = games.iter().find(|game| game.app_id == 730).unwrap();
    assert_eq!(installed.name, "Game A");
    assert!(installed.installed);
    assert!(installed.path.ends_with("Game A"));
    assert!(installed.steamidra_managed);
    assert!(installed.steamidra_source.contains("stplug-in"));

    let managed = games.iter().find(|game| game.app_id == 42).unwrap();
    assert!(!managed.installed);
    assert_eq!(managed.name, "Managed Name");
    assert_eq!(managed.path, "");
    assert!(managed.steamidra_managed);

    let lua_named = games.iter().find(|game| game.app_id == 3576350).unwrap();
    assert_eq!(lua_named.name, "Sex, Secrets & Used Tech");
    assert!(!lua_named.installed);

    assert!(
        !games.iter().any(|game| game.app_id == 228980),
        "tool entry leaked"
    );
    assert!(
        !games.iter().any(|game| game.app_id == 999),
        "missing dir leaked"
    );
}

#[test]
fn cover_data_url_reads_cache_and_downloads_with_http() {
    let tmp = TempDir::new("cover");
    let service = LibraryService::new(tmp.path().join("steam"), tmp.path().join("data"));
    let cache_dir = sff_core::image_cache::cache_dir_for_base(tmp.path().join("data").as_path());
    fs::write(cache_dir.join("570.jpg"), b"cached-jpeg").unwrap();

    let cached = service.cover_data_url("570", None, false, 100.0).unwrap();
    assert_eq!(cached, "data:image/jpeg;base64,Y2FjaGVkLWpwZWc=");

    assert!(
        service.cover_data_url("730", None, false, 100.0).is_none(),
        "missing cover must not download when disabled"
    );
    let http = FakeHttp {
        body: b"fresh-jpeg".to_vec(),
    };
    let fresh = service
        .cover_data_url("730", Some(&http), true, 100.0)
        .unwrap();
    assert_eq!(fresh, "data:image/jpeg;base64,ZnJlc2gtanBlZw==");
    assert!(cache_dir.join("730.jpg").exists());
}

#[test]
fn remove_game_full_cleans_metadata_and_folder() {
    let tmp = TempDir::new("remove");
    fixture(tmp.path());
    let steam = tmp.path().join("steam");
    let game_dir = steam.join("steamapps").join("common").join("Game A");
    let service = LibraryService::new(&steam, tmp.path().join("data"));

    assert!(
        service
            .remove_game("invalid", "", RemoveMode::LuaOnly)
            .is_err()
    );
    let report = service
        .remove_game("730", game_dir.to_string_lossy().as_ref(), RemoveMode::Full)
        .unwrap();
    assert!(report.ok);
    assert!(
        !steam
            .join("config")
            .join("stplug-in")
            .join("730.lua")
            .exists()
    );
    assert!(!steam.join("steamapps").join("appmanifest_730.acf").exists());
    assert!(!game_dir.exists());
    assert!(service.scan().iter().all(|game| game.app_id != 730));
}

#[test]
fn remove_game_full_cleans_slssteam_config_staging_and_keeps_saved_lua() {
    let tmp = TempDir::new("remove-full-extras");
    fixture(tmp.path());
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let game_dir = steam.join("steamapps").join("common").join("Game A");
    write(
        &data.join("saved_lua").join("730.lua"),
        "addappid(730)\naddappid(733, 1, \"KEY\")\nsetManifestid(733, \"888\")\n",
    );
    write(
        &data.join("manifests").join("733_888.678.manifest"),
        "staged",
    );
    write(&data.join("manifests").join("999_1.manifest"), "keep");
    write(&steam.join("depotcache").join("733_999.manifest"), "cached");
    write(
        &steam
            .join("config")
            .join("depotcache")
            .join("733_999.manifest"),
        "cached",
    );
    let config_path = tmp.path().join("SLSsteam").join("config.yaml");
    let original = "AdditionalApps:\n  - 730   # Game A\n  - 42\nFakeOffline:\nManifestIds:\n  730: 1\n  733: 999\n  42: 5\nTail:\n";
    write(&config_path, original);
    let service = LibraryService::new(&steam, data.clone());
    let result = service
        .remove_game_with_config(
            "730",
            game_dir.to_string_lossy().as_ref(),
            RemoveMode::Full,
            Some(&config_path),
        )
        .unwrap();
    assert!(result.ok);
    assert!(!game_dir.exists());
    assert!(
        data.join("saved_lua").join("730.lua").exists(),
        "full delete keeps saved Lua for reinstall"
    );
    assert!(!data.join("manifests").join("733_888.678.manifest").exists());
    assert!(data.join("manifests").join("999_1.manifest").exists());
    assert!(!steam.join("depotcache").join("733_999.manifest").exists());
    assert!(
        !steam
            .join("config")
            .join("depotcache")
            .join("733_999.manifest")
            .exists()
    );
    let updated = fs::read_to_string(&config_path).unwrap();
    assert!(!updated.contains("- 730"), "{updated}");
    assert!(updated.contains("- 42"), "{updated}");
    assert!(!updated.contains("730: 1"), "{updated}");
    assert!(!updated.contains("733: 999"), "{updated}");
    assert!(updated.contains("42: 5"), "{updated}");
}

#[test]
fn remove_game_lua_only_removes_saved_lua_without_touching_slssteam_config() {
    let tmp = TempDir::new("remove-lua-extras");
    fixture(tmp.path());
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let saved_lua = data.join("saved_lua").join("730.lua");
    write(&saved_lua, "addappid(730)\naddappid(733, 1, \"KEY\")\n");
    let config_path = tmp.path().join("SLSsteam").join("config.yaml");
    let original = "AdditionalApps:\n  - 730   # Game A\nManifestIds:\n  733: 999\n";
    write(&config_path, original);
    let service = LibraryService::new(&steam, data);
    let result = service
        .remove_game_with_config("730", "", RemoveMode::LuaOnly, Some(&config_path))
        .unwrap();
    assert!(result.ok);
    assert!(!saved_lua.exists());
    assert!(
        !steam
            .join("config")
            .join("stplug-in")
            .join("730.lua")
            .exists()
    );
    assert!(steam.join("steamapps").join("appmanifest_730.acf").exists());
    assert_eq!(fs::read_to_string(&config_path).unwrap(), original);
}

struct HashedHttp;

impl HttpClient for HashedHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        if request.url.contains("/730/header.jpg") {
            return Ok(HttpResponse {
                status: 404,
                body: Vec::new(),
                headers: Vec::new(),
            });
        }
        if request
            .url
            .contains("store.steampowered.com/api/appdetails?appids=3576350")
        {
            return Ok(HttpResponse {
                status: 200,
                body: br#"{"3576350":{"success":true,"data":{"name":"Hashed Game","header_image":"https://shared.example/store_item_assets/steam/apps/3576350/hash/header.jpg?t=1"}}}"#.to_vec(),
                headers: Vec::new(),
            });
        }
        if request.url.starts_with(
            "https://shared.example/store_item_assets/steam/apps/3576350/hash/header.jpg",
        ) {
            return Ok(HttpResponse {
                status: 200,
                body: b"hashed-cover".to_vec(),
                headers: Vec::new(),
            });
        }
        Err(HttpError::Request(format!(
            "unexpected url: {}",
            request.url
        )))
    }
}

#[test]
fn cover_data_url_falls_back_to_resolved_header_asset() {
    let tmp = TempDir::new("cover-hashed");
    let service = LibraryService::new(tmp.path().join("steam"), tmp.path().join("data"));
    let cached = service
        .cover_data_url("3576350", Some(&HashedHttp), true, 10.0)
        .unwrap();
    assert_eq!(cached, "data:image/jpeg;base64,aGFzaGVkLWNvdmVy");
    let cache_dir = sff_core::image_cache::cache_dir_for_base(tmp.path().join("data").as_path());
    assert!(cache_dir.join("3576350.jpg").exists());
}

struct OfficialHttp;

impl HttpClient for OfficialHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        if request
            .url
            .starts_with("https://api.steampowered.com/IStoreBrowseService/GetItems/v1/")
        {
            return Ok(HttpResponse {
                status: 200,
                body: br#"{"response":{"store_items":[
                    {"appid":730,"name":"Official 730","assets":{"asset_url_format":"steam/apps/730/${FILENAME}","header":"730.jpg"}},
                    {"appid":42,"name":"Official 42","assets":{"asset_url_format":"steam/apps/42/${FILENAME}","header":"42.jpg"}},
                    {"appid":3576350,"name":"Drunken Goddess Reflux","assets":{"asset_url_format":"steam/apps/3576350/${FILENAME}","header":"3576350.jpg"}}
                ]}}"#.to_vec(),
                headers: Vec::new(),
            });
        }
        Err(HttpError::Request(format!(
            "unexpected url: {}",
            request.url
        )))
    }
}

#[test]
fn library_service_applies_and_caches_official_store_names() {
    let tmp = TempDir::new("official-names");
    fixture(tmp.path());
    let service = LibraryService::new(tmp.path().join("steam"), tmp.path().join("data"));
    let mut games = service.scan();
    let changed = service.apply_official_names(&mut games, &OfficialHttp);
    assert_eq!(changed, 3);
    let name = |id: u64| {
        games
            .iter()
            .find(|game| game.app_id == id)
            .map(|game| game.name.as_str())
            .unwrap()
    };
    assert_eq!(name(730), "Official 730");
    assert_eq!(name(42), "Official 42");
    assert_eq!(name(3576350), "Drunken Goddess Reflux");
    assert!(tmp.path().join("data/official_store_items.json").exists());

    let rescanned = service.scan();
    assert!(
        rescanned
            .iter()
            .any(|game| game.app_id == 3576350 && game.name == "Drunken Goddess Reflux")
    );
}
