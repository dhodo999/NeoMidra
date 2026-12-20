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

//! Tests for the GSE tool updater (port of
//! `sff/game/fix_game/gse_tool_updater.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use common::{FakeHttp, TempDir, zip_bytes};
use sff_core::gse_tool_updater::{
    LINUX_RELEASES_URL, RELEASES_URL, ToolUpdaterConfig, download_and_extract,
    download_and_extract_linux, get_latest_linux_release, get_latest_release, staging_dir_with,
};

fn updater(tmp: &Path, is_windows: bool) -> ToolUpdaterConfig {
    ToolUpdaterConfig {
        staging: tmp.join("staging"),
        is_windows,
        bundled_windows_root: tmp.join("bundled_win"),
        bundled_linux_root: tmp.join("bundled_linux"),
    }
}

#[test]
fn staging_directory_is_platform_aware() {
    let tmp = TempDir::new("gse-staging");
    let home = tmp.path().join("home");
    assert_eq!(
        staging_dir_with(true, &home, None),
        home.join("AppData")
            .join("Roaming")
            .join("SteaMidra")
            .join("gse_tool")
    );
    let appdata = tmp.path().join("appdata");
    assert_eq!(
        staging_dir_with(true, &home, Some(&appdata)),
        appdata.join("SteaMidra").join("gse_tool")
    );
    assert_eq!(
        staging_dir_with(false, &home, Some(&appdata)),
        home.join(".local")
            .join("share")
            .join("SteaMidra")
            .join("gse_tool")
    );
}

#[test]
fn latest_release_asset_selection_prefers_generate_emu_config() {
    let tmp = TempDir::new("gse-release");
    let cfg = updater(tmp.path(), true);
    let http = FakeHttp::new().route(
        RELEASES_URL,
        200,
        r#"{"tag_name":"v1","assets":[
            {"name":"notes.txt","browser_download_url":"https://x/notes.txt"},
            {"name":"other.zip","browser_download_url":"https://x/other.zip"},
            {"name":"Generate_Emu_Config_v1.ZIP","browser_download_url":"https://x/tool.zip"}
        ]}"#,
    );
    assert_eq!(
        get_latest_release(&cfg, &http),
        Some(("v1".to_string(), "https://x/tool.zip".to_string()))
    );
    let requests = http.requests();
    assert_eq!(requests.len(), 1);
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

    let gen_emu = FakeHttp::new().route(
        RELEASES_URL,
        200,
        r#"{"tag_name":"v2","assets":[{"name":"GEN_EMU_x.zip","browser_download_url":"https://x/gen.zip"}]}"#,
    );
    assert_eq!(
        get_latest_release(&cfg, &gen_emu),
        Some(("v2".to_string(), "https://x/gen.zip".to_string()))
    );
    let fallback = FakeHttp::new().route(
        RELEASES_URL,
        200,
        r#"{"tag_name":"v3","assets":[{"name":"bundle.zip","browser_download_url":"https://x/bundle.zip"}]}"#,
    );
    assert_eq!(
        get_latest_release(&cfg, &fallback),
        Some(("v3".to_string(), "https://x/bundle.zip".to_string()))
    );
    let no_zip = FakeHttp::new().route(
        RELEASES_URL,
        200,
        r#"{"tag_name":"v4","assets":[{"name":"readme.md","browser_download_url":"https://x/r"}]}"#,
    );
    assert_eq!(get_latest_release(&cfg, &no_zip), None);
    let missing_url = FakeHttp::new().route(
        RELEASES_URL,
        200,
        r#"{"tag_name":"v5","assets":[{"name":"tool.zip"}]}"#,
    );
    assert_eq!(get_latest_release(&cfg, &missing_url), None);
    let failing = FakeHttp::new().route(RELEASES_URL, 500, "boom");
    assert_eq!(get_latest_release(&cfg, &failing), None);
}

