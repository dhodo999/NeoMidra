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

//! Tests for `sff/lumacore/lumacore_setup.py`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::{FakeHttp, TempDir, zip_bytes};
use serde_json::json;
use sff_core::hashing::sha256_hex;
use sff_core::lumacore_setup::{
    LUMACORE_RELEASE_API, PATTERN_REPO_RAW, check_for_lumacore_update, deactivate_lumacore_with,
    dll_name_match, download_pattern_body, extract_dlls_from_zip_bytes, fetch_latest_release_tag,
    fetch_release_asset, get_installed_lumacore_version, install_lumacore_with, lc_version_parts,
    looks_like_pattern_toml, migrate_legacy_marker, normalise_lc_version,
    prewarm_lumacore_patterns, prewarm_pattern_cache_if_missing,
    remember_installed_lumacore_version, reset_lumacore_files, run_gl_cleanup, sha256_file,
    stitch_gitflic_body, write_pattern_cache,
};

fn touch(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn marker_migration_and_cleanup_and_reset() {
    let dir = TempDir::new("lc_gl");
    let steam = dir.path();
    let legacy = steam.join("lumacore").join(".gl_cleaned");
    touch(&legacy, b"");
    touch(&steam.join("lumacore").join("status.json"), b"{}");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    assert!(migrate_legacy_marker(steam, Some(&log)));
    assert!(steam.join(".steamidra_gl_cleaned").exists());
    assert!(!legacy.exists());
    assert!(steam.join("lumacore").is_dir());
    assert!(!migrate_legacy_marker(steam, Some(&log)));

    let dir2 = TempDir::new("lc_marker_empty");
    touch(&dir2.path().join("lumacore").join(".gl_cleaned"), b"");
    assert!(migrate_legacy_marker(dir2.path(), None));
    assert!(!dir2.path().join("lumacore").exists());

    let gl = TempDir::new("lc_gl_clean");
    touch(&gl.path().join("GreenLuma_2025_x64.dll"), b"x");
    touch(&gl.path().join("DLLInjector.exe"), b"x");
    touch(&gl.path().join("AppList").join("a.txt"), b"x");
    touch(&gl.path().join("GreenLuma2025_Files").join("b.txt"), b"x");
    touch(&gl.path().join("bin").join("x86launcher.exe"), b"x");
    touch(&gl.path().join("keep.txt"), b"keep");
    logs.borrow_mut().clear();
    run_gl_cleanup(gl.path(), Some(&log));
    assert!(!gl.path().join("GreenLuma_2025_x64.dll").exists());
    assert!(!gl.path().join("DLLInjector.exe").exists());
    assert!(!gl.path().join("AppList").exists());
    assert!(!gl.path().join("GreenLuma2025_Files").exists());
    assert!(!gl.path().join("bin").join("x86launcher.exe").exists());
    assert!(gl.path().join("keep.txt").exists());
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Removed GreenLuma_2025_x64.dll")
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Removed folder AppList/")
    );

    let lc = TempDir::new("lc_reset");
    touch(&lc.path().join("xinput1_4.dll"), b"x");
    touch(&lc.path().join("LumaCore.dll"), b"x");
    touch(&lc.path().join("LumaCorePayload.dll"), b"x");
    touch(&lc.path().join("dwmapi.dll"), b"x");
    touch(&lc.path().join("bin").join("lcoverlay.dll"), b"x");
    logs.borrow_mut().clear();
    reset_lumacore_files(lc.path(), Some(&log));
    for name in [
        "xinput1_4.dll",
        "LumaCore.dll",
        "LumaCorePayload.dll",
        "dwmapi.dll",
    ] {
        assert!(!lc.path().join(name).exists());
    }
    assert!(!lc.path().join("bin").join("lcoverlay.dll").exists());
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Removed old bin/lcoverlay.dll")
    );
}

