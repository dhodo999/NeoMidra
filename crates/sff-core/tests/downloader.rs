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

//! Offline tests for the manifest downloader (port of
//! `sff/manifest/downloader.py`) driven through [`FakeHttp`].

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::thread;
use std::time::Duration;

use common::{FakeHttp, TempDir, zip_bytes};
use serde_json::{Value, json};
use sff_core::downloader::{DownloadItem, ManifestDownloader};
use sff_core::resolve::AppInfoProvider;

const LUASTOOLS: &str = "https://manifest.luastools.xyz/m/731/111";
const HC_GENERATE: &str =
    "https://hubcapmanifest.com/api/v1/generate/manifest?depot_id=731&manifest_id=111";
const GH1: &str =
    "https://raw.githubusercontent.com/qwe213312/k25FCdfEOoEJ42S6/main/731_111.manifest";
const GH2: &str =
    "https://raw.githubusercontent.com/mejikuhibiniu1/k25FCdfEOoEJ42S6/main/731_111.manifest";
const GH3: &str = "https://raw.githubusercontent.com/Sainan/k25FCdfEOoEJ42S6/main/731_111.manifest";
const MH: &str =
    "https://api.manifesthub2.filegear-sg.me/manifest?apikey=MHKEY&depotid=731&manifestid=111";

fn magic(rest: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0xD0, 0x17, 0xF6, 0x71];
    bytes.extend_from_slice(rest);
    bytes
}

struct EmptyProvider;

impl AppInfoProvider for EmptyProvider {
    fn apps_info(&self, _app_ids: &[u64]) -> HashMap<u64, Value> {
        HashMap::new()
    }

    fn app_info(&self, _app_id: u64) -> Option<Value> {
        None
    }
}

#[test]
fn search_dirs_dedups_staging_matching_the_depotcache() {
    let tmp = TempDir::new("dl-search");
    let steam = tmp.path().join("steam");
    let fake = FakeHttp::new();
    let depotcache = steam.join("depotcache");
    let dl = ManifestDownloader {
        client: &fake,
        steam_path: &steam,
        staging_dir: Some(&depotcache),
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: false,
    };
    assert_eq!(
        dl.search_dirs(),
        vec![depotcache, steam.join("config").join("depotcache")]
    );

    let staging = tmp.path().join("staging");
    let dl = ManifestDownloader {
        client: &fake,
        steam_path: &steam,
        staging_dir: Some(&staging),
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: false,
    };
    assert_eq!(dl.search_dirs().len(), 3);
    assert_eq!(dl.search_dirs()[0], staging);
}

#[test]
fn find_exact_and_latest_local_manifest_pick_newest() {
    let tmp = TempDir::new("dl-find");
    let steam = tmp.path().join("steam");
    let staging = tmp.path().join("staging");
    fs::create_dir_all(&staging).unwrap();
    fs::create_dir_all(steam.join("depotcache")).unwrap();
    fs::write(staging.join("731_111.manifest"), magic(b"1")).unwrap();
    fs::write(staging.join("731_abc.manifest"), magic(b"x")).unwrap();
    thread::sleep(Duration::from_millis(20));
    fs::write(
        steam.join("depotcache").join("731_222.manifest"),
        magic(b"2"),
    )
    .unwrap();
    let fake = FakeHttp::new();
    let dl = ManifestDownloader {
        client: &fake,
        steam_path: &steam,
        staging_dir: Some(&staging),
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: false,
    };
    assert_eq!(
        dl.find_exact_local_manifest("731", "111").unwrap(),
        staging.join("731_111.manifest")
    );
    assert!(dl.find_exact_local_manifest("731", "999").is_none());
    let (latest, path) = dl.find_latest_local_manifest_id("731").unwrap();
    assert_eq!(latest, "222");
    assert_eq!(path, steam.join("depotcache").join("731_222.manifest"));
    assert!(dl.find_latest_local_manifest_id("999").is_none());
}

