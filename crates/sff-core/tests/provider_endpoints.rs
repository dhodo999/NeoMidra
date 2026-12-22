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

//! Tests for the high-level provider wrappers (`get_ryuu`, `get_hubcap`,
//! `get_depotbox`) in `sff/lua/endpoints.py`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use common::{FakeHttp, TempDir, zip_bytes};
use serde_json::json;
use sff_core::endpoints::{
    FetchOutcome, LuaFetchContext, get_depotbox, get_hubcap, get_ryuu, get_ryuu_session,
    parse_app_branches, ryuu_download_session, ryuu_request_branch,
    ryuu_request_branch_with_session,
};

fn lua_zip() -> Vec<u8> {
    zip_bytes(&[(
        "730.lua",
        b"addappid(730)\naddappid(100, 1, \"K\")\nsetManifestid(100, \"500\")\n",
    )])
}

fn context<'a>(
    client: &'a dyn sff_core::http::HttpClient,
    dest: &'a Path,
    depotcache: Option<&'a Path>,
    staging: Option<&'a Path>,
) -> LuaFetchContext<'a> {
    LuaFetchContext {
        client,
        dest,
        depotcache,
        staging,
    }
}

fn manifest_seed_routes(http: FakeHttp) -> FakeHttp {
    http.route_prefix(
        "https://raw.githubusercontent.com/qwe213312/k25FCdfEOoEJ42S6",
        200,
        b"manifest-bytes".to_vec(),
    )
}

#[test]
fn get_ryuu_saves_lua_seeds_manifests_and_sends_key_header() {
    let tmp = TempDir::new("pe-ryuu");
    let dest = tmp.path().join("lua");
    let depotcache = tmp.path().join("depotcache");
    let staging = tmp.path().join("staging");
    let http = manifest_seed_routes(FakeHttp::new().route_prefix(
        "https://generator.ryuu.lol/api/download/730",
        200,
        lua_zip(),
    ));
    let ctx = context(&http, &dest, Some(&depotcache), Some(&staging));
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let outcome = get_ryuu(
        &ctx,
        "730",
        true,
        "PREMIUM",
        Some("beta"),
        Some("ZIP"),
        &log,
    );
    let FetchOutcome::Found(path) = outcome else {
        panic!("expected Found, got {outcome:?}");
    };
    assert_eq!(path, dest.join("730.lua"));
    assert!(fs::read_to_string(&path).unwrap().contains("addappid(730)"));
    assert_eq!(
        fs::read(depotcache.join("100_500.manifest")).unwrap(),
        b"manifest-bytes"
    );
    assert_eq!(
        fs::read(staging.join("100_500.manifest")).unwrap(),
        b"manifest-bytes"
    );
    let request = &http.requests()[0];
    assert_eq!(
        request.url,
        "https://generator.ryuu.lol/api/download/730?branch=beta"
    );
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "X-Auth-Key" && v == "PREMIUM")
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "[OK] Ryuu: Downloaded Lua for 730")
    );

    // Reseller key with file_type=lua uses the old endpoint and raw body.
    let http_old = manifest_seed_routes(FakeHttp::new().route_prefix(
        "https://generator.ryuu.lol/resellerlua",
        200,
        b"-- raw lua\naddappid(730)\nsetManifestid(100, \"500\")\n".to_vec(),
    ));
    let dest2 = tmp.path().join("lua2");
    let ctx2 = context(&http_old, &dest2, None, None);
    let outcome = get_ryuu(&ctx2, "730", false, "RESELLER", None, Some("lua"), &log);
    assert!(matches!(outcome, FetchOutcome::Found(_)));
    let request = &http_old.requests()[0];
    assert!(
        request
            .url
            .starts_with("https://generator.ryuu.lol/resellerlua?")
    );
    assert!(request.url.contains("appid=730"));
    assert!(request.url.contains("auth_code=RESELLER"));
}