#[test]
fn dll_match_zip_extract_and_sha256() {
    let names = vec![
        "sub/LumaCore.dll".to_string(),
        "xinput1_4.DLL".to_string(),
        "dir/LumaCorePayload.dll".to_string(),
    ];
    assert_eq!(
        dll_name_match(&names, "lumacore.dll").as_deref(),
        Some("sub/LumaCore.dll")
    );
    assert_eq!(
        dll_name_match(&names, "xinput1_4.dll").as_deref(),
        Some("xinput1_4.DLL")
    );
    assert_eq!(dll_name_match(&names, "missing.dll"), None);

    let dir = TempDir::new("lc_zip");
    let bytes = zip_bytes(&[
        ("sub/xinput1_4.dll", b"proxy"),
        ("LumaCore.dll", b"core"),
        ("extra/LumaCorePayload.dll", b"payload"),
        ("dwmapi.dll", b"legacy"),
    ]);
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    assert!(extract_dlls_from_zip_bytes(&bytes, dir.path(), &log));
    assert_eq!(
        fs::read(dir.path().join("xinput1_4.dll")).unwrap(),
        b"proxy"
    );
    assert_eq!(fs::read(dir.path().join("LumaCore.dll")).unwrap(), b"core");
    assert_eq!(
        fs::read(dir.path().join("LumaCorePayload.dll")).unwrap(),
        b"payload"
    );
    assert!(!dir.path().join("dwmapi.dll").exists());
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Installed LumaCore.dll")
    );

    let incomplete = zip_bytes(&[("LumaCore.dll", b"core")]);
    let dir2 = TempDir::new("lc_zip_missing");
    assert!(!extract_dlls_from_zip_bytes(&incomplete, dir2.path(), &log));

    let file = dir.path().join("hash.bin");
    fs::write(&file, b"hello").unwrap();
    assert_eq!(sha256_file(&file).unwrap(), sha256_hex(b"hello"));
}

#[test]
fn pattern_toml_helpers_and_cache_write() {
    assert!(!looks_like_pattern_toml("short", "steamclient"));
    assert!(looks_like_pattern_toml("rva = 1\nsig = 2\n", "steamclient"));
    assert!(!looks_like_pattern_toml("rva = 1\nnote = 22\n", "steamui"));
    assert!(looks_like_pattern_toml(
        "interface_id = 1\nfuncHash = 2\n",
        "steamclientipc"
    ));
    assert!(!looks_like_pattern_toml(
        "rva = 1\nsig = 2\n",
        "steamclientipc"
    ));

    assert_eq!(
        stitch_gitflic_body(
            &json!({"blobLines": [{"body": "a"}, {"x": 1}, "skip", {"body": "b"}]})
        ),
        "a\n\nb"
    );
    assert_eq!(stitch_gitflic_body(&json!({"blobLines": "bad"})), "");
    assert_eq!(stitch_gitflic_body(&json!(null)), "");

    let dir = TempDir::new("lc_pattern_write");
    let target = dir.path().join("pattern").join("abc.toml");
    write_pattern_cache(&target, "rva=1\nsig=2\n").unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "rva=1\nsig=2\n");
    assert!(!target.with_file_name("abc.toml.tmp").exists());
}

#[test]
fn download_pattern_body_handles_absent_ok_and_error() {
    let http_ok = FakeHttp::new().route(
        &format!("{PATTERN_REPO_RAW}/steamclient/hash1.toml"),
        200,
        "rva = 1\nsig = 2\n",
    );
    let (body, reason) = download_pattern_body(&http_ok, "steamclient", "hash1", "steamclient");
    assert_eq!(reason, "ok");
    assert_eq!(body.as_deref(), Some("rva = 1\nsig = 2\n"));
    let req = &http_ok.requests()[0];
    assert!(
        req.headers
            .iter()
            .any(|(k, v)| k == "Cache-Control" && v == "no-cache")
    );

    let http_404 = FakeHttp::new().route(
        &format!("{PATTERN_REPO_RAW}/steamui/hash2.toml"),
        404,
        "missing",
    );
    let (body, reason) = download_pattern_body(&http_404, "steamui", "hash2", "steamui");
    assert_eq!(reason, "absent");
    assert!(body.is_none());

    let http_invalid = FakeHttp::new().route(
        &format!("{PATTERN_REPO_RAW}/steamui/hash3.toml"),
        200,
        "not toml",
    );
    let (body, reason) = download_pattern_body(&http_invalid, "steamui", "hash3", "steamui");
    assert_eq!(reason, "error");
    assert!(body.is_none());

    let http_none = FakeHttp::new();
    let (_, reason) = download_pattern_body(&http_none, "steamui", "h", "");
    assert_eq!(reason, "error");
}

