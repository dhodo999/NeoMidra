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

//! Tests for network HTTP helpers (`sff/network/http_utils.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;

use common::{FakeHttp, TempDir};
use serde_json::json;
use sff_core::http_utils::{
    DEFAULT_DOWNLOAD_TIMEOUT_SECS, DEFAULT_REQUEST_TIMEOUT_SECS, download_to_bytes,
    download_to_path, fetch_json, fetch_text, resolve_game_name, sanitize_proxy_env,
};

#[test]
fn sanitize_proxy_env_removes_only_unsupported_schemes() {
    let vars = RefCell::new(HashMap::from([
        ("HTTPS_PROXY", "socks4://127.0.0.1:1080"),
        ("HTTP_PROXY", "http://proxy:8080"),
        ("ALL_PROXY", "socks5h://proxy:1080"),
        ("https_proxy", "SOCKS4://proxy:1080"),
        ("http_proxy", "https://proxy:443"),
        ("all_proxy", "socks5://proxy:1080"),
        ("NO_PROXY", "localhost"),
    ]));
    let removed = RefCell::new(Vec::new());
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let mut get = |key: &str| vars.borrow().get(key).map(|v| (*v).to_string());
    let mut remove = |key: &str| {
        if vars.borrow_mut().remove(key).is_some() {
            removed.borrow_mut().push(key.to_string());
        }
    };
    sanitize_proxy_env(&mut get, &mut remove, &log);
    assert_eq!(
        *removed.borrow(),
        vec!["HTTPS_PROXY".to_string(), "https_proxy".to_string()]
    );
    assert!(vars.borrow().contains_key("HTTP_PROXY"));
    assert!(vars.borrow().contains_key("ALL_PROXY"));
    assert!(vars.borrow().contains_key("NO_PROXY"));
    let logs = logs.borrow();
    assert_eq!(
        logs[0],
        "Unsupported proxy scheme 'socks4' in HTTPS_PROXY, falling back to direct connection"
    );
    assert_eq!(
        logs[1],
        "Unsupported proxy scheme 'socks4' in https_proxy, falling back to direct connection"
    );
    assert_eq!(logs.len(), 2);
}

#[test]
fn fetch_text_and_json_follow_status_and_error_rules() {
    let log: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let logger = |line: &str| log.borrow_mut().push(line.to_string());
    let http = FakeHttp::new()
        .route("https://example.test/text", 200, "hello")
        .route(
            "https://example.test/json",
            200,
            json!({"a": 1}).to_string(),
        )
        .route("https://example.test/bad", 200, "not-json")
        .route("https://example.test/fail", 503, "x".repeat(300));
    let text = fetch_text(&http, "https://example.test/text", &[], 5.0, false, &logger);
    assert_eq!(text.as_deref(), Some("hello"));
    assert_eq!(http.requests()[0].timeout_ms, Some(5_000));
    let json_value = fetch_json(
        &http,
        "https://example.test/json",
        &[],
        10.0,
        false,
        &logger,
    );
    assert_eq!(json_value.unwrap()["a"], 1);
    assert_eq!(DEFAULT_REQUEST_TIMEOUT_SECS, 10.0);
    // Invalid JSON returns None for JSON mode; text mode still returns bytes.
    assert!(fetch_json(&http, "https://example.test/bad", &[], 10.0, false, &logger).is_none());
    assert_eq!(
        fetch_text(&http, "https://example.test/bad", &[], 10.0, false, &logger).as_deref(),
        Some("not-json")
    );
    // Non-200 logs first 200 chars of body.
    assert!(
        fetch_text(
            &http,
            "https://example.test/fail",
            &[],
            10.0,
            false,
            &logger
        )
        .is_none()
    );
    assert!(
        log.borrow()
            .iter()
            .any(|line| line == &format!("Error 503: {}", "x".repeat(200)))
    );
    // Redacted URL hides both URL and body in logs.
    assert!(fetch_text(&http, "https://example.test/fail", &[], 10.0, true, &logger).is_none());
    assert!(
        log.borrow()
            .iter()
            .any(|line| line == "Error 503 (body redacted)")
    );
    assert!(
        log.borrow()
            .iter()
            .any(|line| line == "Making request to <redacted>")
    );
    // Headers are forwarded.
    let http_h = FakeHttp::new().route("https://example.test/h", 200, "ok");
    let log_h: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let logger_h = |line: &str| log_h.borrow_mut().push(line.to_string());
    assert_eq!(
        fetch_text(
            &http_h,
            "https://example.test/h",
            &[("x-key", "v")],
            10.0,
            false,
            &logger_h
        )
        .as_deref(),
        Some("ok")
    );
    assert!(
        http_h.requests()[0]
            .headers
            .iter()
            .any(|(k, v)| k == "x-key" && v == "v")
    );
    // Transport error logs and returns None.
    let empty = FakeHttp::new();
    assert!(
        fetch_text(
            &empty,
            "https://example.test/none",
            &[],
            10.0,
            false,
            &logger
        )
        .is_none()
    );
    assert!(
        log.borrow()
            .iter()
            .any(|line| line.starts_with("Request error:"))
    );
}

