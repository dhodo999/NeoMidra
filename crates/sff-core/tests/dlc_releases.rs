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

//! Tests for the unlocker release downloader (port of
//! `sff/dlc_unlockers/downloader.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::time::Duration;

use common::{FakeHttp, TempDir, zip_bytes};
use sff_core::dlc_releases::{download_latest, find_dll_directory, get_dll, release_url};
use sff_core::dlc_unlockers::UnlockerType;

#[test]
fn release_urls_match_the_predecessor() {
    assert_eq!(
        release_url(UnlockerType::SmokeApi),
        Some("https://api.github.com/repos/acidicoala/SmokeAPI/releases/latest")
    );
    assert_eq!(
        release_url(UnlockerType::CreamApi),
        Some("https://api.github.com/repos/acidicoala/CreamAPI/releases/latest")
    );
    assert_eq!(
        release_url(UnlockerType::UplayR1),
        Some("https://api.github.com/repos/acidicoala/UplayR1Unlocker/releases/latest")
    );
    assert_eq!(
        release_url(UnlockerType::UplayR2),
        Some("https://api.github.com/repos/acidicoala/UplayR2Unlocker/releases/latest")
    );
    assert_eq!(release_url(UnlockerType::GreenLuma), None);
}

#[test]
fn find_dll_directory_searches_three_depths() {
    let tmp = TempDir::new("dlc-dir");
    let root = tmp.path().join("release");
    fs::create_dir_all(root.join("a")).unwrap();
    fs::create_dir_all(root.join("a").join("b")).unwrap();
    fs::create_dir_all(root.join("a").join("b").join("c")).unwrap();
    assert!(find_dll_directory(&root, UnlockerType::SmokeApi).is_none());

    fs::write(root.join("a").join("b").join("smoke_api32.dll"), b"x").unwrap();
    assert_eq!(
        find_dll_directory(&root, UnlockerType::SmokeApi),
        Some(root.join("a").join("b"))
    );

    fs::write(root.join("steam_api.dll"), b"x").unwrap();
    assert_eq!(
        find_dll_directory(&root, UnlockerType::CreamApi),
        Some(root.clone())
    );

    fs::create_dir_all(root.join("a").join("b").join("c").join("d")).unwrap();
    fs::write(
        root.join("a")
            .join("b")
            .join("c")
            .join("d")
            .join("UplayR2Unlocker.dll"),
        b"x",
    )
    .unwrap();
    assert!(find_dll_directory(&root, UnlockerType::UplayR2).is_none());
}

#[test]
fn get_dll_uses_cache_then_local_resources_and_alt_names() {
    let tmp = TempDir::new("dlc-getdll");
    let cache = tmp.path().join("cache");
    let local = tmp.path().join("app");
    assert!(get_dll(&cache, &local, UnlockerType::SmokeApi, "32").is_none());

    // Local resource folder layout: <root>/sff/dlc_unlockers/resources/<Name>.
    let local_smoke = local
        .join("sff")
        .join("dlc_unlockers")
        .join("resources")
        .join("SmokeAPI");
    fs::create_dir_all(&local_smoke).unwrap();
    fs::write(local_smoke.join("smoke_api32.dll"), b"s32").unwrap();
    fs::write(local_smoke.join("smoke_api64.dll"), b"s64").unwrap();
    assert_eq!(
        get_dll(&cache, &local, UnlockerType::SmokeApi, "32"),
        Some(local_smoke.join("smoke_api32.dll"))
    );

    // Cached versions take precedence over local resources.
    let cached_version = cache.join("smokeapi").join("v2");
    fs::create_dir_all(&cached_version).unwrap();
    fs::write(cached_version.join("smoke_api32.dll"), b"cached32").unwrap();
    assert_eq!(
        get_dll(&cache, &local, UnlockerType::SmokeApi, "32"),
        Some(cached_version.join("smoke_api32.dll"))
    );
    // Missing architecture yields None even when another arch exists.
    assert!(get_dll(&cache, &local, UnlockerType::SmokeApi, "128").is_none());

    // CreamAPI cached layout checks the single steam_api name per arch.
    let cream = cache.join("creamapi").join("v1");
    fs::create_dir_all(&cream).unwrap();
    fs::write(cream.join("steam_api64.dll"), b"c64").unwrap();
    assert_eq!(
        get_dll(&cache, &local, UnlockerType::CreamApi, "64"),
        Some(cream.join("steam_api64.dll"))
    );
}

#[test]
fn download_latest_prefers_local_then_cache_then_github_release() {
    let tmp = TempDir::new("dlc-download");
    let cache = tmp.path().join("cache");
    let local = tmp.path().join("app");
    let local_cream = local
        .join("sff")
        .join("dlc_unlockers")
        .join("resources")
        .join("CreamAPI");
    fs::create_dir_all(&local_cream).unwrap();
    fs::write(local_cream.join("steam_api.dll"), b"local").unwrap();

    let http = FakeHttp::new()
        .route(
            "https://api.github.com/repos/acidicoala/SmokeAPI/releases/latest",
            200,
            r#"{"tag_name":"v1.2.3","assets":[{"name":"SmokeAPI.zip","browser_download_url":"https://example.test/SmokeAPI.zip"}]}"#,
        )
        .route(
            "https://example.test/SmokeAPI.zip",
            200,
            zip_bytes(&[("SmokeAPI/smoke_api64.dll", b"s64")]),
        );

    // Local resources win without any network call.
    let local_dir = download_latest(
        &http,
        &cache,
        &local,
        UnlockerType::CreamApi,
        Duration::from_millis(0),
    )
    .unwrap();
    assert_eq!(local_dir, local_cream);
    assert_eq!(http.request_count(), 0);

    // No local resource: fetch release JSON, extract ZIP, find DLL directory.
    let version_dir = download_latest(
        &http,
        &cache,
        &local,
        UnlockerType::SmokeApi,
        Duration::from_millis(0),
    )
    .unwrap();
    assert_eq!(
        version_dir,
        cache.join("smokeapi").join("v1.2.3").join("SmokeAPI")
    );
    assert_eq!(http.request_count(), 2);
    assert!(version_dir.join("smoke_api64.dll").exists());

    // Second call is served from the cache.
    let again = download_latest(
        &http,
        &cache,
        &local,
        UnlockerType::SmokeApi,
        Duration::from_millis(0),
    )
    .unwrap();
    assert_eq!(again, version_dir);
    assert_eq!(http.request_count(), 2);
}

#[test]
fn download_latest_returns_none_without_a_zip_asset_or_valid_zip() {
    let tmp = TempDir::new("dlc-download-fail");
    let cache = tmp.path().join("cache");
    let local = tmp.path().join("app");
    let http = FakeHttp::new().route(
        "https://api.github.com/repos/acidicoala/UplayR1Unlocker/releases/latest",
        200,
        r#"{"tag_name":"v9","assets":[{"name":"notes.txt","browser_download_url":"https://example.test/notes.txt"}]}"#,
    );
    assert!(
        download_latest(
            &http,
            &cache,
            &local,
            UnlockerType::UplayR1,
            Duration::from_millis(0),
        )
        .is_none()
    );
    assert_eq!(http.request_count(), 1);
    assert!(
        download_latest(
            &http,
            &cache,
            &local,
            UnlockerType::GreenLuma,
            Duration::from_millis(0),
        )
        .is_none()
    );
}