#[test]
fn prewarm_patterns_writes_missing_and_marks_absent() {
    let dir = TempDir::new("lc_prewarm");
    let steam = dir.path();
    touch(&steam.join("steamclient64.dll"), b"client-bytes");
    touch(&steam.join("steamui.dll"), b"ui-bytes");
    let client_hash = sha256_hex(b"client-bytes");
    let ui_hash = sha256_hex(b"ui-bytes");
    let cache_root = steam.join("lumacore").join("pattern");
    touch(&cache_root.join(format!("{client_hash}.toml")), b"existing");

    let http = FakeHttp::new()
        .route(
            &format!("{PATTERN_REPO_RAW}/steamui/{ui_hash}.toml"),
            200,
            "rva = 1\nsig = 2\n",
        )
        .route(
            &format!("{PATTERN_REPO_RAW}/steamclientipc/{client_hash}.toml"),
            404,
            "missing",
        );
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let (all_ready, wrote, absent) = prewarm_lumacore_patterns(steam, Some(&log), &http);
    assert!(!all_ready);
    assert_eq!(wrote, 1);
    assert!(absent.contains("steamclient IPC"));
    assert_eq!(
        fs::read_to_string(cache_root.join(format!("{ui_hash}.toml"))).unwrap(),
        "rva = 1\nsig = 2\n"
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Pattern cache ready for steamclient"))
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Pattern cache prewarmed for steamui"))
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Pattern cache prewarm missed for steamclient IPC"))
    );

    let dir2 = TempDir::new("lc_prewarm_skip");
    let http2 = FakeHttp::new();
    let (ready, wrote, absent) = prewarm_pattern_cache_if_missing(None, &http2);
    assert!(ready && wrote == 0 && absent.is_empty());
    let (ready, wrote, absent) = prewarm_pattern_cache_if_missing(Some(dir2.path()), &http2);
    assert!(ready && wrote == 0 && absent.is_empty());
    assert_eq!(http2.request_count(), 0);
}

#[test]
fn release_asset_selection_prefers_variant_and_skips_source() {
    let payload = json!({
        "assets": [
            {"name": "Source code (zip)", "browser_download_url": "https://src"},
            {"name": "release-v8.zip", "browser_download_url": "https://loose"},
            {"name": "debug.zip", "browser_download_url": "https://debug"},
            {"name": "release.zip", "browser_download_url": "https://primary"}
        ]
    });
    assert_eq!(
        fetch_release_asset(&payload, "release"),
        Some(("https://primary".to_string(), "release.zip".to_string()))
    );
    assert_eq!(
        fetch_release_asset(&payload, "debug"),
        Some(("https://debug".to_string(), "debug.zip".to_string()))
    );
    let no_primary = json!({
        "assets": [
            {"name": "Source code (zip)", "browser_download_url": "https://src"},
            {"name": "release-v8.zip", "browser_download_url": "https://loose"}
        ]
    });
    assert_eq!(
        fetch_release_asset(&no_primary, "release"),
        Some(("https://loose".to_string(), "release-v8.zip".to_string()))
    );
    assert_eq!(
        fetch_release_asset(&no_primary, "weird"),
        Some(("https://loose".to_string(), "release-v8.zip".to_string()))
    );
    let only_source = json!({
        "assets": [{"name": "Source code (zip)", "browser_download_url": "https://src"}]
    });
    assert_eq!(fetch_release_asset(&only_source, "release"), None);
    assert_eq!(fetch_release_asset(&json!({}), "release"), None);
}

#[test]
fn version_normalisation_parts_and_release_tag_fetch() {
    assert_eq!(normalise_lc_version("  LumaCore v4 "), "V4");
    assert_eq!(normalise_lc_version("V37"), "V37");
    assert_eq!(normalise_lc_version("lumaCore V12.3"), "V12.3");
    assert_eq!(normalise_lc_version(""), "");
    assert_eq!(normalise_lc_version("release"), "release");
    assert_eq!(lc_version_parts("V4"), vec![4]);
    assert_eq!(lc_version_parts("v1.2.3"), vec![1, 2, 3]);
    assert_eq!(lc_version_parts("LumaCore V37"), vec![37]);
    assert_eq!(lc_version_parts("bad"), Vec::<u64>::new());
    assert_eq!(lc_version_parts("V1.x"), Vec::<u64>::new());

    let http_tag = FakeHttp::new().route(
        LUMACORE_RELEASE_API,
        200,
        r#"{"tag_name":"V38","name":"LumaCore V38"}"#,
    );
    assert_eq!(fetch_latest_release_tag(&http_tag), Some("V38".to_string()));
    assert!(
        http_tag.requests()[0]
            .headers
            .iter()
            .any(|(k, v)| k == "Accept" && v == "application/vnd.github+json")
    );

    let http_name = FakeHttp::new().route(
        LUMACORE_RELEASE_API,
        200,
        r#"{"tag_name":"","name":"LumaCore V39"}"#,
    );
    assert_eq!(
        fetch_latest_release_tag(&http_name),
        Some("V39".to_string())
    );
    let http_fail = FakeHttp::new().route(LUMACORE_RELEASE_API, 500, "err");
    assert_eq!(fetch_latest_release_tag(&http_fail), None);
    let http_bad = FakeHttp::new().route(LUMACORE_RELEASE_API, 200, "not json");
    assert_eq!(fetch_latest_release_tag(&http_bad), None);
}