#[test]
fn get_ryuu_orders_endpoints_and_maps_not_found() {
    let tmp = TempDir::new("pe-ryuu2");
    let dest = tmp.path().join("lua");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    // Premium: new endpoint 404 -> NOT_FOUND without touching old endpoint.
    let http_nf =
        FakeHttp::new().route_prefix("https://generator.ryuu.lol/api/download/730", 404, "");
    let ctx = context(&http_nf, &dest, None, None);
    assert_eq!(
        get_ryuu(&ctx, "730", true, "KEY", None, None, &log),
        FetchOutcome::NotFound
    );
    assert_eq!(http_nf.request_count(), 1);
    assert!(logs
        .borrow()
        .iter()
        .any(|line| line == "Ryuu: App 730 is not available from this source (branch: public)."));

    // Reseller: old endpoint fails (500), new endpoint 404 -> NOT_FOUND.
    let http_fallback = FakeHttp::new()
        .route_prefix("https://generator.ryuu.lol/secure_download", 500, "")
        .route_prefix("https://generator.ryuu.lol/api/download/730", 404, "");
    let ctx = context(&http_fallback, &dest, None, None);
    assert_eq!(
        get_ryuu(&ctx, "730", false, "KEY", None, None, &log),
        FetchOutcome::NotFound
    );
    assert_eq!(http_fallback.request_count(), 2);

    // Reseller: old fails, new succeeds.
    let http_ok = manifest_seed_routes(
        FakeHttp::new()
            .route_prefix("https://generator.ryuu.lol/secure_download", 500, "")
            .route_prefix(
                "https://generator.ryuu.lol/api/download/730",
                200,
                lua_zip(),
            ),
    );
    let ctx = context(&http_ok, &dest, None, None);
    assert!(matches!(
        get_ryuu(&ctx, "730", false, "KEY", None, None, &log),
        FetchOutcome::Found(_)
    ));
    // old fail + new ok (no depotcache -> no manifest seeding).
    assert_eq!(http_ok.request_count(), 2);

    // Both endpoints fail -> Failed.
    let http_fail = FakeHttp::new().route_prefix("https://generator.ryuu.lol", 500, "");
    let ctx = context(&http_fail, &dest, None, None);
    assert_eq!(
        get_ryuu(&ctx, "730", true, "KEY", None, None, &log),
        FetchOutcome::Failed
    );
    // Invalid app id and empty key.
    let http_empty = FakeHttp::new();
    let ctx = context(&http_empty, &dest, None, None);
    assert_eq!(
        get_ryuu(&ctx, "abc", false, "KEY", None, None, &log),
        FetchOutcome::Failed
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Invalid App ID: 'abc'")
    );
    assert_eq!(
        get_ryuu(&ctx, "730", false, "  ", None, None, &log),
        FetchOutcome::Failed
    );
    assert_eq!(http_empty.request_count(), 0);
}

#[test]
fn ryuu_session_downloads_with_cookie_and_extracts_manifests() {
    let tmp = TempDir::new("pe-ryuu-session");
    let dest = tmp.path().join("lua");
    let depotcache = tmp.path().join("depotcache");
    let staging = tmp.path().join("staging");
    let http = manifest_seed_routes(FakeHttp::new().route_prefix(
        "https://generator.ryuu.lol/api/download/730",
        200,
        lua_zip(),
    ));
    let ctx = context(&http, &dest, Some(&depotcache), Some(&staging));
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let outcome = get_ryuu_session(
        &ctx,
        "730",
        "SESSION-COOKIE",
        Some("beta"),
        Some("zip"),
        &log,
    );
    let FetchOutcome::Found(path) = outcome else {
        panic!("expected Found, got {outcome:?}");
    };
    assert_eq!(path, dest.join("730.lua"));
    assert!(fs::read_to_string(&path).unwrap().contains("addappid(730)"));
    assert_eq!(
        fs::read(depotcache.join("100_500.manifest")).unwrap(),
        b"manifest-bytes"
    );
    assert_eq!(
        fs::read(staging.join("100_500.manifest")).unwrap(),
        b"manifest-bytes"
    );
    let request = &http.requests()[0];
    assert!(
        request
            .url
            .starts_with("https://generator.ryuu.lol/api/download/730?")
    );
    assert!(request.url.contains("branch=beta"));
    assert!(request.url.contains("file_type=manifest"));
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "Cookie" && v == "session=SESSION-COOKIE")
    );
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "Referer" && v == "https://generator.ryuu.lol/")
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "[OK] Ryuu: Downloaded Lua for 730")
    );
}

