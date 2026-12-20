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

//! Tests for the older-build auto downgrade flow.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use common::{FakeHttp, TempDir};
use sff_core::build_details::BuildPins;
use sff_core::older_version::{
    OlderVersionContentRequest, OlderVersionContext, download_older_version_auto,
};
use sff_core::vdf::Vdf;

fn write_lua(steam: &Path, app_id: &str, contents: &str) -> PathBuf {
    let dir = steam.join("config").join("stplug-in");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{app_id}.lua"));
    fs::write(&path, contents).unwrap();
    path
}

fn sample_lua() -> &'static str {
    "addappid(730)\n\
     addappid(731, 1, \"KEY731\")\n\
     addappid(732, 1, \"KEY732\")\n\
     setManifestid(731, \"999\")\n"
}

#[allow(clippy::too_many_arguments)]
fn base_ctx<'a>(
    app_id: &'a str,
    build_id: &'a str,
    steam: &'a Path,
    data: &'a Path,
    http: &'a FakeHttp,
    fetch_lua: &'a dyn Fn(&str, &Path) -> Option<PathBuf>,
    fetch_pins: &'a dyn Fn(&str) -> Option<BuildPins>,
    download_content: &'a dyn Fn(&OlderVersionContentRequest) -> bool,
    log: &'a dyn Fn(&str),
) -> OlderVersionContext<'a> {
    OlderVersionContext {
        app_id,
        build_id,
        steam_path: steam,
        active_library: None,
        game_name: "Test Game",
        data_dir: data,
        fetch_lua,
        fetch_build_pins: fetch_pins,
        manifest_overrides: None,
        http,
        hubcap_key: None,
        manifesthub_key: None,
        use_hubcap: false,
        write_acf_enabled: true,
        register_sls: None,
        patch_sls: None,
        stop_steam: None,
        stop_steam_for_write: None,
        start_steam_after_write: None,
        download_content,
        now_secs: 1_700_000_000,
        log,
    }
}

#[test]
fn older_version_pins_build_removes_extra_depots_and_updates_acf() {
    let tmp = TempDir::new("older-happy");
    let steam = tmp.path().join("steam");
    fs::create_dir_all(steam.join("depotcache")).unwrap();
    fs::write(
        steam.join("depotcache").join("731_111.manifest"),
        b"local manifest",
    )
    .unwrap();
    let lua_path = write_lua(&steam, "730", sample_lua());
    let http = FakeHttp::new();
    let data = tmp.path().join("data");
    let fetched = RefCell::new(Vec::new());
    let fetch_lua = |app: &str, _dir: &Path| {
        fetched.borrow_mut().push(app.to_string());
        None
    };
    let fetch_pins = |build: &str| {
        assert_eq!(build, "11026049");
        let mut pins = BTreeMap::new();
        pins.insert("731".to_string(), "111".to_string());
        pins.insert("733".to_string(), "333".to_string());
        Some(pins)
    };
    let content_calls = RefCell::new(Vec::new());
    let download_content = |req: &OlderVersionContentRequest| {
        content_calls.borrow_mut().push(req.clone());
        true
    };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let ctx = base_ctx(
        "730",
        "11026049",
        &steam,
        &data,
        &http,
        &fetch_lua,
        &fetch_pins,
        &download_content,
        &log,
    );
    let report = download_older_version_auto(&ctx).unwrap();
    assert_eq!(report.pinned.get("731").map(String::as_str), Some("111"));
    assert_eq!(report.removed, 2, "depot 732 lines should be removed");
    assert!(report.acf_applied);
    assert!(report.content_ok);
    assert_eq!(report.manifest_count, 1);
    assert_eq!(
        report.status,
        "Done — pinned build 11026049, ACF updated, and reloaded live."
    );
    assert!(fetched.borrow().is_empty());

    let updated = fs::read_to_string(&lua_path).unwrap();
    assert!(!updated.contains("addappid(732"));
    assert!(updated.contains("setManifestid(731, \"111\")"));
    assert!(lua_path.with_extension("lua.bak").exists());
    assert_eq!(
        fs::read_to_string(lua_path.with_extension("lua.bak")).unwrap(),
        sample_lua()
    );

    let acf = steam.join("steamapps").join("appmanifest_730.acf");
    let text = fs::read_to_string(&acf).unwrap();
    let doc = Vdf::parse(&text).unwrap();
    assert_eq!(doc.enter_str(&["AppState", "buildid"]), Some("11026049"));
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "731", "manifest"]),
        Some("111")
    );

    let calls = content_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].app_id, "730");
    assert_eq!(calls[0].selected_depots, vec!["731".to_string()]);
    assert_eq!(
        calls[0].depots.get("731").map(String::as_str),
        Some("KEY731")
    );
    assert_eq!(
        calls[0].manifests.get("731").map(String::as_str),
        Some("111")
    );
    assert_eq!(calls[0].installdir, "Test Game");
    assert!(!logs.borrow().is_empty());
}