#[test]
fn preseed_copies_manifests_into_depotcache_and_config() {
    let tmp = TempDir::new("dl-preseed");
    let steam = tmp.path().join("steam");
    let staging = tmp.path().join("staging");
    fs::create_dir_all(&staging).unwrap();
    fs::write(staging.join("731_111.manifest"), magic(b"seed")).unwrap();
    let fake = FakeHttp::new();
    let dl = ManifestDownloader {
        client: &fake,
        steam_path: &steam,
        staging_dir: Some(&staging),
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: false,
    };
    let map = BTreeMap::from([("731".to_string(), "111".to_string())]);
    assert_eq!(dl.preseed_depotcache(&map), 1);
    assert_eq!(
        fs::read(steam.join("depotcache").join("731_111.manifest")).unwrap(),
        magic(b"seed")
    );
    assert_eq!(
        fs::read(
            steam
                .join("config")
                .join("depotcache")
                .join("731_111.manifest")
        )
        .unwrap(),
        magic(b"seed")
    );
    assert_eq!(dl.preseed_depotcache(&BTreeMap::new()), 0);
}

#[test]
fn cleanup_removes_only_stale_same_depot_manifests() {
    let tmp = TempDir::new("dl-cleanup");
    let steam = tmp.path().join("steam");
    let cache = steam.join("depotcache");
    let config_cache = steam.join("config").join("depotcache");
    fs::create_dir_all(&cache).unwrap();
    fs::create_dir_all(&config_cache).unwrap();
    fs::write(cache.join("731_old.manifest"), b"old").unwrap();
    fs::write(cache.join("731_111.manifest"), b"keep").unwrap();
    fs::write(cache.join("732_111.manifest"), b"other").unwrap();
    fs::write(config_cache.join("731_old2.manifest"), b"old").unwrap();
    let fake = FakeHttp::new();
    let dl = ManifestDownloader {
        client: &fake,
        steam_path: &steam,
        staging_dir: None,
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: false,
    };
    let map = BTreeMap::from([("731".to_string(), "111".to_string())]);
    assert_eq!(dl.cleanup_live_stale_manifests(&map), 2);
    assert!(cache.join("731_111.manifest").exists());
    assert!(cache.join("732_111.manifest").exists());
    assert!(!cache.join("731_old.manifest").exists());
    assert!(!config_cache.join("731_old2.manifest").exists());
}

#[test]
fn write_manifest_accepts_raw_and_zip_and_rejects_non_magic() {
    let tmp = TempDir::new("dl-write");
    let steam = tmp.path().join("steam");
    let fake = FakeHttp::new();
    let dl = ManifestDownloader {
        client: &fake,
        steam_path: &steam,
        staging_dir: None,
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: false,
    };
    let written = dl
        .write_manifest_to_depotcache(&magic(b"raw"), "731", "111", false, "")
        .unwrap();
    assert_eq!(written, steam.join("depotcache").join("731_111.manifest"));
    assert_eq!(fs::read(&written).unwrap(), magic(b"raw"));
    assert!(
        steam
            .join("config")
            .join("depotcache")
            .join("731_111.manifest")
            .exists()
    );

    let zipped = zip_bytes(&[("731_222.manifest", &magic(b"zip"))]);
    let written = dl
        .write_manifest_to_depotcache(&zipped, "731", "222", false, "")
        .unwrap();
    assert_eq!(fs::read(&written).unwrap(), magic(b"zip"));

    assert!(
        dl.write_manifest_to_depotcache(b"<html>oops</html>", "731", "333", false, "")
            .is_none()
    );
    assert!(!steam.join("depotcache").join("731_333.manifest").exists());
}

