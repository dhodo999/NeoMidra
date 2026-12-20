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

//! Offline tests for the provider fetch ladder (`sff/lua/endpoints.py`)
//! driven through the [`FakeHttp`] client.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;

use common::{FakeHttp, TempDir, zip_bytes};
use sff_core::depot_keys::{file_mtime_secs, load_cached_depotkeys};
use sff_core::endpoints::{
    FetchOutcome, FreeluaContext, build_details, depotbox_direct_lua, get_freelua,
    resolve_build_details_key, ryuu_download_new, ryuu_download_old, seed_free_manifest,
    seed_missing_manifests, steamcmd_appinfo, trionine_depotkeys,
};

const STEAMCMD_URL: &str = "https://api.steamcmd.net/v1/info/730";
const TRIONINE_URL: &str =
    "https://raw.githubusercontent.com/fylsdy/ManifestHub/main/depotkeys.json";
const REVOBD_URL: &str = "https://api.luagen.revobd.club/730.zip";
const MH_URL: &str = "https://raw.githubusercontent.com/steamtoolsapp/ManifestHub/730/730.lua";
const MH3_URL: &str = "https://raw.githubusercontent.com/steamtools-games/ManifestHub3/730/730.lua";
const MIRROR_1: &str =
    "https://raw.githubusercontent.com/qwe213312/k25FCdfEOoEJ42S6/main/731_111.manifest";
const MIRROR_2: &str =
    "https://raw.githubusercontent.com/steamtoolsapp/ManifestHub/730/731_111.manifest";
const MIRROR_3: &str =
    "https://raw.githubusercontent.com/steamtools-games/ManifestHub3/730/731_111.manifest";