#[test]
fn ryuu_session_lua_requires_cookie_and_maps_not_found() {
    let tmp = TempDir::new("pe-ryuu-session2");
    let dest = tmp.path().join("lua");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    let http_lua = FakeHttp::new().route_prefix(
        "https://generator.ryuu.lol/api/download/730",
        200,
        b"-- raw lua
addappid(730)
"
        .to_vec(),
    );
    let _ctx = context(&http_lua, &dest, None, None);
    assert_eq!(
        ryuu_download_session(
            &http_lua,
            "730",
            "COOKIE",
            Some("public"),
            "lua",
            None,
            None
        ),
        FetchOutcome::Found(
            b"-- raw lua
addappid(730)
"
            .to_vec()
        )
    );
    let request = &http_lua.requests()[0];
    assert!(request.url.contains("file_type=lua"));
    assert!(!request.url.contains("branch="));
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "Cookie" && v == "session=COOKIE")
    );

    let http_nf =
        FakeHttp::new().route_prefix("https://generator.ryuu.lol/api/download/730", 404, "");
    let ctx_nf = context(&http_nf, &dest, None, None);
    assert_eq!(
        get_ryuu_session(&ctx_nf, "730", "COOKIE", None, None, &log),
        FetchOutcome::NotFound
    );
    assert!(logs
        .borrow()
        .iter()
        .any(|line| line == "Ryuu: App 730 is not available from this source (branch: public)."));

    let http_empty = FakeHttp::new();
    let ctx_empty = context(&http_empty, &dest, None, None);
    assert_eq!(
        get_ryuu_session(&ctx_empty, "730", "  ", None, None, &log),
        FetchOutcome::Failed
    );
    assert_eq!(
        get_ryuu_session(&ctx_empty, "abc", "COOKIE", None, None, &log),
        FetchOutcome::Failed
    );
    assert_eq!(http_empty.request_count(), 0);

    let http_forbidden = manifest_seed_routes(FakeHttp::new().route_prefix(
        "https://generator.ryuu.lol/api/download/730",
        403,
        "",
    ));
    let ctx_forbidden = context(&http_forbidden, &dest, None, None);
    assert_eq!(
        get_ryuu_session(&ctx_forbidden, "730", "COOKIE", None, None, &log),
        FetchOutcome::Failed
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Discord session"))
    );
}

#[test]
fn ryuu_session_can_request_branch() {
    let http = FakeHttp::new().route_with_headers(
        "https://generator.ryuu.lol/requestbranch?appid=730&branch=beta",
        200,
        &[("X-Test", "1")],
        b"{\"message\":\"Requested\"}".to_vec(),
    );
    assert_eq!(
        ryuu_request_branch_with_session(&http, "730", "beta", "COOKIE"),
        Ok("Requested".to_string())
    );
    let request = &http.requests()[0];
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "Cookie" && v == "session=COOKIE")
    );
    assert!(!request.headers.iter().any(|(k, _)| k == "X-Auth-Key"));
    assert_eq!(
        ryuu_request_branch_with_session(&FakeHttp::new(), "730", "beta", " "),
        Err("No Ryuu Discord session saved. Log in in Settings.".to_string())
    );
}