#[test]
fn installed_version_and_update_check_cache_logic() {
    let dir = TempDir::new("lc_version");
    let steam = dir.path();
    assert_eq!(get_installed_lumacore_version(steam, Some("V4")), "");
    touch(&steam.join("xinput1_4.dll"), b"x");
    touch(&steam.join("LumaCore.dll"), b"x");
    touch(&steam.join("LumaCorePayload.dll"), b"x");
    assert_eq!(get_installed_lumacore_version(steam, Some(" v4 ")), "V4");
    assert_eq!(get_installed_lumacore_version(steam, None), "");
    touch(
        &steam.join("lumacore").join("status.json"),
        br#"{"lumacore_version":"LumaCore V12"}"#,
    );
    assert_eq!(get_installed_lumacore_version(steam, None), "V12");
    let captured = RefCell::new(String::new());
    remember_installed_lumacore_version(" v13 ", &|value| {
        *captured.borrow_mut() = value.to_string();
    });
    assert_eq!(captured.borrow().as_str(), "V13");

    let settings: RefCell<BTreeMap<String, String>> = RefCell::new(BTreeMap::from([
        ("lumacore_latest_version".to_string(), "V37".to_string()),
        ("lumacore_last_check".to_string(), "1000".to_string()),
        ("lumacore_installed_version".to_string(), "V36".to_string()),
    ]));
    let get = |key: &str| settings.borrow().get(key).cloned().unwrap_or_default();
    let set = |key: &str, value: &str| {
        settings
            .borrow_mut()
            .insert(key.to_string(), value.to_string());
    };
    let fetch_called = RefCell::new(0usize);
    let fetch_tag = || -> Option<String> {
        *fetch_called.borrow_mut() += 1;
        Some("V38".to_string())
    };

    let cached = check_for_lumacore_update(steam, false, 2000.0, &get, &set, &fetch_tag);
    assert_eq!(cached.installed, "V36");
    assert_eq!(cached.latest, "V37");
    assert!(cached.update_available);
    assert_eq!(cached.checked_at, 1000.0);
    assert_eq!(cached.source, "cache");
    assert_eq!(*fetch_called.borrow(), 0);

    let forced = check_for_lumacore_update(steam, true, 9000.0, &get, &set, &fetch_tag);
    assert_eq!(forced.latest, "V38");
    assert_eq!(forced.source, "remote");
    assert_eq!(forced.checked_at, 9000.0);
    assert_eq!(
        settings.borrow().get("lumacore_latest_version").unwrap(),
        "V38"
    );
    assert_eq!(
        settings.borrow().get("lumacore_last_check").unwrap(),
        "9000"
    );
    assert_eq!(*fetch_called.borrow(), 1);

    let failing = || -> Option<String> { None };
    let fallback = check_for_lumacore_update(steam, false, 20000.0, &get, &set, &failing);
    assert_eq!(fallback.latest, "V38");
    assert_eq!(fallback.source, "cache");
    assert_eq!(fallback.checked_at, 9000.0);
    settings
        .borrow_mut()
        .insert("lumacore_installed_version".to_string(), "V38".to_string());
    let same = check_for_lumacore_update(steam, false, 20000.0, &get, &set, &fetch_tag);
    assert!(!same.update_available);
}