fn query(url: &str) -> BTreeMap<String, String> {
    url::Url::parse(url)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

#[test]
fn ryuu_old_returns_lua_body_and_encodes_query() {
    let fake = FakeHttp::new().route_prefix(
        "https://generator.ryuu.lol/resellerlua",
        200,
        b"addappid(730)".to_vec(),
    );
    let outcome = ryuu_download_old(&fake, "730", "KEY 1", "lua", None, None);
    assert_eq!(outcome, FetchOutcome::Found(b"addappid(730)".to_vec()));
    let request = &fake.requests()[0];
    let params = query(&request.url);
    assert_eq!(params.get("appid").map(String::as_str), Some("730"));
    assert_eq!(params.get("auth_code").map(String::as_str), Some("KEY 1"));
    assert_eq!(request.timeout_ms, Some(60_000));
}

#[test]
fn ryuu_old_maps_statuses_and_extracts_zip_lua() {
    let zipped = zip_bytes(&[("730.lua", b"addappid(730)\n")]);
    let fake =
        FakeHttp::new().route_prefix("https://generator.ryuu.lol/secure_download", 200, zipped);
    assert_eq!(
        ryuu_download_old(&fake, "730", "k", "zip", None, None),
        FetchOutcome::Found(b"addappid(730)\n".to_vec())
    );
    assert!(
        fake.requests()[0]
            .url
            .starts_with("https://generator.ryuu.lol/secure_download?")
    );

    let not_found = FakeHttp::new().route_prefix("https://generator.ryuu.lol", 404, Vec::new());
    assert_eq!(
        ryuu_download_old(&not_found, "730", "k", "lua", None, None),
        FetchOutcome::NotFound
    );

    let broken = FakeHttp::new().route_prefix("https://generator.ryuu.lol", 500, Vec::new());
    assert_eq!(
        ryuu_download_old(&broken, "730", "k", "lua", None, None),
        FetchOutcome::Failed
    );
}

#[test]
fn ryuu_zip_extracts_manifests_into_depotcache_and_staging() {
    let tmp = TempDir::new("ryuu-extract");
    let depotcache = tmp.path().join("depotcache");
    let staging = tmp.path().join("staging");
    let zipped = zip_bytes(&[
        ("730.lua", b"addappid(730)\n"),
        ("731_111.manifest", b"MANIFEST"),
    ]);
    let fake = FakeHttp::new().route_prefix("https://generator.ryuu.lol", 200, zipped);
    let outcome = ryuu_download_old(&fake, "730", "k", "zip", Some(&depotcache), Some(&staging));
    assert_eq!(outcome, FetchOutcome::Found(b"addappid(730)\n".to_vec()));
    assert_eq!(
        fs::read(depotcache.join("731_111.manifest")).unwrap(),
        b"MANIFEST"
    );
    assert_eq!(
        fs::read(staging.join("731_111.manifest")).unwrap(),
        b"MANIFEST"
    );
}

#[test]
fn ryuu_new_sends_header_and_only_non_default_params() {
    let zipped = zip_bytes(&[("730.lua", b"lua")]);
    let fake =
        FakeHttp::new().route_prefix("https://generator.ryuu.lol/api/download/730", 200, zipped);
    let outcome = ryuu_download_new(&fake, "730", "PREMIUM", "public", "zip", None, None);
    assert_eq!(outcome, FetchOutcome::Found(b"lua".to_vec()));
    let request = &fake.requests()[0];
    assert_eq!(request.url, "https://generator.ryuu.lol/api/download/730");
    assert_eq!(
        request.headers,
        vec![("X-Auth-Key".to_string(), "PREMIUM".to_string())]
    );

    let fake = FakeHttp::new().route_prefix(
        "https://generator.ryuu.lol/api/download/730",
        200,
        b"lua".to_vec(),
    );
    ryuu_download_new(&fake, "730", "PREMIUM", "beta", "lua", None, None);
    let params = query(&fake.requests()[0].url);
    assert_eq!(params.get("branch").map(String::as_str), Some("beta"));
    assert_eq!(params.get("file_type").map(String::as_str), Some("lua"));

    let not_found = FakeHttp::new().route_prefix("https://generator.ryuu.lol", 404, Vec::new());
    assert_eq!(
        ryuu_download_new(&not_found, "730", "k", "public", "zip", None, None),
        FetchOutcome::NotFound
    );
}

#[test]
fn steamcmd_appinfo_returns_the_app_row_only_on_success() {
    let body = r#"{"status":"success","data":{"730":{"common":{"name":"CS2"}}}}"#;
    let fake = FakeHttp::new().route(STEAMCMD_URL, 200, body.as_bytes().to_vec());
    let info = steamcmd_appinfo(&fake, "730").unwrap();
    assert_eq!(info["common"]["name"], "CS2");
    assert_eq!(fake.requests()[0].timeout_ms, Some(30_000));

    let failure = FakeHttp::new().route(
        STEAMCMD_URL,
        200,
        br#"{"status":"failure","data":{}}"#.to_vec(),
    );
    assert!(steamcmd_appinfo(&failure, "730").is_none());

    let http_error = FakeHttp::new().route(STEAMCMD_URL, 503, Vec::new());
    assert!(steamcmd_appinfo(&http_error, "730").is_none());

    let garbage = FakeHttp::new().route(STEAMCMD_URL, 200, b"<html>".to_vec());
    assert!(steamcmd_appinfo(&garbage, "730").is_none());
}

#[test]
fn trionine_depotkeys_prefers_a_fresh_cache() {
    let tmp = TempDir::new("trionine-cache");
    let cache = tmp.path().join("trionine_depotkeys.json");
    fs::write(&cache, r#"{"731":"cached"}"#).unwrap();
    let mtime = file_mtime_secs(&cache).unwrap();
    let fake = FakeHttp::new();
    let keys = trionine_depotkeys(&fake, &cache, 86_400, mtime + 10);
    assert_eq!(keys.get("731").map(String::as_str), Some("cached"));
    assert_eq!(fake.request_count(), 0);
}

#[test]
fn trionine_depotkeys_fetches_and_caches_when_stale_or_missing() {
    let tmp = TempDir::new("trionine-fetch");
    let cache = tmp.path().join("trionine_depotkeys.json");
    let fake = FakeHttp::new().route(
        TRIONINE_URL,
        200,
        br#"{"731":"abc","x":5,"732":""}"#.to_vec(),
    );
    let keys = trionine_depotkeys(&fake, &cache, 86_400, 1_000_000);
    assert_eq!(keys.len(), 1);
    assert_eq!(keys.get("731").map(String::as_str), Some("abc"));
    assert_eq!(fake.requests()[0].timeout_ms, Some(60_000));
    let saved = load_cached_depotkeys(&cache, 86_400, file_mtime_secs(&cache).unwrap()).unwrap();
    assert_eq!(saved, keys);

    let failing = FakeHttp::new().route(TRIONINE_URL, 500, Vec::new());
    let fresh_path = tmp.path().join("never_written.json");
    assert!(trionine_depotkeys(&failing, &fresh_path, 86_400, 1_000_000).is_empty());
    assert!(!fresh_path.exists());
}

#[test]
fn seed_free_manifest_walks_mirrors_in_order_and_writes_all_targets() {
    let tmp = TempDir::new("seed-manifest");
    let depotcache = tmp.path().join("depotcache");
    let staging = tmp.path().join("staging");
    let fake = FakeHttp::new()
        .route(MIRROR_1, 404, Vec::new())
        .route(MIRROR_2, 200, b"MANIFEST".to_vec())
        .route(MIRROR_3, 200, b"OTHER".to_vec());
    let written = seed_free_manifest(
        &fake,
        "731",
        "111",
        "730",
        &[
            depotcache.join("731_111.manifest"),
            staging.join("731_111.manifest"),
        ],
    );
    assert!(written);
    assert_eq!(
        fake.requests()
            .iter()
            .map(|r| r.url.as_str())
            .collect::<Vec<_>>(),
        vec![MIRROR_1, MIRROR_2]
    );
    assert_eq!(
        fs::read(depotcache.join("731_111.manifest")).unwrap(),
        b"MANIFEST"
    );
    assert_eq!(
        fs::read(staging.join("731_111.manifest")).unwrap(),
        b"MANIFEST"
    );

    let dead = FakeHttp::new()
        .route(MIRROR_1, 404, Vec::new())
        .route(MIRROR_2, 500, Vec::new())
        .route(MIRROR_3, 404, Vec::new());
    assert!(!seed_free_manifest(
        &dead,
        "731",
        "111",
        "730",
        &[depotcache.join("731_111.manifest")]
    ));
    assert_eq!(dead.request_count(), 3);
}

#[test]
fn seed_missing_manifests_only_fetches_absent_pins() {
    let tmp = TempDir::new("seed-missing");
    let depotcache = tmp.path().join("depotcache");
    let staging = tmp.path().join("staging");
    fs::create_dir_all(&depotcache).unwrap();
    fs::write(depotcache.join("731_111.manifest"), b"have").unwrap();
    let lua = b"addappid(731,0,\"k\")\nsetManifestid(731,\"111\")\nsetManifestid(732,\"222\")\n";
    let url_732 =
        "https://raw.githubusercontent.com/qwe213312/k25FCdfEOoEJ42S6/main/732_222.manifest";
    let fake = FakeHttp::new().route(url_732, 200, b"NEW".to_vec());
    let packed = seed_missing_manifests(&fake, lua, "730", Some(&depotcache), Some(&staging));
    assert_eq!(packed, 1);
    assert_eq!(fs::read(staging.join("732_222.manifest")).unwrap(), b"NEW");
    assert_eq!(fake.request_count(), 1);
}

#[test]
fn freelua_returns_a_usable_cached_lua_without_network() {
    let tmp = TempDir::new("freelua-cached");
    let dest = tmp.path().join("dest");
    let depotcache = tmp.path().join("depotcache");
    fs::create_dir_all(&dest).unwrap();
    fs::create_dir_all(&depotcache).unwrap();
    let lua = dest.join("730.lua");
    fs::write(&lua, "addappid(731,0,\"k\")\nsetManifestid(731,\"111\")\n").unwrap();
    fs::write(depotcache.join("731_111.manifest"), b"m").unwrap();
    let fake = FakeHttp::new();
    let ctx = FreeluaContext {
        client: &fake,
        dest: &dest,
        depotcache: Some(&depotcache),
        staging: None,
        keys_cache_path: None,
        now_secs: 0,
        local_keys: None,
        provider_refresh: None,
    };
    assert_eq!(get_freelua(&ctx, "730"), FetchOutcome::Found(lua));
    assert_eq!(fake.request_count(), 0);
}

#[test]
fn freelua_repairs_missing_pins_without_refetching_the_lua() {
    let tmp = TempDir::new("freelua-repair");
    let dest = tmp.path().join("dest");
    let depotcache = tmp.path().join("depotcache");
    fs::create_dir_all(&dest).unwrap();
    fs::create_dir_all(&depotcache).unwrap();
    let lua = dest.join("730.lua");
    fs::write(&lua, "addappid(731,0,\"k\")\nsetManifestid(731,\"111\")\n").unwrap();
    let fake = FakeHttp::new().route(MIRROR_1, 200, b"MANIFEST".to_vec());
    let ctx = FreeluaContext {
        client: &fake,
        dest: &dest,
        depotcache: Some(&depotcache),
        staging: None,
        keys_cache_path: None,
        now_secs: 0,
        local_keys: None,
        provider_refresh: None,
    };
    assert_eq!(get_freelua(&ctx, "730"), FetchOutcome::Found(lua));
    assert_eq!(
        fs::read(depotcache.join("731_111.manifest")).unwrap(),
        b"MANIFEST"
    );
    assert_eq!(
        fake.requests()
            .iter()
            .map(|r| r.url.as_str())
            .collect::<Vec<_>>(),
        vec![MIRROR_1]
    );
}

#[test]
fn freelua_builds_keyed_lua_from_trionine_data() {
    let tmp = TempDir::new("freelua-trinine");
    let dest = tmp.path().join("dest");
    let depotcache = tmp.path().join("depotcache");
    let staging = tmp.path().join("staging");
    fs::create_dir_all(&dest).unwrap();
    let appinfo = r#"{"status":"success","data":{"730":{"depots":{"731":{"manifests":{"public":{"gid":"111"}}}},"extended":{"listofdlc":"400"}}}}"#;
    let keys_url =
        "https://raw.githubusercontent.com/qwe213312/k25FCdfEOoEJ42S6/main/731_111.manifest";
    let fake = FakeHttp::new()
        .route(STEAMCMD_URL, 200, appinfo.as_bytes().to_vec())
        .route(TRIONINE_URL, 200, br#"{"731":"depotkey"}"#.to_vec())
        .route(keys_url, 200, b"MANIFEST".to_vec());
    let cache = tmp.path().join("trionine.json");
    let ctx = FreeluaContext {
        client: &fake,
        dest: &dest,
        depotcache: Some(&depotcache),
        staging: Some(&staging),
        keys_cache_path: Some(&cache),
        now_secs: 1_000_000,
        local_keys: None,
        provider_refresh: None,
    };
    assert_eq!(
        get_freelua(&ctx, "730"),
        FetchOutcome::Found(dest.join("730.lua"))
    );
    let text = fs::read_to_string(dest.join("730.lua")).unwrap();
    assert_eq!(
        text,
        "addappid(730)\naddappid(731,0,\"depotkey\")\nsetManifestid(731,\"111\")\naddappid(400)\n"
    );
    assert_eq!(
        fs::read(depotcache.join("731_111.manifest")).unwrap(),
        b"MANIFEST"
    );
    assert!(cache.exists());
}

#[test]
fn freelua_merges_local_keys_for_depots_missing_from_the_dump() {
    let tmp = TempDir::new("freelua-localkeys");
    let dest = tmp.path().join("dest");
    fs::create_dir_all(&dest).unwrap();
    let appinfo = r#"{"status":"success","data":{"730":{"depots":{"731":{"manifests":{"public":{"gid":"111"}}}}}}}"#;
    let fake = FakeHttp::new()
        .route(STEAMCMD_URL, 200, appinfo.as_bytes().to_vec())
        .route(TRIONINE_URL, 200, b"{}".to_vec());
    let local = BTreeMap::from([("731".to_string(), "localkey".to_string())]);
    let ctx = FreeluaContext {
        client: &fake,
        dest: &dest,
        depotcache: None,
        staging: None,
        keys_cache_path: None,
        now_secs: 0,
        local_keys: Some(&local),
        provider_refresh: None,
    };
    assert_eq!(
        get_freelua(&ctx, "730"),
        FetchOutcome::Found(dest.join("730.lua"))
    );
    let text = fs::read_to_string(dest.join("730.lua")).unwrap();
    assert!(text.contains("addappid(731,0,\"localkey\")"));
    assert!(text.contains("setManifestid(731,\"111\")"));
}

#[test]
fn freelua_falls_back_from_revobd_to_branch_repos_to_not_found() {
    let tmp = TempDir::new("freelua-chain");
    let dest = tmp.path().join("dest");
    fs::create_dir_all(&dest).unwrap();

    // revobd zip wins when steamcmd is unreachable.
    let revobd = FakeHttp::new().route(
        REVOBD_URL,
        200,
        zip_bytes(&[("730.lua", b"addappid(730)\n")]),
    );
    let ctx = FreeluaContext {
        client: &revobd,
        dest: &dest,
        depotcache: None,
        staging: None,
        keys_cache_path: None,
        now_secs: 0,
        local_keys: None,
        provider_refresh: None,
    };
    assert_eq!(
        get_freelua(&ctx, "730"),
        FetchOutcome::Found(dest.join("730.lua"))
    );
    assert_eq!(
        fs::read_to_string(dest.join("730.lua")).unwrap(),
        "addappid(730)\n"
    );
    fs::remove_file(dest.join("730.lua")).unwrap();

    // ManifestHub branch repo when revobd misses.
    let branch = FakeHttp::new()
        .route(STEAMCMD_URL, 500, Vec::new())
        .route(REVOBD_URL, 404, Vec::new())
        .route(MH_URL, 200, b"addappid(730)\n".to_vec());
    let ctx = FreeluaContext {
        client: &branch,
        dest: &dest,
        depotcache: None,
        staging: None,
        keys_cache_path: None,
        now_secs: 0,
        local_keys: None,
        provider_refresh: None,
    };
    assert_eq!(
        get_freelua(&ctx, "730"),
        FetchOutcome::Found(dest.join("730.lua"))
    );
    assert_eq!(
        fs::read_to_string(dest.join("730.lua")).unwrap(),
        "addappid(730)\n"
    );
    fs::remove_file(dest.join("730.lua")).unwrap();

    // A body that is not a lua file is skipped.
    let not_lua = FakeHttp::new()
        .route(STEAMCMD_URL, 500, Vec::new())
        .route(REVOBD_URL, 404, Vec::new())
        .route(MH_URL, 200, b"<html>404</html>".to_vec())
        .route(MH3_URL, 404, Vec::new());
    let ctx = FreeluaContext {
        client: &not_lua,
        dest: &dest,
        depotcache: None,
        staging: None,
        keys_cache_path: None,
        now_secs: 0,
        local_keys: None,
        provider_refresh: None,
    };
    assert_eq!(get_freelua(&ctx, "730"), FetchOutcome::NotFound);
    assert!(!dest.join("730.lua").exists());
}

#[test]
fn freelua_rejects_invalid_app_ids_without_network() {
    let tmp = TempDir::new("freelua-invalid");
    let fake = FakeHttp::new();
    let ctx = FreeluaContext {
        client: &fake,
        dest: tmp.path(),
        depotcache: None,
        staging: None,
        keys_cache_path: None,
        now_secs: 0,
        local_keys: None,
        provider_refresh: None,
    };
    assert_eq!(get_freelua(&ctx, "abc"), FetchOutcome::Failed);
    assert_eq!(get_freelua(&ctx, ""), FetchOutcome::Failed);
    assert_eq!(fake.request_count(), 0);
}

#[test]
fn depotbox_direct_lua_maps_statuses_and_validates_text() {
    let ok = FakeHttp::new().route(
        "https://depotbox.org/api/direct-lua?appid=730",
        200,
        b"  -- Lua for 730\naddappid(730)\n  ".to_vec(),
    );
    assert_eq!(
        depotbox_direct_lua(&ok, "730", "KEY"),
        FetchOutcome::Found("-- Lua for 730\naddappid(730)".to_string())
    );
    let request = &ok.requests()[0];
    assert_eq!(
        request.headers,
        vec![("X-API-Key".to_string(), "KEY".to_string())]
    );
    assert_eq!(request.timeout_ms, Some(300_000));

    let not_lua = FakeHttp::new().route(
        "https://depotbox.org/api/direct-lua?appid=730",
        200,
        b"<html>nope</html>".to_vec(),
    );
    assert_eq!(
        depotbox_direct_lua(&not_lua, "730", "KEY"),
        FetchOutcome::Failed
    );

    for (status, expected) in [
        (401, FetchOutcome::Failed),
        (403, FetchOutcome::Failed),
        (404, FetchOutcome::NotFound),
        (429, FetchOutcome::Failed),
        (500, FetchOutcome::Failed),
    ] {
        let fake = FakeHttp::new().route(
            "https://depotbox.org/api/direct-lua?appid=730",
            status,
            b"err".to_vec(),
        );
        assert_eq!(
            depotbox_direct_lua(&fake, "730", "KEY"),
            expected,
            "status {status}"
        );
    }
}

#[test]
fn build_details_fetches_with_the_api_key_and_parses_pins() {
    let ok = FakeHttp::new().route(
        "https://depotbox.org/api/depotboxtool/v1/build-details?build_id=123",
        200,
        br#"{"success":true,"depots":[{"depot_id":"731","manifest_id":"111"}]}"#.to_vec(),
    );
    let pins = build_details(&ok, " 123 ", "KEY").unwrap();
    assert_eq!(pins.get("731").map(String::as_str), Some("111"));
    let request = &ok.requests()[0];
    assert_eq!(
        request.headers,
        vec![("x-api-key".to_string(), "KEY".to_string())]
    );
    assert_eq!(request.timeout_ms, Some(120_000));

    let failed = FakeHttp::new().route(
        "https://depotbox.org/api/depotboxtool/v1/build-details?build_id=123",
        200,
        br#"{"success":false}"#.to_vec(),
    );
    assert!(build_details(&failed, "123", "KEY").is_none());

    let invalid = FakeHttp::new();
    assert!(build_details(&invalid, "0", "KEY").is_none());
    assert_eq!(invalid.request_count(), 0);
}

#[test]
fn resolve_build_details_key_prefers_env_override() {
    assert_eq!(resolve_build_details_key(Some("  token  ")), "token");
    let generated = resolve_build_details_key(None);
    assert!(!generated.is_empty());
    assert!(generated.bytes().all(|b| b.is_ascii_graphic()));
    assert_eq!(generated, resolve_build_details_key(None));
    assert_eq!(resolve_build_details_key(Some("   ")), generated);
}
