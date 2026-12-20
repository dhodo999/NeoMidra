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

//! Tests for the Goldberg emulator updater (port of
//! `sff/game/fix_game/goldberg_updater.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use common::{FakeHttp, TempDir};
use sff_core::goldberg_updater::{
    GoldbergUpdater, RELEASES_URL, apply_extracted_files, files_to_extract,
};

fn releases_json(tag: &str, assets: &[(&str, &str)]) -> String {
    let items: Vec<String> = assets
        .iter()
        .map(|(name, url)| format!(r#"{{"name":"{name}","browser_download_url":"{url}"}}"#))
        .collect();
    format!(r#"{{"tag_name":"{tag}","assets":[{}]}}"#, items.join(","))
}

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn latest_version_selects_exact_asset_then_platform_fallback() {
    let tmp = TempDir::new("gbe-latest");
    let updater = GoldbergUpdater::new(&tmp.path().join("cache"));
    let body = releases_json(
        "v1",
        &[
            ("notes.txt", "https://x/notes"),
            ("other-win.7z", "https://x/other.7z"),
            ("emu-win-release.7z", "https://x/emu-win-release.7z"),
            ("emu-linux-release.tar.bz2", "https://x/linux.tar.bz2"),
        ],
    );
    let http = FakeHttp::new().route(RELEASES_URL, 200, body);
    assert_eq!(
        updater.get_latest_version(&http, false),
        Some(("v1".to_string(), "https://x/emu-win-release.7z".to_string()))
    );
    assert_eq!(
        updater.get_latest_version(&http, true),
        Some(("v1".to_string(), "https://x/linux.tar.bz2".to_string()))
    );
    let requests = http.requests();
    assert!(
        requests[0]
            .headers
            .iter()
            .any(|(name, value)| { name == "Accept" && value == "application/vnd.github.v3+json" })
    );
    assert!(
        requests[0]
            .headers
            .iter()
            .any(|(name, value)| name == "User-Agent" && value == "SteaMidra/1.0")
    );

    let fallback = FakeHttp::new().route(
        RELEASES_URL,
        200,
        releases_json(
            "v2",
            &[
                ("bundle-WIN.7z", "https://x/win.7z"),
                ("linux-x.tar.bz2", "https://x/l.tar.bz2"),
            ],
        ),
    );
    assert_eq!(
        updater.get_latest_version(&fallback, false),
        Some(("v2".to_string(), "https://x/win.7z".to_string()))
    );
    assert_eq!(
        updater.get_latest_version(&fallback, true),
        Some(("v2".to_string(), "https://x/l.tar.bz2".to_string()))
    );

    let none = FakeHttp::new().route(
        RELEASES_URL,
        200,
        releases_json("v3", &[("readme.md", "https://x/r")]),
    );
    assert_eq!(updater.get_latest_version(&none, false), None);
    let failing = FakeHttp::new().route(RELEASES_URL, 500, "boom");
    assert_eq!(updater.get_latest_version(&failing, false), None);
}

#[test]
fn files_to_extract_maps_windows_and_linux_entries() {
    let windows = files_to_extract(false);
    assert_eq!(windows.len(), 12);
    assert_eq!(
        windows[0],
        ("steam_api.dll", "release/experimental/x86/steam_api.dll")
    );
    assert!(windows.contains(&(
        "steam_api64.dll",
        "release/experimental/x64/steam_api64.dll"
    )));
    assert!(windows.contains(&(
        "steamclient_loader_x64.exe",
        "release/steamclient_experimental/steamclient_loader_x64.exe"
    )));
    assert!(windows.contains(&(
        "generate_interfaces_x64.exe",
        "release/tools/generate_interfaces/generate_interfaces_x64.exe"
    )));

    let linux = files_to_extract(true);
    assert_eq!(linux.len(), 6);
    assert!(linux.contains(&("libsteam_api.so", "release/regular/x64/libsteam_api.so")));
    assert!(linux.contains(&("libsteam_api32.so", "release/regular/x86/libsteam_api.so")));
    assert!(linux.contains(&(
        "generate_interfaces_x64",
        "release/tools/generate_interfaces/generate_interfaces_x64"
    )));
}

#[test]
fn apply_extracted_files_prefers_exact_path_then_falls_back_by_name() {
    let tmp = TempDir::new("gbe-apply");
    let cache = tmp.path().join("cache");
    let extracted = tmp.path().join("extracted");
    write_file(
        &extracted.join("release/experimental/x86/steam_api.dll"),
        b"api32",
    );
    write_file(
        &extracted.join("release/experimental/x64/steam_api64.dll"),
        b"api64",
    );
    // Wrong directory: found through the recursive name fallback.
    write_file(&extracted.join("elsewhere/steamclient.dll"), b"client");
    write_file(
        &extracted.join("release/tools/generate_interfaces/generate_interfaces_x64.exe"),
        b"tool",
    );
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let count = apply_extracted_files(&cache, &extracted, "v9", false, &log);
    assert_eq!(count, 4);
    assert_eq!(fs::read(cache.join("steam_api.dll")).unwrap(), b"api32");
    assert_eq!(fs::read(cache.join("steam_api64.dll")).unwrap(), b"api64");
    assert_eq!(fs::read(cache.join("steamclient.dll")).unwrap(), b"client");
    assert_eq!(
        fs::read(cache.join("generate_interfaces_x64.exe")).unwrap(),
        b"tool"
    );
    assert_eq!(fs::read_to_string(cache.join("version.txt")).unwrap(), "v9");
    assert_eq!(logs.borrow()[0], "Extracted 4 files");

    // Linux duplicates share a file name but keep their own archive paths.
    let linux_cache = tmp.path().join("linux-cache");
    let linux_extracted = tmp.path().join("linux-extracted");
    write_file(
        &linux_extracted.join("release/regular/x64/libsteam_api.so"),
        b"so64",
    );
    write_file(
        &linux_extracted.join("release/regular/x86/libsteam_api.so"),
        b"so32",
    );
    write_file(
        &linux_extracted.join("release/regular/x64/steamclient.so"),
        b"client64",
    );
    let count = apply_extracted_files(&linux_cache, &linux_extracted, "v10", true, &log);
    // steamclient32.so falls back to the x64 file by name, like the predecessor.
    assert_eq!(count, 4);
    assert_eq!(
        fs::read(linux_cache.join("steamclient32.so")).unwrap(),
        b"client64"
    );
    assert_eq!(
        fs::read(linux_cache.join("libsteam_api.so")).unwrap(),
        b"so64"
    );
    assert_eq!(
        fs::read(linux_cache.join("libsteam_api32.so")).unwrap(),
        b"so32"
    );
    assert_eq!(
        fs::read_to_string(linux_cache.join("version.txt")).unwrap(),
        "v10"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(linux_cache.join("libsteam_api.so"))
            .unwrap()
            .permissions()
            .mode();
        assert_ne!(mode & 0o111, 0);
    }
}

#[test]
fn copy_bundled_fallback_windows_and_linux() {
    let tmp = TempDir::new("gbe-bundled");
    let cache = tmp.path().join("cache");
    let updater = GoldbergUpdater::new(&cache);
    let third_party = tmp.path().join("third_party");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    assert!(!updater.copy_bundled_fallback(&third_party, false, &log));

    write_file(&third_party.join("gbe_fork/steam_api.dll"), b"api");
    write_file(
        &third_party.join("gbe_fork/generate_interfaces_x64.exe"),
        b"tool",
    );
    assert!(updater.copy_bundled_fallback(&third_party, false, &log));
    assert_eq!(fs::read(cache.join("steam_api.dll")).unwrap(), b"api");
    assert_eq!(
        fs::read(cache.join("generate_interfaces_x64.exe")).unwrap(),
        b"tool"
    );
    assert_eq!(
        fs::read_to_string(cache.join("version.txt")).unwrap(),
        "bundled"
    );
    assert_eq!(
        logs.borrow().last().unwrap(),
        "Using 2 bundled Goldberg file(s) from third_party/gbe_fork/"
    );

    let linux_cache = tmp.path().join("linux-cache");
    let linux_updater = GoldbergUpdater::new(&linux_cache);
    assert!(!linux_updater.copy_bundled_fallback(&third_party, true, &log));
    write_file(
        &third_party.join("gbe_fork_linux/emu-linux-release/release/regular/x64/libsteam_api.so"),
        b"so",
    );
    assert!(linux_updater.copy_bundled_fallback(&third_party, true, &log));
    assert_eq!(
        fs::read(linux_cache.join("libsteam_api.so")).unwrap(),
        b"so"
    );
    assert_eq!(
        logs.borrow().last().unwrap(),
        "Using 1 bundled Goldberg file(s) from third_party/gbe_fork_linux/"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(linux_cache.join("libsteam_api.so"))
            .unwrap()
            .permissions()
            .mode();
        assert_ne!(mode & 0o111, 0);
    }
}

#[test]
fn ensure_goldberg_uses_cache_and_reports_offline_behaviour() {
    let tmp = TempDir::new("gbe-ensure-cache");
    let cache = tmp.path().join("cache");
    let updater = GoldbergUpdater::new(&cache);
    write_file(&cache.join("steam_api.dll"), b"a");
    write_file(&cache.join("steam_api64.dll"), b"b");
    fs::write(cache.join("version.txt"), " v1 \n").unwrap();
    assert_eq!(updater.get_cached_version(), Some("v1".to_string()));

    let http = FakeHttp::new();
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let third_party = tmp.path().join("third_party");
    assert!(updater.ensure_goldberg(&http, &third_party, false, false, None, &log));
    assert_eq!(http.request_count(), 0);
    assert_eq!(logs.borrow()[0], "Goldberg v1 already cached");

    // Forced refresh with unreachable API keeps the cached files.
    logs.borrow_mut().clear();
    assert!(updater.ensure_goldberg(&http, &third_party, true, false, None, &log));
    assert_eq!(http.request_count(), 1);
    let logged = logs.borrow();
    assert!(
        logged
            .iter()
            .any(|line| line == "Checking for latest Goldberg emulator...")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "Could not check GitHub releases")
    );
    assert!(!updater.needs_update(&FakeHttp::new()));
}

#[test]
fn ensure_goldberg_downloads_with_injected_extractor() {
    let tmp = TempDir::new("gbe-ensure-download");
    let cache = tmp.path().join("cache");
    let updater = GoldbergUpdater::new(&cache);
    let http = FakeHttp::new()
        .route(
            RELEASES_URL,
            200,
            releases_json(
                "v2",
                &[("emu-win-release.7z", "https://x/emu-win-release.7z")],
            ),
        )
        .route(
            "https://x/emu-win-release.7z",
            200,
            b"archive-bytes".to_vec(),
        );
    let extract = |bytes: &[u8], dir: &Path| -> Result<(), String> {
        if bytes != b"archive-bytes" {
            return Err("unexpected archive".to_string());
        }
        write_file(
            &dir.join("release/experimental/x86/steam_api.dll"),
            b"api32",
        );
        write_file(
            &dir.join("release/experimental/x64/steam_api64.dll"),
            b"api64",
        );
        Ok(())
    };
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let third_party = tmp.path().join("third_party");
    assert!(updater.ensure_goldberg(&http, &third_party, true, false, Some(&extract), &log));
    assert_eq!(fs::read(cache.join("steam_api.dll")).unwrap(), b"api32");
    assert_eq!(fs::read(cache.join("steam_api64.dll")).unwrap(), b"api64");
    assert_eq!(updater.get_cached_version(), Some("v2".to_string()));
    assert!(!cache.join("_extract_tmp").exists());
    let logged = logs.borrow();
    assert!(
        logged
            .iter()
            .any(|line| line == "Downloading Goldberg v2...")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "Goldberg v2 cached successfully")
    );

    let same = FakeHttp::new().route(
        RELEASES_URL,
        200,
        releases_json("v2", &[("emu-win-release.7z", "https://x/e")]),
    );
    assert!(!updater.needs_update(&same));
    let newer = FakeHttp::new().route(
        RELEASES_URL,
        200,
        releases_json("v3", &[("emu-win-release.7z", "https://x/e")]),
    );
    assert!(updater.needs_update(&newer));
}

#[test]
fn ensure_goldberg_falls_back_when_download_or_extractor_fails() {
    let tmp = TempDir::new("gbe-fallback");
    let third_party = tmp.path().join("third_party");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    // Files present but version missing, download fails: keep cached files.
    let cached_cache = tmp.path().join("cached");
    let cached = GoldbergUpdater::new(&cached_cache);
    write_file(&cached_cache.join("steam_api.dll"), b"a");
    write_file(&cached_cache.join("steam_api64.dll"), b"b");
    let http = FakeHttp::new()
        .route(
            RELEASES_URL,
            200,
            releases_json("v5", &[("emu-win-release.7z", "https://x/e")]),
        )
        .route("https://x/e", 500, "boom");
    assert!(cached.ensure_goldberg(&http, &third_party, false, false, None, &log));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Download failed — using previously cached files")
    );

    // Empty cache with bundled files: API unreachable -> bundled fallback.
    write_file(&third_party.join("gbe_fork/steam_api.dll"), b"b1");
    write_file(&third_party.join("gbe_fork/steam_api64.dll"), b"b2");
    logs.borrow_mut().clear();
    let empty_cache = tmp.path().join("empty");
    let empty = GoldbergUpdater::new(&empty_cache);
    assert!(empty.ensure_goldberg(&FakeHttp::new(), &third_party, false, false, None, &log));
    assert_eq!(empty.get_cached_version(), Some("bundled".to_string()));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Trying bundled fallback...")
    );

    // Empty cache, download works but no extractor: explicit log, then false.
    logs.borrow_mut().clear();
    let no_bundled = tmp.path().join("no-bundled");
    let bare_cache = tmp.path().join("bare");
    let bare = GoldbergUpdater::new(&bare_cache);
    let http_ok = FakeHttp::new()
        .route(
            RELEASES_URL,
            200,
            releases_json("v6", &[("emu-win-release.7z", "https://x/e")]),
        )
        .route("https://x/e", 200, "archive".as_bytes().to_vec());
    assert!(!bare.ensure_goldberg(&http_ok, &no_bundled, false, false, None, &log));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "No archive extractor available — install 7-Zip or WinRAR")
    );
}
