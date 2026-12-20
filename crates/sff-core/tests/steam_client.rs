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

//! Tests for the Steam info provider (`sff/network/steam_client.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::sync::Arc;

use common::{FakeHttp, TempDir};
use serde_json::{Value, json};
use sff_core::cache::ApiCache;
use sff_core::steam_client::{
    CmClient, SteamInfoProvider, appinfo_http_url, fetch_app_info_http, get_product_info,
    product_app,
};

struct FakeCm {
    results: RefCell<Vec<Option<Value>>>,
    timeouts: RefCell<Vec<u64>>,
    reopen_calls: RefCell<usize>,
    requested_ids: RefCell<Vec<Vec<u64>>>,
}

impl FakeCm {
    fn new(results: Vec<Option<Value>>) -> FakeCm {
        FakeCm {
            results: RefCell::new(results),
            timeouts: RefCell::new(Vec::new()),
            reopen_calls: RefCell::new(0),
            requested_ids: RefCell::new(Vec::new()),
        }
    }
}

impl CmClient for FakeCm {
    fn request_app_info(&self, app_ids: &[u64], timeout_secs: u64) -> Option<Value> {
        self.timeouts.borrow_mut().push(timeout_secs);
        self.requested_ids.borrow_mut().push(app_ids.to_vec());
        let mut results = self.results.borrow_mut();
        if results.is_empty() {
            None
        } else {
            results.remove(0)
        }
    }

    fn reopen(&self) {
        *self.reopen_calls.borrow_mut() += 1;
    }
}

fn empty_cache(tmp: &TempDir) -> Arc<ApiCache> {
    Arc::new(ApiCache::empty(tmp.path().join("cache.json")))
}

#[test]
fn fetch_app_info_http_validates_and_parses() {
    let url = appinfo_http_url("730");
    assert_eq!(url, "https://api.steamcmd.net/v1/info/730");
    let payload = json!({
        "status": "success",
        "data": {"730": {"common": {"name": "CS2"}, "depots": {"1": {}}}}
    });
    let http = FakeHttp::new().route(&url, 200, payload.to_string());
    let result = fetch_app_info_http(&http, " 730 ").unwrap();
    assert_eq!(result["common"]["name"], "CS2");
    let request = &http.requests()[0];
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "Accept" && v == "application/json")
    );
    assert!(request.headers.iter().any(|(k, _)| k == "User-Agent"));

    assert!(fetch_app_info_http(&http, "abc").is_none());
    assert!(fetch_app_info_http(&http, "1234567890123").is_none());
    assert!(fetch_app_info_http(&http, "").is_none());

    let bad_status = FakeHttp::new().route(
        &appinfo_http_url("1"),
        200,
        json!({"status": "error", "data": {}}).to_string(),
    );
    assert!(fetch_app_info_http(&bad_status, "1").is_none());
    let no_depots = FakeHttp::new().route(
        &appinfo_http_url("2"),
        200,
        json!({"status": "success", "data": {"2": {"common": {}}}}).to_string(),
    );
    assert!(fetch_app_info_http(&no_depots, "2").is_none());
    let not_dict = FakeHttp::new().route(&appinfo_http_url("3"), 200, "[]");
    assert!(fetch_app_info_http(&not_dict, "3").is_none());
    let not_json = FakeHttp::new().route(&appinfo_http_url("4"), 200, "oops");
    assert!(fetch_app_info_http(&not_json, "4").is_none());
    let error = FakeHttp::new();
    assert!(fetch_app_info_http(&error, "5").is_none());
}

#[test]
fn provider_uses_persistent_cache_then_http_and_invalidates() {
    let tmp = TempDir::new("sc-cache");
    let cache = empty_cache(&tmp);
    cache
        .set("app_info_730", json!({"common": {"name": "Cached"}}), None)
        .unwrap();
    let provider = SteamInfoProvider::new(cache.clone());
    let http = FakeHttp::new().route(
        &appinfo_http_url("999"),
        200,
        json!({"status": "success", "data": {"999": {"depots": {"1": {}}}}}).to_string(),
    );
    let result = provider.get_app_info_http_only(&http, &[730, 999]);
    assert_eq!(result.get(&730).unwrap()["common"]["name"], "Cached");
    assert_eq!(result.get(&999).unwrap()["depots"]["1"], json!({}));
    assert_eq!(http.request_count(), 1);
    // HTTP-filled app was stored in the persistent cache.
    assert!(cache.get_stale("app_info_999").is_some());

    // Second call served from memory (no new HTTP request).
    let result = provider.get_app_info_http_only(&http, &[730, 999]);
    assert_eq!(result.len(), 2);
    assert_eq!(http.request_count(), 1);

    // Misses are excluded from the result.
    let missing = provider.get_app_info_http_only(&FakeHttp::new(), &[12345]);
    assert!(missing.is_empty());

    // Invalidate drops memory + persistent entry; next lookup refetches.
    provider.invalidate_app(730);
    assert!(cache.get_stale("app_info_730").is_none());
    let http2 = FakeHttp::new().route(
        &appinfo_http_url("730"),
        200,
        json!({"status": "success", "data": {"730": {"depots": {"2": {}}}}}).to_string(),
    );
    let result = provider.get_app_info_http_only(&http2, &[730]);
    assert_eq!(result.get(&730).unwrap()["depots"]["2"], json!({}));
    assert_eq!(http2.request_count(), 1);
}

