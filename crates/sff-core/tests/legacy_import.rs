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

//! Tests for importing data from a legacy SteaMidra installation.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use sff_core::legacy_import::{import_legacy_data, is_legacy_data_dir, summarize_legacy_data};

fn write(path: &std::path::Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

#[test]
fn legacy_import_copies_known_files_and_directories_only() {
    let tmp = TempDir::new("legacy-copy");
    let source = tmp.path().join("legacy");
    let target = tmp.path().join("data");
    write(&source.join("settings.bin"), "settings");
    write(&source.join(".sff_encryption_key"), "key");
    write(&source.join("recent_files.json"), "[]");
    write(&source.join("saved_lua").join("730.lua"), "addappid(730)");
    write(
        &source.join("saved_lua").join("nested").join("731.lua"),
        "addappid(731)",
    );
    write(&source.join("manifests").join("731_1.manifest"), "manifest");
    write(
        &source.join("store_metadata").join("games_appid.json"),
        "{}",
    );
    write(
        &source
            .join("provider_cache")
            .join("fallback_depotkeys.json"),
        "{}",
    );
    write(&source.join("unrelated.txt"), "ignore me");
    assert!(is_legacy_data_dir(&source));
    assert!(!is_legacy_data_dir(&tmp.path().join("empty")));
    let summary = summarize_legacy_data(&source);
    assert!(summary.has_settings);
    assert_eq!(summary.saved_lua, 2);
    assert_eq!(summary.manifests, 1);
    assert_eq!(summary.files, 8);

    let report = import_legacy_data(&source, &target, false).unwrap();
    assert_eq!(report.imported_files, 8);
    assert_eq!(report.skipped_files, 0);
    assert!(report.errors.is_empty());
    assert_eq!(
        fs::read_to_string(target.join("settings.bin")).unwrap(),
        "settings"
    );
    assert_eq!(
        fs::read_to_string(target.join(".sff_encryption_key")).unwrap(),
        "key"
    );
    assert_eq!(
        fs::read_to_string(target.join("saved_lua").join("730.lua")).unwrap(),
        "addappid(730)"
    );
    assert_eq!(
        fs::read_to_string(target.join("saved_lua").join("nested").join("731.lua")).unwrap(),
        "addappid(731)"
    );
    assert_eq!(
        fs::read_to_string(target.join("store_metadata").join("games_appid.json")).unwrap(),
        "{}"
    );
    assert!(!target.join("unrelated.txt").exists());
}

#[test]
fn legacy_import_skips_existing_until_overwrite_and_rejects_bad_sources() {
    let tmp = TempDir::new("legacy-skip");
    let source = tmp.path().join("legacy");
    let target = tmp.path().join("data");
    write(&source.join("settings.bin"), "old");
    write(&source.join("recent_files.json"), "old-recent");
    write(&target.join("settings.bin"), "new");
    let first = import_legacy_data(&source, &target, false).unwrap();
    assert_eq!(first.imported_files, 1);
    assert_eq!(first.skipped_files, 1);
    assert!(first.skipped.contains(&"settings.bin".to_string()));
    assert_eq!(
        fs::read_to_string(target.join("settings.bin")).unwrap(),
        "new"
    );
    assert_eq!(
        fs::read_to_string(target.join("recent_files.json")).unwrap(),
        "old-recent"
    );

    write(&source.join("settings.bin"), "updated");
    let overwrite = import_legacy_data(&source, &target, true).unwrap();
    assert_eq!(overwrite.imported_files, 2);
    assert_eq!(overwrite.skipped_files, 0);
    assert_eq!(
        fs::read_to_string(target.join("settings.bin")).unwrap(),
        "updated"
    );

    assert!(import_legacy_data(&tmp.path().join("missing"), &target, false).is_err());
    assert!(import_legacy_data(&source, &source, true).is_err());
}