#[test]
fn resolve_game_name_uses_local_then_store_then_fallback() {
    let store_url = "https://store.steampowered.com/api/appdetails/?appids=730";
    let log: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let logger = |line: &str| log.borrow_mut().push(line.to_string());
    let http = FakeHttp::new().route(
        store_url,
        200,
        json!({"730": {"success": true, "data": {"name": "Counter-Strike 2"}}}).to_string(),
    );
    // Local cache hit never calls HTTP.
    let local_hit = |_id: &str| "CS2 Local".to_string();
    let name = resolve_game_name("730", &local_hit, &http, &logger, None);
    assert_eq!(name, "CS2 Local");
    assert_eq!(http.request_count(), 0);
    // Local miss -> store API.
    let local_miss = |_id: &str| String::new();
    let name = resolve_game_name("730", &local_miss, &http, &logger, None);
    assert_eq!(name, "Counter-Strike 2");
    assert_eq!(http.request_count(), 1);
    assert_eq!(http.requests()[0].url, store_url);
    // Store failure with GUI fallback (no prompt closure) -> "App <id>".
    let failing = FakeHttp::new().route(store_url, 500, "");
    let name = resolve_game_name("730", &local_miss, &failing, &logger, None);
    assert_eq!(name, "App 730");
    // Store failure with CLI prompt closure -> prompt response.
    let prompts: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let prompt = |question: &str| {
        prompts.borrow_mut().push(question.to_string());
        "Manual Name".to_string()
    };
    let name = resolve_game_name("999", &local_miss, &failing, &logger, Some(&prompt));
    assert_eq!(name, "Manual Name");
    assert_eq!(
        prompts.borrow().as_slice(),
        ["Request failed. Type the name of the game: "]
    );
    // Store payload missing the name also falls back.
    let no_name = FakeHttp::new().route(store_url, 200, json!({"730": {"data": {}}}).to_string());
    let name = resolve_game_name("730", &local_miss, &no_name, &logger, None);
    assert_eq!(name, "App 730");
}

#[test]
fn download_to_path_writes_file_and_reports_failures() {
    let tmp = TempDir::new("hu-path");
    let dest = tmp.path().join("nested").join("file.bin");
    let log: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let logger = |line: &str| log.borrow_mut().push(line.to_string());
    let http = FakeHttp::new()
        .route("https://example.test/good", 200, b"PAYLOAD".to_vec())
        .route("https://example.test/404", 404, "");
    let ok = download_to_path(
        &http,
        "https://example.test/good",
        &dest,
        &[("x-test", "1")],
        Some(DEFAULT_DOWNLOAD_TIMEOUT_SECS),
        &logger,
    );
    assert!(ok);
    assert_eq!(fs::read(&dest).unwrap(), b"PAYLOAD");
    let request = &http.requests()[0];
    assert_eq!(request.timeout_ms, Some(60_000));
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "x-test" && v == "1")
    );
    // None timeout sends no timeout override.
    let dest2 = tmp.path().join("file2.bin");
    let http_none = FakeHttp::new().route("https://example.test/good", 200, "x".to_string());
    assert!(download_to_path(
        &http_none,
        "https://example.test/good",
        &dest2,
        &[],
        None,
        &logger
    ));
    assert_eq!(http_none.requests()[0].timeout_ms, None);
    // HTTP error returns false and logs.
    let dest3 = tmp.path().join("never.bin");
    assert!(!download_to_path(
        &http,
        "https://example.test/404",
        &dest3,
        &[],
        Some(5.0),
        &logger
    ));
    assert!(!dest3.exists());
    assert!(
        log.borrow()
            .iter()
            .any(|line| line.starts_with("Download error:"))
    );
    // Transport error returns false.
    let empty = FakeHttp::new();
    assert!(!download_to_path(
        &empty,
        "https://example.test/none",
        &dest3,
        &[],
        Some(5.0),
        &logger
    ));
    assert!(
        log.borrow()
            .iter()
            .any(|line| line.contains("http request failed"))
    );
}

#[test]
fn download_to_bytes_handles_success_and_errors() {
    let log: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let logger = |line: &str| log.borrow_mut().push(line.to_string());
    let http = FakeHttp::new()
        .route("https://example.test/data", 200, b"BLOB".to_vec())
        .route("https://example.test/508", 508, "");
    let bytes = download_to_bytes(&http, "https://example.test/data", &[], &[]);
    assert_eq!(bytes.as_deref(), Some(&b"BLOB"[..]));
    assert_eq!(http.requests()[0].timeout_ms, Some(120_000));
    assert!(download_to_bytes(&http, "https://example.test/508", &[], &[]).is_none());
    assert!(download_to_bytes(&FakeHttp::new(), "https://example.test/none", &[], &[]).is_none());
    // Params are appended to the URL.
    let http_params = FakeHttp::new().route(
        "https://example.test/data?name=a+b&id=7",
        200,
        b"P".to_vec(),
    );
    assert_eq!(
        download_to_bytes(
            &http_params,
            "https://example.test/data",
            &[],
            &[("name", "a b"), ("id", "7")]
        )
        .as_deref(),
        Some(&b"P"[..])
    );
    let _ = (&logger, &log);
}