#[test]
fn latest_linux_release_selection_order() {
    let tmp = TempDir::new("gse-release-linux");
    let cfg = updater(tmp.path(), false);
    let zip_first = FakeHttp::new().route(
        LINUX_RELEASES_URL,
        200,
        r#"{"tag_name":"v1","assets":[
            {"name":"tool.tar.gz","browser_download_url":"https://x/tar"},
            {"name":"gbe_fork_tools_linux.zip","browser_download_url":"https://x/zip"}
        ]}"#,
    );
    assert_eq!(
        get_latest_linux_release(&cfg, &zip_first),
        Some(("v1".to_string(), "https://x/zip".to_string()))
    );
    let tar = FakeHttp::new().route(
        LINUX_RELEASES_URL,
        200,
        r#"{"tag_name":"v2","assets":[{"name":"tool_linux.tar.bz2","browser_download_url":"https://x/bz2"}]}"#,
    );
    assert_eq!(
        get_latest_linux_release(&cfg, &tar),
        Some(("v2".to_string(), "https://x/bz2".to_string()))
    );
    let generic = FakeHttp::new().route(
        LINUX_RELEASES_URL,
        200,
        r#"{"tag_name":"v3","assets":[{"name":"generate_emu_config","browser_download_url":"https://x/bin"}]}"#,
    );
    assert_eq!(
        get_latest_linux_release(&cfg, &generic),
        Some(("v3".to_string(), "https://x/bin".to_string()))
    );
    let none = FakeHttp::new().route(
        LINUX_RELEASES_URL,
        200,
        r#"{"tag_name":"v4","assets":[{"name":"readme.md","browser_download_url":"https://x/r"}]}"#,
    );
    assert_eq!(get_latest_linux_release(&cfg, &none), None);
}

#[test]
fn download_and_extract_stages_tool_under_prefix() {
    let tmp = TempDir::new("gse-download");
    let cfg = updater(tmp.path(), true);
    let archive = zip_bytes(&[
        ("readme.txt", b"readme"),
        ("tool/generate_emu_config.exe", b"exe-bytes"),
        ("tool/data/x.txt", b"x-bytes"),
        ("other/y.txt", b"y-bytes"),
    ]);
    let http = FakeHttp::new().route("https://x/tool.zip", 200, archive);
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    assert!(download_and_extract(
        &cfg,
        &http,
        "v1",
        "https://x/tool.zip",
        &log
    ));
    let staging = &cfg.staging;
    assert_eq!(
        fs::read(staging.join("generate_emu_config.exe")).unwrap(),
        b"exe-bytes"
    );
    assert_eq!(
        fs::read(staging.join("data").join("x.txt")).unwrap(),
        b"x-bytes"
    );
    assert!(!staging.join("readme.txt").exists());
    assert!(!staging.join("other").exists());
    assert_eq!(
        fs::read_to_string(staging.join("gse_tool_version.txt")).unwrap(),
        "v1"
    );
    logs.borrow_mut().clear();

    let missing = zip_bytes(&[("tool/other.exe", b"nope")]);
    let http_missing = FakeHttp::new().route("https://x/missing.zip", 200, missing);
    assert!(!download_and_extract(
        &cfg,
        &http_missing,
        "v2",
        "https://x/missing.zip",
        &log
    ));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("generate_emu_config.exe not found in archive"))
    );

    let failing = FakeHttp::new().route("https://x/fail.zip", 500, "boom");
    logs.borrow_mut().clear();
    assert!(!download_and_extract(
        &cfg,
        &failing,
        "v3",
        "https://x/fail.zip",
        &log
    ));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.starts_with("Download error:"))
    );
}