#[test]
fn download_single_manifest_prefers_luastools() {
    let tmp = TempDir::new("dl-luastools");
    let fake = FakeHttp::new().route(LUASTOOLS, 200, magic(b"lt").to_vec());
    let dl = ManifestDownloader {
        client: &fake,
        steam_path: tmp.path(),
        staging_dir: None,
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: false,
    };
    assert_eq!(
        dl.download_single_manifest("731", "111"),
        Some(magic(b"lt"))
    );
    assert_eq!(fake.request_count(), 1);
    assert_eq!(fake.requests()[0].timeout_ms, Some(30_000));
}

#[test]
fn download_single_manifest_free_ladder_is_github_then_manifesthub() {
    let tmp = TempDir::new("dl-free");
    let fake = FakeHttp::new()
        .route(LUASTOOLS, 404, Vec::new())
        .route(GH1, 404, Vec::new())
        .route(GH2, 200, magic(b"gh2").to_vec())
        .route(GH3, 200, magic(b"gh3").to_vec());
    let dl = ManifestDownloader {
        client: &fake,
        steam_path: tmp.path(),
        staging_dir: None,
        hubcap_key: None,
        manifesthub_key: Some("MHKEY"),
        use_hubcap: false,
    };
    assert_eq!(
        dl.download_single_manifest("731", "111"),
        Some(magic(b"gh2"))
    );
    assert_eq!(
        fake.requests()
            .iter()
            .map(|r| r.url.as_str())
            .collect::<Vec<_>>(),
        vec![LUASTOOLS, GH1, GH2]
    );

    let fallback = FakeHttp::new()
        .route(LUASTOOLS, 404, Vec::new())
        .route(GH1, 404, Vec::new())
        .route(GH2, 404, Vec::new())
        .route(GH3, 404, Vec::new())
        .route(MH, 200, magic(b"mh").to_vec());
    let dl = ManifestDownloader {
        client: &fallback,
        steam_path: tmp.path(),
        staging_dir: None,
        hubcap_key: None,
        manifesthub_key: Some("MHKEY"),
        use_hubcap: false,
    };
    assert_eq!(
        dl.download_single_manifest("731", "111"),
        Some(magic(b"mh"))
    );
    assert_eq!(fallback.request_count(), 5);

    let no_key = FakeHttp::new()
        .route(LUASTOOLS, 404, Vec::new())
        .route(GH1, 404, Vec::new())
        .route(GH2, 404, Vec::new())
        .route(GH3, 404, Vec::new());
    let dl = ManifestDownloader {
        client: &no_key,
        steam_path: tmp.path(),
        staging_dir: None,
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: false,
    };
    assert!(dl.download_single_manifest("731", "111").is_none());
    assert_eq!(no_key.request_count(), 4);
}

#[test]
fn download_single_manifest_hubcap_ladder_runs_hubcap_before_github() {
    let tmp = TempDir::new("dl-hubcap");
    let fake = FakeHttp::new().route(LUASTOOLS, 404, Vec::new()).route(
        HC_GENERATE,
        200,
        magic(b"hc").to_vec(),
    );
    let dl = ManifestDownloader {
        client: &fake,
        steam_path: tmp.path(),
        staging_dir: None,
        hubcap_key: Some("SMMKEY"),
        manifesthub_key: None,
        use_hubcap: true,
    };
    assert_eq!(
        dl.download_single_manifest("731", "111"),
        Some(magic(b"hc"))
    );
    let request = &fake.requests()[1];
    assert_eq!(
        request.headers,
        vec![("Authorization".to_string(), "Bearer SMMKEY".to_string())]
    );
    assert_eq!(request.timeout_ms, Some(60_000));

    let without_key =
        FakeHttp::new()
            .route(LUASTOOLS, 404, Vec::new())
            .route(GH1, 200, magic(b"gh1").to_vec());
    let dl = ManifestDownloader {
        client: &without_key,
        steam_path: tmp.path(),
        staging_dir: None,
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: true,
    };
    assert_eq!(
        dl.download_single_manifest("731", "111"),
        Some(magic(b"gh1"))
    );
    assert_eq!(
        without_key
            .requests()
            .iter()
            .map(|r| r.url.as_str())
            .collect::<Vec<_>>(),
        vec![LUASTOOLS, GH1]
    );
}

