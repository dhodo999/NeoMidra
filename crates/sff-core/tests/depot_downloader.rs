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

//! Tests for DepotDownloaderMod helper flows (`sff/downloads/depot_downloader.py`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use common::TempDir;
use serde_json::json;
use sff_core::depot_downloader::{
    DD_MOD_EXIT_HINTS, add_bundled_openssl_env, calculate_dir_size, exit_hint, filter_depots_by_os,
    find_local_manifest_bytes, find_openssl_lib_dir, move_manifests_to_depotcache,
    parse_progress_percent, resolve_depot_owners, resolve_target_os, write_ddmod_filelist,
};

fn touch(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn exit_hints_and_progress_and_dir_size() {
    assert_eq!(exit_hint(3762504530), Some(DD_MOD_EXIT_HINTS[0].1));
    assert!(
        exit_hint(3762504530)
            .unwrap()
            .contains("unhandled .NET exception")
    );
    assert!(exit_hint(3221225781).unwrap().contains("missing DLL"));
    assert_eq!(exit_hint(1), None);

    assert_eq!(parse_progress_percent("  42.5% done"), Some(42.5));
    assert_eq!(parse_progress_percent("100% "), Some(100.0));
    assert_eq!(parse_progress_percent("100%"), None);
    assert_eq!(parse_progress_percent("1234%"), None);
    assert_eq!(parse_progress_percent("42.%"), None);
    assert_eq!(parse_progress_percent("no progress"), None);
    assert_eq!(parse_progress_percent("42.5%"), None);

    let dir = TempDir::new("ddmod_size");
    touch(&dir.path().join("a.bin"), &[0u8; 10]);
    touch(&dir.path().join("sub").join("b.bin"), &[0u8; 7]);
    touch(
        &dir.path().join(".DepotDownloader").join("depot.config"),
        &[0u8; 100],
    );
    assert_eq!(calculate_dir_size(dir.path()), 17);
    assert_eq!(calculate_dir_size(&dir.path().join("missing")), 0);
}

#[test]
fn openssl_lib_dir_runtime_system_and_which_fallback() {
    let dir = TempDir::new("ddmod_ssl");
    let runtime = dir.path().join("shared").join("Microsoft.NETCore.App");
    touch(&runtime.join("8.0.1").join("libcrypto.so.3"), b"x");
    touch(&runtime.join("9.0.2").join("libcrypto.so.3"), b"x");
    let empty: Vec<PathBuf> = Vec::new();
    let no_which = |_: &str| -> Option<PathBuf> { None };
    let picked = find_openssl_lib_dir(dir.path(), &empty, &no_which);
    assert_eq!(picked, runtime.join("9.0.2"));

    let dir2 = TempDir::new("ddmod_ssl_sys");
    let sysdir = dir2.path().join("sys");
    touch(&sysdir.join("libcrypto.so.3"), b"x");
    let picked2 = find_openssl_lib_dir(
        &dir2.path().join("no_runtime"),
        std::slice::from_ref(&sysdir),
        &no_which,
    );
    assert_eq!(picked2, sysdir);

    let dir3 = TempDir::new("ddmod_ssl_which");
    let found = dir3.path().join("bin").join("libcrypto.so.3");
    touch(&found, b"x");
    let which = |name: &str| -> Option<PathBuf> {
        if name == "libcrypto.so.3" {
            Some(found.clone())
        } else {
            None
        }
    };
    let picked3 = find_openssl_lib_dir(&dir3.path().join("none"), &empty, &which);
    assert_eq!(picked3, dir3.path().join("bin"));
    assert!(
        find_openssl_lib_dir(&dir3.path().join("none"), &empty, &no_which)
            .as_os_str()
            .is_empty()
    );
}

#[test]
fn add_bundled_openssl_env_prepends_and_dedupes() {
    let dir = TempDir::new("ddmod_ssl_env");
    let runtime = dir
        .path()
        .join("shared")
        .join("Microsoft.NETCore.App")
        .join("9.0.1");
    touch(&runtime.join("libcrypto.so.3"), b"x");
    let empty: Vec<PathBuf> = Vec::new();
    let no_which = |_: &str| -> Option<PathBuf> { None };
    let mut env = BTreeMap::new();
    add_bundled_openssl_env(&mut env, dir.path(), &empty, &no_which);
    let sep = if cfg!(windows) { ';' } else { ':' };
    assert_eq!(
        env.get("LD_LIBRARY_PATH").unwrap(),
        &runtime.display().to_string()
    );

    let mut env2 = BTreeMap::from([("LD_LIBRARY_PATH".to_string(), "/old/lib".to_string())]);
    add_bundled_openssl_env(&mut env2, dir.path(), &empty, &no_which);
    assert_eq!(
        env2.get("LD_LIBRARY_PATH").unwrap(),
        &format!("{}{sep}/old/lib", runtime.display())
    );
    add_bundled_openssl_env(&mut env2, dir.path(), &empty, &no_which);
    assert_eq!(
        env2.get("LD_LIBRARY_PATH").unwrap(),
        &format!("{}{sep}/old/lib", runtime.display())
    );

    let mut env3 = BTreeMap::new();
    let none_dir = dir.path().join("none");
    add_bundled_openssl_env(&mut env3, &none_dir, &empty, &no_which);
    assert!(!env3.contains_key("LD_LIBRARY_PATH"));
}

#[test]
fn resolve_target_os_falls_back_when_no_linux_depot() {
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let app_info = json!({"depots": {"10": {"config": {"oslist": "windows"}}}});
    assert_eq!(
        resolve_target_os(&[10], &app_info, Some("linux"), &log),
        "windows"
    );
    assert!(logs.borrow()[0].contains("No Linux depot available"));

    assert_eq!(resolve_target_os(&[10], &app_info, None, &log), "windows");
    assert_eq!(
        resolve_target_os(&[10], &app_info, Some("all"), &log),
        "all"
    );
    let shared_info = json!({"depots": {"10": {"config": {}}}});
    assert_eq!(
        resolve_target_os(&[10], &shared_info, Some("linux"), &log),
        "linux"
    );
    let linux_info = json!({"depots": {"10": {"config": {"oslist": "linux"}}}});
    assert_eq!(
        resolve_target_os(&[10], &linux_info, Some("linux"), &log),
        "linux"
    );
}

#[test]
fn filter_depots_by_os_handles_oslist_name_tags_and_steamchina() {
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let app_info = json!({
        "depots": {
            "1": {"config": {"oslist": "windows"}},
            "2": {"config": {"oslist": "linux"}},
            "3": {"config": {}},
            "4": {"name": "Content [LINUX]"},
            "5": {"name": "Content [WINDOWS]"},
            "6": {"name": "Some Game SC"},
            "7": {"name": "游戏内容"},
            "8": {"config": {"realm": "SteamChina"}},
            "steamchina": {"9": {"name": "Bundled"}}
        }
    });
    let selected = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let filtered = filter_depots_by_os(&selected, &app_info, &log, Some("linux"));
    assert_eq!(filtered, vec![2, 3, 4, 10]);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("oslist='windows'"))
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Steam China"))
    );

    let all = filter_depots_by_os(&selected, &app_info, &log, Some("all"));
    assert_eq!(all, vec![1, 2, 3, 4, 5, 10]);

    let empty_info = json!({});
    assert_eq!(
        filter_depots_by_os(&selected, &empty_info, &log, Some("linux")),
        selected
    );
}

