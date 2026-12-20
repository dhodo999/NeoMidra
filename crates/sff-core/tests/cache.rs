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

//! Integration tests for the JSON API cache (TTL, debounce, persistence).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use serde_json::json;
use sff_core::cache::{ApiCache, CacheError, DEFAULT_TTL};

fn json_text(path: &std::path::Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn open_missing_file_starts_empty() {
    let tmp = TempDir::new("cache-missing");
    let path = tmp.path().join("api_cache.json");
    let cache = ApiCache::open(path.clone()).unwrap();
    assert_eq!(cache.get("nothing"), None);
    assert!(!path.exists());
}

#[test]
fn open_corrupt_json_errors_and_empty_factory_skips_it() {
    let tmp = TempDir::new("cache-corrupt");
    let path = tmp.path().join("api_cache.json");
    fs::write(&path, "definitely not json").unwrap();

    assert!(matches!(
        ApiCache::open(path.clone()),
        Err(CacheError::Json(_))
    ));
    let cache = ApiCache::empty(path);
    assert_eq!(cache.get("anything"), None);
}

#[test]
fn set_then_get_within_ttl_and_default_ttl() {
    let tmp = TempDir::new("cache-get");
    let cache = ApiCache::empty(tmp.path().join("api_cache.json"));
    cache
        .set_at("730", json!({"name": "CS2"}), None, 1_000)
        .unwrap();

    assert_eq!(cache.get_at("730", 1_001), Some(json!({"name": "CS2"})));
    assert_eq!(
        cache.get_at("730", 1_000 + DEFAULT_TTL),
        Some(json!({"name": "CS2"}))
    );
    assert_eq!(cache.get_at("730", 1_000 + DEFAULT_TTL + 1), None);
}

#[test]
fn expired_entry_is_dropped_by_get() {
    let tmp = TempDir::new("cache-expire");
    let cache = ApiCache::empty(tmp.path().join("api_cache.json"));
    cache.set_at("k", json!("v"), Some(10), 1_000).unwrap();

    assert_eq!(cache.get_stale("k"), Some(json!("v")));
    assert_eq!(cache.get_at("k", 1_011), None);
    assert_eq!(cache.get_stale("k"), None);
}

#[test]
fn get_stale_keeps_expired_entries() {
    let tmp = TempDir::new("cache-stale");
    let cache = ApiCache::empty(tmp.path().join("api_cache.json"));
    cache.set_at("k", json!("v"), Some(10), 1_000).unwrap();

    assert_eq!(cache.get_stale("k"), Some(json!("v")));
    assert_eq!(cache.get_at("k", 1_005), Some(json!("v")));
}

#[test]
fn writes_are_debounced_for_five_seconds() {
    let tmp = TempDir::new("cache-debounce");
    let path = tmp.path().join("api_cache.json");
    let cache = ApiCache::empty(path.clone());

    cache.set_at("first", json!(1), None, 1_000).unwrap();
    assert!(json_text(&path).get("first").is_some());

    cache.set_at("second", json!(2), None, 1_002).unwrap();
    assert!(json_text(&path).get("second").is_none());

    cache.set_at("third", json!(3), None, 1_005).unwrap();
    let disk = json_text(&path);
    assert!(disk.get("second").is_some());
    assert!(disk.get("third").is_some());
}

#[test]
fn invalidate_removes_entries_and_force_saves() {
    let tmp = TempDir::new("cache-invalidate");
    let path = tmp.path().join("api_cache.json");
    let cache = ApiCache::empty(path.clone());
    cache.set_at("a", json!(1), None, 1_000).unwrap();
    cache.set_at("b", json!(2), None, 1_000).unwrap();

    cache.invalidate_at(Some("a"), 1_001).unwrap();
    assert_eq!(cache.get_at("a", 1_001), None);
    let disk = json_text(&path);
    assert!(disk.get("a").is_none());
    assert!(disk.get("b").is_some());

    cache.invalidate_at(None, 1_002).unwrap();
    assert_eq!(cache.get_at("b", 1_002), None);
    assert_eq!(json_text(&path), json!({}));
}

#[test]
fn cleanup_expired_removes_only_expired_entries_and_saves() {
    let tmp = TempDir::new("cache-cleanup");
    let path = tmp.path().join("api_cache.json");
    let cache = ApiCache::empty(path.clone());
    cache.set_at("old", json!(1), Some(10), 1_000).unwrap();
    cache.save_at(true, 1_000).unwrap();
    cache.set_at("fresh", json!(2), Some(3_600), 1_000).unwrap();
    cache.save_at(true, 1_000).unwrap();

    let removed = cache.cleanup_expired_at(2_000).unwrap();
    assert_eq!(removed, 1);
    assert_eq!(cache.get_at("old", 2_000), None);
    assert_eq!(cache.get_at("fresh", 2_000), Some(json!(2)));
    let disk = json_text(&path);
    assert!(disk.get("old").is_none());
    assert!(disk.get("fresh").is_some());
}

#[test]
fn reopen_restores_entries_with_timestamps_and_ttls() {
    let tmp = TempDir::new("cache-reopen");
    let path = tmp.path().join("api_cache.json");
    let cache = ApiCache::empty(path.clone());
    cache.set_at("short", json!("x"), Some(10), 1_000).unwrap();
    cache.save_at(true, 1_000).unwrap();

    let reopened = ApiCache::open(path).unwrap();
    assert_eq!(reopened.get_at("short", 1_005), Some(json!("x")));
    assert_eq!(reopened.get_at("short", 1_011), None);
}