#[test]
fn get_hubcap_checks_stats_downloads_zip_and_handles_html() {
    let tmp = TempDir::new("pe-hub");
    let dest = tmp.path().join("lua");
    let depotcache = tmp.path().join("depotcache");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let stats_ok =
        json!({"daily_usage": 1, "daily_limit": 10, "can_make_requests": true}).to_string();

    let http = manifest_seed_routes(
        FakeHttp::new()
            .route(
                "https://hubcapmanifest.com/api/v1/user/stats",
                200,
                stats_ok.clone(),
            )
            .route(
                "https://hubcapmanifest.com/api/v1/manifest/730",
                200,
                lua_zip(),
            ),
    );
    let ctx = context(&http, &dest, Some(&depotcache), None);
    let outcome = get_hubcap(&ctx, "730", "smmKEY", &log);
    let FetchOutcome::Found(path) = outcome else {
        panic!("expected Found, got {outcome:?}");
    };
    assert!(fs::read_to_string(&path).unwrap().contains("addappid(730)"));
    assert!(depotcache.join("100_500.manifest").exists());
    let stats_request = &http.requests()[0];
    assert_eq!(
        stats_request.url,
        "https://hubcapmanifest.com/api/v1/user/stats"
    );
    assert!(
        stats_request
            .headers
            .iter()
            .any(|(k, v)| k == "Authorization" && v == "Bearer smmKEY")
    );
    let manifest_request = &http.requests()[1];
    assert_eq!(
        manifest_request.url,
        "https://hubcapmanifest.com/api/v1/manifest/730"
    );

    // Invalid app / empty key.
    let empty = FakeHttp::new();
    let ctx_empty = context(&empty, &dest, None, None);
    assert_eq!(get_hubcap(&ctx_empty, "x", "k", &log), FetchOutcome::Failed);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Invalid App ID: 'x'")
    );
    assert_eq!(
        get_hubcap(&ctx_empty, "730", "", &log),
        FetchOutcome::Failed
    );
    assert_eq!(empty.request_count(), 0);

    // 401 invalid key.
    let http_401 = FakeHttp::new().route("https://hubcapmanifest.com/api/v1/user/stats", 401, "");
    let ctx_401 = context(&http_401, &dest, None, None);
    assert_eq!(
        get_hubcap(&ctx_401, "730", "bad", &log),
        FetchOutcome::Failed
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "\nHubcap API key is invalid or expired.")
    );

    // Daily limit exceeded.
    let http_limit = FakeHttp::new().route(
        "https://hubcapmanifest.com/api/v1/user/stats",
        200,
        json!({"daily_usage": 5, "daily_limit": 10, "can_make_requests": false}).to_string(),
    );
    let ctx_limit = context(&http_limit, &dest, None, None);
    assert_eq!(
        get_hubcap(&ctx_limit, "730", "k", &log),
        FetchOutcome::Failed
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Daily limit exceeded! You used 5/10")
    );

    // Stats non-200 error.
    let http_err = FakeHttp::new().route(
        "https://hubcapmanifest.com/api/v1/user/stats",
        503,
        json!({"detail": "down"}).to_string(),
    );
    let ctx_err = context(&http_err, &dest, None, None);
    assert_eq!(get_hubcap(&ctx_err, "730", "k", &log), FetchOutcome::Failed);

    // HTML page not found -> NotFound.
    let http_html_nf = FakeHttp::new()
        .route(
            "https://hubcapmanifest.com/api/v1/user/stats",
            200,
            stats_ok.clone(),
        )
        .route(
            "https://hubcapmanifest.com/api/v1/manifest/730",
            200,
            "<!DOCTYPE html><html><body>Page not found</body></html>",
        );
    let ctx_nf = context(&http_html_nf, &dest, None, None);
    assert_eq!(
        get_hubcap(&ctx_nf, "730", "k", &log),
        FetchOutcome::NotFound
    );
    assert!(logs.borrow().iter().any(|line| line
        == "Hubcap: app 730 is not in the Hubcap database. Try Ryuu or Free Providers for this game."));

    // HTML challenge -> Failed with HTML message.
    let http_html = FakeHttp::new()
        .route(
            "https://hubcapmanifest.com/api/v1/user/stats",
            200,
            stats_ok.clone(),
        )
        .route(
            "https://hubcapmanifest.com/api/v1/manifest/730",
            200,
            "<html>Cloudflare challenge</html>",
        );
    let ctx_html = context(&http_html, &dest, None, None);
    assert_eq!(
        get_hubcap(&ctx_html, "730", "k", &log),
        FetchOutcome::Failed
    );
    assert!(logs.borrow().iter().any(|line| line
        == "Hubcap returned an HTML page instead of a Lua zip (rate limit, Cloudflare challenge, or service down). Try again in a minute or pick a different provider."));

    // JSON/bad body -> Failed.
    let http_bad = FakeHttp::new()
        .route(
            "https://hubcapmanifest.com/api/v1/user/stats",
            200,
            stats_ok,
        )
        .route(
            "https://hubcapmanifest.com/api/v1/manifest/730",
            200,
            "{\"detail\":\"nope\"}",
        );
    let ctx_bad = context(&http_bad, &dest, None, None);
    assert_eq!(get_hubcap(&ctx_bad, "730", "k", &log), FetchOutcome::Failed);
}

