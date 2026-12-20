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

//! Tests for `sff/image_cache.py`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::{FakeHttp, TempDir};
use sff_core::image_cache::{
    CACHE_DIR_NAME, ImageCache, MAX_CACHE_SIZE, STEAM_CDN_URL, TARGET_WIDTH, cache_dir_for_base,
};

#[test]
fn constants_and_cache_dir_creation() {
    assert_eq!(MAX_CACHE_SIZE, 200);
    assert_eq!(CACHE_DIR_NAME, "image_cache");
    assert_eq!(TARGET_WIDTH, 280);
    assert_eq!(
        STEAM_CDN_URL,
        "https://cdn.cloudflare.steamstatic.com/steam/apps/{appid}/header.jpg"
    );
    let dir = TempDir::new("image_cache_dir");
    let cache_dir = cache_dir_for_base(dir.path());
    assert_eq!(cache_dir, dir.path().join("SteaMidra").join("image_cache"));
    assert!(cache_dir.is_dir());
}

#[test]
fn downloads_caches_and_skips_unchanged() {
    let dir = TempDir::new("image_cache_dl");
    let cache_dir = dir.path().join("cache");
    let http = FakeHttp::new()
        .route(&STEAM_CDN_URL.replace("{appid}", "730"), 200, b"jpegbytes")
        .route(&STEAM_CDN_URL.replace("{appid}", "440"), 200, b"tf2");
    let mut cache = ImageCache::new(&cache_dir, 200);
    assert_eq!(cache.size(), 0);
    assert!(!cache.has("730"));
    assert_eq!(cache.get_path("730", 10.0), None);
    let path = cache.download(&http, "730", false, 100.0).unwrap();
    assert_eq!(path, cache_dir.join("730.jpg"));
    assert_eq!(fs::read(&path).unwrap(), b"jpegbytes");
    assert_eq!(http.request_count(), 1);
    assert!(cache.has("730"));
    assert_eq!(cache.size(), 1);
    assert_eq!(cache.disk_usage(), 9);
    assert_eq!(cache.get_path("730", 101.0), Some(path.clone()));
    assert_eq!(http.request_count(), 1);

    let cached = cache.download(&http, "730", false, 102.0).unwrap();
    assert_eq!(cached, path);
    assert_eq!(http.request_count(), 1);

    let forced = cache.download(&http, "730", true, 103.0).unwrap();
    assert_eq!(forced, path);
    assert_eq!(http.request_count(), 2);
    assert_eq!(cache.download(&http, "999", false, 104.0), None);
}

#[test]
fn lru_eviction_and_batch_and_clear() {
    let dir = TempDir::new("image_cache_lru");
    let cache_dir = dir.path().join("cache");
    let mut http_builder = FakeHttp::new();
    for app in ["1", "2", "3"] {
        http_builder = http_builder.route(
            &STEAM_CDN_URL.replace("{appid}", app),
            200,
            format!("img{app}"),
        );
    }
    let http = http_builder;
    let mut cache = ImageCache::new(&cache_dir, 2);
    cache.download(&http, "1", false, 1.0).unwrap();
    cache.download(&http, "2", false, 2.0).unwrap();
    assert_eq!(cache.size(), 2);
    let _ = cache.get_path("1", 3.0).unwrap();
    cache.download(&http, "3", false, 4.0).unwrap();
    assert_eq!(cache.size(), 2);
    assert!(cache.has("1"));
    assert!(!cache.has("2"));
    assert!(cache.has("3"));
    assert!(!cache_dir.join("2.jpg").exists());

    let dir2 = TempDir::new("image_cache_batch");
    let cache_dir2 = dir2.path().join("cache");
    fs::create_dir_all(&cache_dir2).unwrap();
    fs::write(cache_dir2.join("5.jpg"), b"five").unwrap();
    fs::write(cache_dir2.join("notanid.jpg"), b"skip").unwrap();
    let http2 = FakeHttp::new()
        .route(&STEAM_CDN_URL.replace("{appid}", "5"), 200, b"five2")
        .route(&STEAM_CDN_URL.replace("{appid}", "6"), 200, b"six");
    let mut cache2 = ImageCache::new(&cache_dir2, 10);
    assert!(cache2.has("5"));
    let batch = cache2.download_batch(&http2, &["5", "6", "7"], 10.0);
    assert_eq!(batch.len(), 3);
    assert_eq!(batch[0].0, "5");
    assert_eq!(batch[0].1, Some(cache_dir2.join("5.jpg")));
    assert_eq!(batch[1].1, Some(cache_dir2.join("6.jpg")));
    assert_eq!(batch[2].1, None);
    assert_eq!(http2.request_count(), 2);
    cache2.clear();
    assert_eq!(cache2.size(), 0);
    assert!(!cache2.has("5"));
    assert!(!cache2.has("6"));
}

#[test]
fn downloads_from_a_resolved_hashed_asset_url() {
    let dir = TempDir::new("image_cache_resolved");
    let cache_dir = dir.path().join("cache");
    let url = "https://shared.example/store_item_assets/steam/apps/3576350/hash/header.jpg?t=1";
    let http = FakeHttp::new().route(url, 200, b"hashed-jpeg");
    let mut cache = ImageCache::new(&cache_dir, 10);
    let path = cache.download_url(&http, "3576350", url, 5.0).unwrap();
    assert_eq!(path, cache_dir.join("3576350.jpg"));
    assert_eq!(fs::read(&path).unwrap(), b"hashed-jpeg");
    assert_eq!(cache.download_url(&http, "3576350", url, 6.0), Some(path));
    assert_eq!(http.request_count(), 1);
}