#[test]
fn resolve_depot_owners_maps_depotfromapp_candidates_and_unknown() {
    let provider = |app: &str| -> serde_json::Value {
        match app {
            "100" => json!({
                "depots": {
                    "200": {"depotfromapp": "300"},
                    "201": {},
                    "202": {}
                }
            }),
            "202" => json!({
                "common": {"name": "Base Content"},
                "depots": {"203": {}}
            }),
            _ => json!({}),
        }
    };
    let owners = resolve_depot_owners("100", &["100", "200", "202", "203", "204"], &provider);
    assert_eq!(owners.get("100"), Some(&Some("100".to_string())));
    assert_eq!(owners.get("200"), Some(&Some("100".to_string())));
    assert_eq!(owners.get("202"), Some(&Some("100".to_string())));
    assert_eq!(owners.get("203"), Some(&Some("202".to_string())));
    assert_eq!(owners.get("204"), Some(&None));
}

#[test]
fn local_manifest_lookup_and_filelist_failures() {
    let dir = TempDir::new("ddmod_manifest");
    let tmp = dir.path().join("tmp");
    let cwd = dir.path().join("cwd").join("manifests");
    let steam = dir.path().join("steam");
    touch(&tmp.join("10_20.manifest"), b"");
    touch(&cwd.join("10_20.manifest"), b"cwdbytes");
    touch(
        &steam.join("depotcache").join("10_20.manifest"),
        b"steambytes",
    );
    let dirs = vec![tmp.clone(), cwd.clone()];
    let found = find_local_manifest_bytes("10", "20", &dirs, Some(&steam));
    assert_eq!(found.as_deref(), Some(b"cwdbytes".as_slice()));

    let dirs2 = vec![tmp.clone()];
    let found2 = find_local_manifest_bytes("10", "20", &dirs2, Some(&steam));
    assert_eq!(found2.as_deref(), Some(b"steambytes".as_slice()));

    touch(
        &steam
            .join("config")
            .join("depotcache")
            .join("10_30.manifest"),
        b"configbytes",
    );
    let found3 = find_local_manifest_bytes("10", "30", &dirs2, Some(&steam));
    assert_eq!(found3.as_deref(), Some(b"configbytes".as_slice()));
    assert_eq!(
        find_local_manifest_bytes("10", "99", &dirs2, Some(&steam)),
        None
    );

    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let out = write_ddmod_filelist(
        "10",
        "30",
        &"11".repeat(32),
        &["Data"],
        &dirs2,
        Some(&steam),
        &tmp,
        &log,
    );
    assert_eq!(out, None);
    assert!(logs.borrow()[0].contains("DDMod filelist: manifest decode failed"));

    let out_missing = write_ddmod_filelist(
        "10",
        "99",
        &"11".repeat(32),
        &["Data"],
        &dirs2,
        Some(&steam),
        &tmp,
        &log,
    );
    assert_eq!(out_missing, None);
    let out_empty_key =
        write_ddmod_filelist("10", "30", "", &["Data"], &dirs2, Some(&steam), &tmp, &log);
    assert_eq!(out_empty_key, None);
}

#[test]
fn move_manifests_to_depotcache_moves_tmp_and_copies_staging() {
    let dir = TempDir::new("ddmod_move");
    let tmp = dir.path().join("tmp");
    let staging = dir.path().join("staging");
    let dest = dir.path().join("dest");
    touch(&tmp.join("10_20.manifest"), b"tmp-manifest");
    touch(&tmp.join("unrelated.txt"), b"ignored");
    touch(&staging.join("30_40.manifest"), b"staging-manifest");
    let mut dict = BTreeMap::new();
    dict.insert("10".to_string(), "20".to_string());
    dict.insert("30".to_string(), "40".to_string());
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    move_manifests_to_depotcache(&dest, &dict, &tmp, &staging, &log);
    assert!(dest.join("depotcache").join("10_20.manifest").exists());
    assert_eq!(
        fs::read(dest.join("depotcache").join("30_40.manifest")).unwrap(),
        b"staging-manifest"
    );
    assert!(!tmp.exists());
    assert!(logs.borrow()[0].contains("Manifests placed in depotcache"));
}