#[test]
fn download_manifests_prefers_local_copies_then_fetches() {
    let tmp = TempDir::new("dl-batch");
    let steam = tmp.path().join("steam");
    let staging = tmp.path().join("staging");
    fs::create_dir_all(&staging).unwrap();
    fs::write(staging.join("731_111.manifest"), magic(b"local")).unwrap();
    let url_732 = "https://manifest.luastools.xyz/m/732/222";
    let fake = FakeHttp::new().route(url_732, 200, magic(b"remote").to_vec());
    let dl = ManifestDownloader {
        client: &fake,
        steam_path: &steam,
        staging_dir: Some(&staging),
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: false,
    };
    let items = vec![
        DownloadItem {
            depot_id: "731".to_string(),
            manifest_id: "111".to_string(),
            dec_key: String::new(),
        },
        DownloadItem {
            depot_id: "732".to_string(),
            manifest_id: "222".to_string(),
            dec_key: String::new(),
        },
    ];
    let paths = dl.download_manifests(&items, false);
    assert_eq!(
        paths,
        vec![
            steam.join("depotcache").join("731_111.manifest"),
            steam.join("depotcache").join("732_222.manifest")
        ]
    );
    assert_eq!(
        fs::read(steam.join("depotcache").join("731_111.manifest")).unwrap(),
        magic(b"local")
    );
    assert_eq!(
        fs::read(steam.join("depotcache").join("732_222.manifest")).unwrap(),
        magic(b"remote")
    );
    assert_eq!(fake.request_count(), 1);
}

#[test]
fn manifest_ids_honour_pins_keys_appinfo_and_local_fallback() {
    let tmp = TempDir::new("dl-ids");
    let steam = tmp.path().join("steam");
    let staging = tmp.path().join("staging");
    fs::create_dir_all(&staging).unwrap();
    fs::write(staging.join("733_777.manifest"), magic(b"local")).unwrap();
    let fake = FakeHttp::new();
    let dl = ManifestDownloader {
        client: &fake,
        steam_path: &steam,
        staging_dir: Some(&staging),
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: false,
    };
    let main = json!({
        "depots": { "731": { "manifests": { "public": { "gid": "900" } } } }
    });
    let depots = vec![
        ("731".to_string(), "key1".to_string()),
        ("732".to_string(), String::new()),
        ("733".to_string(), "key4".to_string()),
        ("734".to_string(), "key5".to_string()),
    ];
    let pins = BTreeMap::from([("734".to_string(), "555".to_string())]);
    let provider = EmptyProvider;
    let ids = dl.get_manifest_ids(730, &depots, &main, &provider, &pins, true, true);
    assert_eq!(
        ids,
        BTreeMap::from([
            ("731".to_string(), "900".to_string()),
            ("733".to_string(), "777".to_string()),
            ("734".to_string(), "555".to_string())
        ])
    );
}

#[test]
fn manifest_ids_skip_pins_when_disabled_and_appid_pseudo_depots() {
    let tmp = TempDir::new("dl-ids2");
    let steam = tmp.path().join("steam");
    let fake = FakeHttp::new();
    let dl = ManifestDownloader {
        client: &fake,
        steam_path: &steam,
        staging_dir: None,
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: false,
    };
    let main = json!({
        "depots": { "731": { "manifests": { "public": { "gid": "900" } } } }
    });
    let depots = vec![
        ("730".to_string(), "key0".to_string()),
        ("731".to_string(), "key1".to_string()),
    ];
    let pins = BTreeMap::from([("731".to_string(), "555".to_string())]);
    let provider = EmptyProvider;
    let ids = dl.get_manifest_ids(730, &depots, &main, &provider, &pins, false, true);
    assert_eq!(
        ids,
        BTreeMap::from([("731".to_string(), "900".to_string())])
    );
}
