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

//! Integration tests for Lua/manifest install helpers (port of
//! `sff/steam_tools_compat.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;

use common::TempDir;
use sff_core::steam_tools::{
    detect_manifest_appid_and_gid, install_lua_to_steam, list_lua_folder_files,
    migrate_lua_folder_files, remove_acf_and_manifests, remove_lua_from_steam,
    sync_manifest_to_config_depotcache,
};

#[test]
fn install_lua_copies_into_stplug_in_and_overwrites() {
    let tmp = TempDir::new("st-install");
    let steam = tmp.path().join("steam");
    let src = tmp.path().join("saved_lua").join("730.lua");
    fs::create_dir_all(src.parent().unwrap()).unwrap();
    fs::write(&src, "-- lua v1\naddappid(730)\n").unwrap();

    assert!(install_lua_to_steam(&steam, "730", &src).unwrap());
    let dest = steam.join("config").join("stplug-in").join("730.lua");
    assert_eq!(
        fs::read_to_string(&dest).unwrap(),
        "-- lua v1\naddappid(730)\n"
    );

    fs::write(&src, "-- lua v2\n").unwrap();
    assert!(install_lua_to_steam(&steam, "730", &src).unwrap());
    assert_eq!(fs::read_to_string(&dest).unwrap(), "-- lua v2\n");

    assert!(!install_lua_to_steam(&steam, "731", &tmp.path().join("missing.lua")).unwrap());
    assert!(
        !steam
            .join("config")
            .join("stplug-in")
            .join("731.lua")
            .exists()
    );
}

#[test]
fn detect_manifest_appid_and_gid_reads_canonical_names() {
    assert_eq!(
        detect_manifest_appid_and_gid(std::path::Path::new("/x/731_123456.manifest")),
        Some(("731".to_string(), "123456".to_string()))
    );
    assert_eq!(
        detect_manifest_appid_and_gid(std::path::Path::new("731_abc.manifest")),
        None
    );
    assert_eq!(
        detect_manifest_appid_and_gid(std::path::Path::new("novalue.manifest")),
        None
    );
    assert_eq!(
        detect_manifest_appid_and_gid(std::path::Path::new("731_111_extra.manifest")),
        None
    );
    assert_eq!(
        detect_manifest_appid_and_gid(std::path::Path::new("_111.manifest")),
        None
    );
}

#[test]
fn sync_manifest_copies_to_config_depotcache() {
    let tmp = TempDir::new("st-sync");
    let steam = tmp.path().join("steam");
    let source = steam.join("depotcache").join("731_111.manifest");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, b"MANIFEST").unwrap();

    assert!(sync_manifest_to_config_depotcache(&steam, &source).unwrap());
    let copied = steam
        .join("config")
        .join("depotcache")
        .join("731_111.manifest");
    assert_eq!(fs::read(&copied).unwrap(), b"MANIFEST");

    // Already inside config/depotcache: nothing to copy, still true.
    assert!(sync_manifest_to_config_depotcache(&steam, &copied).unwrap());
    assert!(!sync_manifest_to_config_depotcache(&steam, &steam.join("missing.manifest")).unwrap());
}

#[test]
fn remove_lua_deletes_stplug_in_and_stray_files() {
    let tmp = TempDir::new("st-remove-lua");
    let steam = tmp.path().join("steam");
    let stplug = steam.join("config").join("stplug-in");
    fs::create_dir_all(&stplug).unwrap();
    fs::write(stplug.join("730.lua"), "x").unwrap();
    fs::write(steam.join("config").join("730.lua"), "x").unwrap();
    fs::write(stplug.join("731.lua"), "keep").unwrap();

    assert!(remove_lua_from_steam(&steam, "730").unwrap());
    assert!(!stplug.join("730.lua").exists());
    assert!(!steam.join("config").join("730.lua").exists());
    assert!(stplug.join("731.lua").exists());

    // Idempotent when nothing is there.
    assert!(remove_lua_from_steam(&steam, "730").unwrap());
}

#[test]
fn remove_acf_and_manifests_counts_deletions_across_caches() {
    let tmp = TempDir::new("st-remove-acf");
    let steam = tmp.path().join("steam");
    let depotcache = steam.join("depotcache");
    let config_cache = steam.join("config").join("depotcache");
    fs::create_dir_all(&depotcache).unwrap();
    fs::create_dir_all(&config_cache).unwrap();
    fs::write(depotcache.join("731_111.manifest"), b"a").unwrap();
    fs::write(config_cache.join("731_111.manifest"), b"a").unwrap();
    fs::write(config_cache.join("732_222.manifest"), b"b").unwrap();
    fs::write(depotcache.join("999_999.manifest"), b"unrelated").unwrap();
    let acf = steam.join("steamapps").join("appmanifest_730.acf");
    fs::create_dir_all(acf.parent().unwrap()).unwrap();
    fs::write(&acf, "x").unwrap();

    let mounted = BTreeMap::from([
        ("731".to_string(), "111".to_string()),
        ("732".to_string(), "222".to_string()),
        ("733".to_string(), "333".to_string()),
    ]);
    let deleted = remove_acf_and_manifests(&steam, &mounted, Some(&acf)).unwrap();
    assert_eq!(deleted, 4);
    assert!(!depotcache.join("731_111.manifest").exists());
    assert!(!config_cache.join("731_111.manifest").exists());
    assert!(!config_cache.join("732_222.manifest").exists());
    assert!(!acf.exists());
    assert!(depotcache.join("999_999.manifest").exists());

    // Without acf_path the manifest count still works; nothing left to delete.
    assert_eq!(remove_acf_and_manifests(&steam, &mounted, None).unwrap(), 0);
}

#[test]
fn lua_folder_migration_lists_and_moves_new_files_safely() {
    let tmp = TempDir::new("st-lua-migrate");
    let steam = tmp.path().join("steam");
    let source = steam.join("config").join("lua");
    let target = steam.join("config").join("stplug-in");
    fs::create_dir_all(&source).unwrap();
    fs::write(source.join("aaa.lua"), "addappid(1)\n").unwrap();
    fs::write(source.join("bbb.lua"), "addappid(2)\n").unwrap();
    fs::write(source.join("notes.txt"), "ignore").unwrap();
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("bbb.lua"), "existing").unwrap();
    assert_eq!(list_lua_folder_files(&steam), vec!["aaa.lua", "bbb.lua"]);
    assert!(list_lua_folder_files(&tmp.path().join("missing")).is_empty());

    let report = migrate_lua_folder_files(
        &steam,
        &[
            "aaa.lua".to_string(),
            "bbb.lua".to_string(),
            "missing.lua".to_string(),
            "../evil.lua".to_string(),
        ],
    )
    .unwrap();
    assert_eq!(report.moved, 1);
    assert_eq!(report.skipped, 1);
    assert_eq!(report.missing, 2);
    assert_eq!(
        report.handled,
        vec!["aaa.lua".to_string(), "bbb.lua".to_string()]
    );
    assert!(!source.join("aaa.lua").exists());
    assert!(source.join("bbb.lua").exists());
    assert_eq!(
        fs::read_to_string(target.join("aaa.lua")).unwrap(),
        "addappid(1)\n"
    );
    assert_eq!(
        fs::read_to_string(target.join("bbb.lua")).unwrap(),
        "existing"
    );
    assert!(!tmp.path().join("evil.lua").exists());
}