#[test]
fn get_depotbox_saves_lua_and_maps_statuses() {
    let tmp = TempDir::new("pe-db");
    let dest = tmp.path().join("lua");
    let depotcache = tmp.path().join("depotcache");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let http = manifest_seed_routes(FakeHttp::new().route(
        "https://depotbox.org/api/direct-lua?appid=730",
        200,
        "-- lua\naddappid(730)\nsetManifestid(100, \"500\")\n",
    ));
    let ctx = context(&http, &dest, Some(&depotcache), None);
    let outcome = get_depotbox(&ctx, "730", "KEY123", &log);
    let FetchOutcome::Found(path) = outcome else {
        panic!("expected Found, got {outcome:?}");
    };
    assert_eq!(path, dest.join("730.lua"));
    assert!(fs::read_to_string(&path).unwrap().starts_with("-- lua"));
    assert!(depotcache.join("100_500.manifest").exists());
    let request = &http.requests()[0];
    assert!(
        request
            .headers
            .iter()
            .any(|(k, v)| k == "X-API-Key" && v == "KEY123")
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "[OK] DepotBox: Downloaded Lua for 730")
    );

    let empty = FakeHttp::new();
    let ctx_empty = context(&empty, &dest, None, None);
    assert_eq!(
        get_depotbox(&ctx_empty, "abc", "k", &log),
        FetchOutcome::Failed
    );
    assert_eq!(
        get_depotbox(&ctx_empty, "730", "", &log),
        FetchOutcome::Failed
    );
    assert_eq!(empty.request_count(), 0);

    let http_404 = FakeHttp::new().route("https://depotbox.org/api/direct-lua?appid=730", 404, "");
    let ctx_404 = context(&http_404, &dest, None, None);
    assert_eq!(
        get_depotbox(&ctx_404, "730", "k", &log),
        FetchOutcome::NotFound
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "DepotBox: No depot keys for App 730. Try another provider.")
    );

    let http_401 = FakeHttp::new().route("https://depotbox.org/api/direct-lua?appid=730", 401, "");
    let ctx_401 = context(&http_401, &dest, None, None);
    assert_eq!(
        get_depotbox(&ctx_401, "730", "k", &log),
        FetchOutcome::Failed
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "DepotBox: Invalid API key.")
    );

    let http_junk = FakeHttp::new().route(
        "https://depotbox.org/api/direct-lua?appid=730",
        200,
        "not lua",
    );
    let ctx_junk = context(&http_junk, &dest, None, None);
    assert_eq!(
        get_depotbox(&ctx_junk, "730", "k", &log),
        FetchOutcome::Failed
    );
}

#[test]
fn parse_app_branches_and_request_ryuu_branch() {
    let info = json!({
        "depots": {
            "branches": {
                "beta": {"buildid": "222", "description": "Beta", "pwdrequired": true},
                "public": {"buildid": "111"},
                "alpha": "ignored"
            }
        }
    });
    let branches = parse_app_branches(&info);
    assert_eq!(branches.len(), 2);
    assert_eq!(branches[0].name, "public");
    assert_eq!(branches[0].buildid, "111");
    assert!(!branches[0].password_required);
    assert_eq!(branches[1].name, "beta");
    assert_eq!(branches[1].description, "Beta");
    assert!(branches[1].password_required);
    assert!(parse_app_branches(&json!({})).is_empty());

    let http = FakeHttp::new().route(
        "https://generator.ryuu.lol/requestbranch?appid=730&branch=beta",
        200,
        r#"{"message":"Branch requested"}"#,
    );
    assert_eq!(
        ryuu_request_branch(&http, "730", "beta", "PREMIUM"),
        Ok("Branch requested".to_string())
    );
    let request = &http.requests()[0];
    assert!(
        request
            .headers
            .iter()
            .any(|(key, value)| key == "X-Auth-Key" && value == "PREMIUM")
    );
    assert_eq!(
        ryuu_request_branch(&http, "730", "beta", ""),
        Err("No Ryuu premium API key set. Add it in Settings.".to_string())
    );
    let error = FakeHttp::new().route(
        "https://generator.ryuu.lol/requestbranch?appid=730&branch=beta",
        404,
        "missing",
    );
    let message = ryuu_request_branch(&error, "730", "beta", "PREMIUM").unwrap_err();
    assert!(message.starts_with("HTTP 404:"), "{message}");
    let default_msg = FakeHttp::new().route(
        "https://generator.ryuu.lol/requestbranch?appid=730&branch=beta",
        200,
        "{}",
    );
    assert_eq!(
        ryuu_request_branch(&default_msg, "730", "beta", "PREMIUM"),
        Ok("OK".to_string())
    );
}