#[test]
fn download_and_extract_linux_zip_and_rejects_other_formats() {
    let tmp = TempDir::new("gse-download-linux");
    let cfg = updater(tmp.path(), false);
    let archive = zip_bytes(&[
        ("README", b"readme"),
        ("bin/generate_emu_config", b"elf-bytes"),
    ]);
    let http = FakeHttp::new().route("https://x/linux.zip", 200, archive);
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    assert!(download_and_extract_linux(
        &cfg,
        &http,
        "v9",
        "https://x/linux.zip",
        &log
    ));
    assert_eq!(
        fs::read(cfg.staging.join("generate_emu_config")).unwrap(),
        b"elf-bytes"
    );
    assert_eq!(
        fs::read_to_string(cfg.staging.join("gse_tool_linux_version.txt")).unwrap(),
        "v9"
    );

    let tarball = FakeHttp::new().route("https://x/tools.tar.gz", 200, b"not a zip");
    logs.borrow_mut().clear();
    assert!(!download_and_extract_linux(
        &cfg,
        &tarball,
        "v10",
        "https://x/tools.tar.gz",
        &log
    ));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Unsupported archive format: tools.tar.gz")
    );
}

#[test]
fn availability_bundled_lookup_and_ensure_tool_flow() {
    let tmp = TempDir::new("gse-ensure");
    let cfg = updater(tmp.path(), true);
    assert!(!cfg.is_available());
    assert_eq!(cfg.staged_version(), None);

    let bundled = cfg
        .bundled_windows_root
        .join("nested")
        .join("generate_emu_config.exe");
    fs::create_dir_all(bundled.parent().unwrap()).unwrap();
    fs::write(&bundled, b"bundled").unwrap();
    assert!(cfg.is_available());

    // Staged version short-circuits ensure_tool without any network access.
    fs::create_dir_all(&cfg.staging).unwrap();
    fs::write(cfg.staging.join("gse_tool_version.txt"), " v1 \n").unwrap();
    let http = FakeHttp::new();
    assert_eq!(cfg.staged_version(), Some("v1".to_string()));
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    assert!(cfg.ensure_tool(&http, false, &log));
    assert_eq!(http.request_count(), 0);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "GSE tool v1 already staged")
    );

    // needs_update compares the staged tag against the latest release tag.
    let archive = zip_bytes(&[("tool/generate_emu_config.exe", b"new-exe")]);
    let http = FakeHttp::new()
        .route(
            RELEASES_URL,
            200,
            r#"{"tag_name":"v2","assets":[{"name":"generate_emu_config.zip","browser_download_url":"https://x/t.zip"}]}"#,
        )
        .route("https://x/t.zip", 200, archive);
    assert!(cfg.needs_update(&http));
    assert!(cfg.ensure_tool(&http, true, &log));
    assert_eq!(
        fs::read(cfg.staging.join("generate_emu_config.exe")).unwrap(),
        b"new-exe"
    );
    assert_eq!(cfg.staged_version(), Some("v2".to_string()));

    let same = FakeHttp::new().route(RELEASES_URL, 200, r#"{"tag_name":"v2","assets":[]}"#);
    assert!(!cfg.needs_update(&same));

    // Linux: staged binary preferred; bundled lookup requires an extensionless file.
    let linux = updater(&tmp.path().join("linux"), false);
    let bundled_dir = linux.bundled_linux_root.join("sub");
    fs::create_dir_all(&bundled_dir).unwrap();
    fs::write(bundled_dir.join("generate_emu_config.txt"), b"no").unwrap();
    assert_eq!(linux.linux_tool_path(), None);
    fs::write(bundled_dir.join("generate_emu_config"), b"yes").unwrap();
    assert_eq!(
        linux.linux_tool_path(),
        Some(bundled_dir.join("generate_emu_config"))
    );
    fs::create_dir_all(&linux.staging).unwrap();
    fs::write(linux.staging.join("generate_emu_config"), b"staged").unwrap();
    assert_eq!(
        linux.linux_tool_path(),
        Some(linux.staging.join("generate_emu_config"))
    );
    assert!(linux.is_available());
}