#[test]
fn install_lumacore_downloads_cleans_and_records_version() {
    let dir = TempDir::new("lc_install");
    let steam = dir.path();
    touch(&steam.join("GreenLuma_2025_x64.dll"), b"old");
    touch(&steam.join("dwmapi.dll"), b"legacy");
    touch(&steam.join("LumaCore.dll"), b"old");
    let archive = zip_bytes(&[
        ("release/xinput1_4.dll", b"proxy"),
        ("release/LumaCore.dll", b"core"),
        ("release/LumaCorePayload.dll", b"payload"),
    ]);
    let asset_url = "https://github.com/drappula/LumaCore/releases/download/V39/Release.zip";
    let http = FakeHttp::new()
        .route(
            LUMACORE_RELEASE_API,
            200,
            json!({
                "tag_name": "V39",
                "assets": [{"name": "Release.zip", "browser_download_url": asset_url}]
            })
            .to_string(),
        )
        .route(asset_url, 200, archive);
    let closed = RefCell::new(0usize);
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let settings: RefCell<BTreeMap<String, String>> = RefCell::new(BTreeMap::new());
    let set = |key: &str, value: &str| {
        settings
            .borrow_mut()
            .insert(key.to_string(), value.to_string());
    };
    let (ok, message) = install_lumacore_with(
        steam,
        "release",
        &http,
        &|log| {
            *closed.borrow_mut() += 1;
            log("Steam closed.");
            Ok(())
        },
        &log,
        &set,
    );
    assert!(ok, "message: {message}");
    assert_eq!(message, "LumaCore installed.");
    assert_eq!(*closed.borrow(), 1);
    assert_eq!(fs::read(steam.join("xinput1_4.dll")).unwrap(), b"proxy");
    assert_eq!(fs::read(steam.join("LumaCore.dll")).unwrap(), b"core");
    assert_eq!(
        fs::read(steam.join("LumaCorePayload.dll")).unwrap(),
        b"payload"
    );
    assert!(!steam.join("dwmapi.dll").exists());
    assert!(!steam.join("GreenLuma_2025_x64.dll").exists());
    assert!(steam.join(".steamidra_gl_cleaned").exists());
    assert_eq!(
        settings
            .borrow()
            .get("lumacore_installed_version")
            .map(String::as_str),
        Some("V39")
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Installed LumaCorePayload.dll")
    );

    let dir2 = TempDir::new("lc_install_close_fail");
    let http2 = FakeHttp::new();
    let (ok2, message2) = install_lumacore_with(
        dir2.path(),
        "release",
        &http2,
        &|_| {
            Err(
                "Steam is still running after 30 seconds. Close it manually and try again."
                    .to_string(),
            )
        },
        &|_| {},
        &|_, _| {},
    );
    assert!(!ok2);
    assert!(message2.contains("Steam is still running"));
    assert_eq!(http2.request_count(), 0);

    let dir3 = TempDir::new("lc_install_missing_path");
    let missing = dir3.path().join("missing");
    let (ok3, message3) = install_lumacore_with(
        &missing,
        "release",
        &FakeHttp::new(),
        &|_| Ok(()),
        &|_| {},
        &|_, _| {},
    );
    assert!(!ok3);
    assert!(message3.starts_with("Steam path not found:"));
}

#[test]
fn deactivate_removes_files_and_reports_failures() {
    let dir = TempDir::new("lc_deactivate");
    let steam = dir.path();
    for name in [
        "xinput1_4.dll",
        "LumaCore.dll",
        "LumaCorePayload.dll",
        "dwmapi.dll",
    ] {
        touch(&steam.join(name), b"x");
    }
    touch(&steam.join("bin").join("lcoverlay.dll"), b"x");
    let closed = RefCell::new(0usize);
    let cleared = RefCell::new(0usize);
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let (ok, message) = deactivate_lumacore_with(
        steam,
        &|_| *closed.borrow_mut() += 1,
        &|| *cleared.borrow_mut() += 1,
        &log,
    );
    assert!(ok);
    assert_eq!(message, "LumaCore deactivated. Removed 5 file(s).");
    assert_eq!(*closed.borrow(), 1);
    assert_eq!(*cleared.borrow(), 1);
    assert!(!steam.join("LumaCore.dll").exists());
    assert!(!steam.join("bin").join("lcoverlay.dll").exists());

    let (ok2, message2) = deactivate_lumacore_with(steam, &|_| {}, &|| {}, &log);
    assert!(ok2);
    assert!(message2.contains("nothing to remove"));

    let dir2 = TempDir::new("lc_deactivate_fail");
    let steam2 = dir2.path();
    fs::create_dir_all(steam2.join("xinput1_4.dll")).unwrap();
    let (ok3, message3) = deactivate_lumacore_with(steam2, &|_| {}, &|| {}, &log);
    assert!(!ok3);
    assert!(message3.starts_with("Removed 0 file(s); could not remove: xinput1_4.dll"));
}