#[test]
fn older_version_queues_acf_when_write_disabled_and_lua_missing_fetches_it() {
    let tmp = TempDir::new("older-pending");
    let steam = tmp.path().join("steam");
    fs::create_dir_all(steam.join("depotcache")).unwrap();
    fs::write(
        steam.join("depotcache").join("731_111.manifest"),
        b"local manifest",
    )
    .unwrap();
    let data = tmp.path().join("data");
    let http = FakeHttp::new();
    let source_lua = tmp.path().join("source.lua");
    fs::write(&source_lua, sample_lua()).unwrap();
    let fetch_lua = |_app: &str, dir: &Path| {
        assert!(dir.ends_with("stplug-in"));
        Some(source_lua.clone())
    };
    let fetch_pins = |_build: &str| {
        let mut pins = BTreeMap::new();
        pins.insert("731".to_string(), "111".to_string());
        Some(pins)
    };
    let download_content = |_req: &OlderVersionContentRequest| true;
    let no_log = |_: &str| {};
    let mut ctx = base_ctx(
        "730",
        "555",
        &steam,
        &data,
        &http,
        &fetch_lua,
        &fetch_pins,
        &download_content,
        &no_log,
    );
    ctx.write_acf_enabled = false;
    let report = download_older_version_auto(&ctx).unwrap();
    assert!(!report.acf_applied);
    assert!(report.status.contains("will be updated automatically"));
    assert!(
        steam
            .join("config")
            .join("stplug-in")
            .join("730.lua")
            .exists()
    );
    let queue_text = fs::read_to_string(data.join("acf_pending_queue.json")).unwrap();
    assert!(queue_text.contains("730"));
    assert!(queue_text.contains("555"));
    assert!(queue_text.contains("111"));
}

#[test]
fn older_version_validates_ids_build_lua_and_manifests() {
    let tmp = TempDir::new("older-errors");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let http = FakeHttp::new();
    let no_log = |_: &str| {};
    let no_lua = |_: &str, _: &Path| None;
    let no_pins = |_: &str| None;
    let no_content = |_: &OlderVersionContentRequest| false;

    let ctx = base_ctx(
        "abc",
        "555",
        &steam,
        &data,
        &http,
        &no_lua,
        &no_pins,
        &no_content,
        &no_log,
    );
    assert_eq!(
        download_older_version_auto(&ctx).unwrap_err(),
        "Invalid App ID: 'abc'"
    );
    let ctx = base_ctx(
        "730",
        "x55",
        &steam,
        &data,
        &http,
        &no_lua,
        &no_pins,
        &no_content,
        &no_log,
    );
    assert_eq!(
        download_older_version_auto(&ctx).unwrap_err(),
        "Invalid Build ID: 'x55'"
    );

    let ctx = base_ctx(
        "730",
        "555",
        &steam,
        &data,
        &http,
        &no_lua,
        &no_pins,
        &no_content,
        &no_log,
    );
    assert_eq!(
        download_older_version_auto(&ctx).unwrap_err(),
        "Could not fetch the game's Lua. Try adding the game first."
    );

    write_lua(&steam, "730", sample_lua());
    let ctx = base_ctx(
        "730",
        "555",
        &steam,
        &data,
        &http,
        &no_lua,
        &no_pins,
        &no_content,
        &no_log,
    );
    assert_eq!(
        download_older_version_auto(&ctx).unwrap_err(),
        "Build not found. Check the Build ID."
    );

    let pins_without_match = |_: &str| {
        let mut pins = BTreeMap::new();
        pins.insert("999".to_string(), "888".to_string());
        Some(pins)
    };
    let ctx = base_ctx(
        "730",
        "555",
        &steam,
        &data,
        &http,
        &no_lua,
        &pins_without_match,
        &no_content,
        &no_log,
    );
    assert_eq!(
        download_older_version_auto(&ctx).unwrap_err(),
        "This build has no depots matching this game's Lua."
    );

    let pins = |_: &str| {
        let mut pins = BTreeMap::new();
        pins.insert("731".to_string(), "111".to_string());
        Some(pins)
    };
    let ctx = base_ctx(
        "730",
        "555",
        &steam,
        &data,
        &http,
        &no_lua,
        &pins,
        &no_content,
        &no_log,
    );
    assert_eq!(
        download_older_version_auto(&ctx).unwrap_err(),
        "Could not download any manifest for that build."
    );
}