#[test]
fn provider_falls_back_to_cm_and_caches_missing_apps_as_false() {
    let tmp = TempDir::new("sc-cm");
    let cache = empty_cache(&tmp);
    let provider = SteamInfoProvider::new(cache.clone());
    let http_fail = FakeHttp::new().route(&appinfo_http_url("730"), 500, "down");
    let cm = FakeCm::new(vec![Some(json!({
        "apps": {"730": {"common": {"name": "From CM"}}},
        "packages": {}
    }))]);
    let sleeps: RefCell<Vec<u64>> = RefCell::new(Vec::new());
    let sleep = |secs: u64| sleeps.borrow_mut().push(secs);
    let result = provider.get_app_info(&http_fail, Some(&cm), &[730, 731], false, &sleep);
    assert_eq!(result.len(), 1);
    assert_eq!(result.get(&730).unwrap()["common"]["name"], "From CM");
    assert!(!result.contains_key(&731));
    assert_eq!(*cm.timeouts.borrow(), vec![15]);
    assert_eq!(*cm.requested_ids.borrow(), vec![vec![730, 731]]);
    assert!(sleeps.borrow().is_empty());
    // 731 was confirmed absent -> cached as false in memory (not on disk),
    // so a second call skips CM.
    assert_eq!(cache.get_stale("app_info_731"), None);
    let cm2 = FakeCm::new(vec![]);
    let result = provider.get_app_info(&FakeHttp::new(), Some(&cm2), &[731], false, &sleep);
    assert!(result.is_empty());
    assert!(cm2.timeouts.borrow().is_empty());
}

#[test]
fn provider_cm_retry_ladder_and_quick_mode() {
    let tmp = TempDir::new("sc-retry");
    let cache = empty_cache(&tmp);
    let provider = SteamInfoProvider::new(cache);
    // HTTP mirrors always fail so CM is reached.
    let http_fail = FakeHttp::new()
        .route(&appinfo_http_url("730"), 500, "down")
        .route(&appinfo_http_url("999"), 500, "down");
    let cm = FakeCm::new(vec![
        None,
        None,
        Some(json!({"apps": {"730": {"common": {"name": "Third Try"}}}, "packages": {}})),
    ]);
    let sleeps: RefCell<Vec<u64>> = RefCell::new(Vec::new());
    let sleep = |secs: u64| sleeps.borrow_mut().push(secs);
    let result = provider.get_app_info(&http_fail, Some(&cm), &[730], false, &sleep);
    assert_eq!(result.get(&730).unwrap()["common"]["name"], "Third Try");
    assert_eq!(*cm.timeouts.borrow(), vec![15, 30, 60]);
    assert_eq!(*cm.reopen_calls.borrow(), 2);
    assert_eq!(*sleeps.borrow(), vec![2, 2]);

    // Quick mode: single 25s attempt, no retries.
    let quick_cm = FakeCm::new(vec![None]);
    let sleeps2: RefCell<Vec<u64>> = RefCell::new(Vec::new());
    let sleep2 = |secs: u64| sleeps2.borrow_mut().push(secs);
    let result = provider.get_app_info(&http_fail, Some(&quick_cm), &[999], true, &sleep2);
    assert!(result.is_empty());
    assert_eq!(*quick_cm.timeouts.borrow(), vec![25]);
    assert_eq!(*quick_cm.reopen_calls.borrow(), 0);
    assert!(sleeps2.borrow().is_empty());

    // No CM at all: behaves like an incomplete fetch without panicking.
    let result = provider.get_app_info(&http_fail, None, &[999], false, &sleep2);
    assert!(result.is_empty());
    assert!(sleeps2.borrow().is_empty());
}

#[test]
fn http_only_path_never_requires_cm_and_get_product_info_wraps() {
    let tmp = TempDir::new("sc-wrap");
    let cache = empty_cache(&tmp);
    let provider = SteamInfoProvider::new(cache);
    let http = FakeHttp::new().route(
        &appinfo_http_url("440"),
        200,
        json!({"status": "success", "data": {"440": {"depots": {"1": {}}}}}).to_string(),
    );
    let single = provider.get_single_app_info_http_only(&http, 440);
    assert_eq!(single["depots"]["1"], json!({}));
    assert_eq!(
        provider.get_single_app_info_http_only(&FakeHttp::new(), 1),
        json!({})
    );

    let info = get_product_info(&provider, &http, &[440]);
    assert_eq!(info["apps"]["440"]["depots"]["1"], json!({}));
    assert_eq!(info["packages"], json!({}));
    assert_eq!(product_app(&info, 440).unwrap()["depots"]["1"], json!({}));
    assert!(product_app(&info, 999).is_none());
    assert!(product_app(&json!({}), 440).is_none());
}
