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

//! Tests for the manifest preserver (`sff/manifest_watcher/preserver.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use common::TempDir;
use serde_json::json;
use sff_core::manifest_preserver::{
    backup_manifest, existing_watcher_dirs, is_preserve_enabled_value, polling_restore_pass,
    restore_manifest, watcher_dirs,
};

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn preserve_setting_parsing() {
    assert!(is_preserve_enabled_value(None));
    assert!(is_preserve_enabled_value(Some(&json!(true))));
    assert!(is_preserve_enabled_value(Some(&json!(""))));
    assert!(is_preserve_enabled_value(Some(&json!("True"))));
    assert!(is_preserve_enabled_value(Some(&json!(1))));
    assert!(!is_preserve_enabled_value(Some(&json!(false))));
    assert!(!is_preserve_enabled_value(Some(&json!("false"))));
    assert!(!is_preserve_enabled_value(Some(&json!(" FALSE "))));
    assert!(!is_preserve_enabled_value(Some(&json!("0"))));
    assert!(!is_preserve_enabled_value(Some(&json!("no"))));
}

#[test]
fn restore_manifest_copies_from_staging() {
    let tmp = TempDir::new("mp-restore");
    let staging = tmp.path().join("manifests");
    let depotcache = tmp.path().join("steam/depotcache");
    fs::create_dir_all(&depotcache).unwrap();
    let manifest_name = "730_1234567890.manifest";
    write_file(&staging.join(manifest_name), b"manifest-bytes");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let dest = depotcache.join(manifest_name);

    assert!(restore_manifest(&dest, &staging, true, &log));
    assert_eq!(fs::read(&dest).unwrap(), b"manifest-bytes");
    assert!(logs.borrow().iter().any(|line| line
        == &format!(
            "restore_manifest: restored {} from staging dir",
            dest.display()
        )));

    // Destination already exists -> leave it alone.
    write_file(&dest, b"newer");
    assert!(!restore_manifest(&dest, &staging, true, &log));
    assert_eq!(fs::read(&dest).unwrap(), b"newer");

    // Disabled -> false even when file missing.
    fs::remove_file(&dest).unwrap();
    assert!(!restore_manifest(&dest, &staging, false, &log));
    assert!(!dest.exists());

    // No staged copy -> false.
    let other = depotcache.join("999_1.manifest");
    assert!(!restore_manifest(&other, &staging, true, &log));
    assert!(!other.exists());

    // Staging dir missing -> false.
    let missing_staging = tmp.path().join("no-staging");
    assert!(!restore_manifest(&dest, &missing_staging, true, &log));
    assert!(!dest.exists());
}

#[test]
fn polling_pass_restores_removed_and_resnapshots() {
    let tmp = TempDir::new("mp-poll");
    let staging = tmp.path().join("manifests");
    let depotcache = tmp.path().join("depotcache");
    fs::create_dir_all(&depotcache).unwrap();
    write_file(&depotcache.join("1.manifest"), b"one");
    write_file(&depotcache.join("2.manifest"), b"two");
    write_file(&staging.join("1.manifest"), b"one");
    write_file(&staging.join("2.manifest"), b"two");

    let mut seen: BTreeSet<String> = ["1.manifest", "2.manifest"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let log = |_: &str| {};

    // Nothing removed -> no restores.
    assert_eq!(
        polling_restore_pass(&depotcache, &mut seen, &staging, true, &log),
        0
    );

    // Steam removes 2.manifest; it is restored from staging and seen again.
    fs::remove_file(depotcache.join("2.manifest")).unwrap();
    assert_eq!(
        polling_restore_pass(&depotcache, &mut seen, &staging, true, &log),
        1
    );
    assert_eq!(fs::read(depotcache.join("2.manifest")).unwrap(), b"two");
    assert!(seen.contains("2.manifest"));

    // Next pass does not re-fire.
    assert_eq!(
        polling_restore_pass(&depotcache, &mut seen, &staging, true, &log),
        0
    );

    // Removed and not in staging -> not restored, dropped from seen.
    fs::remove_file(staging.join("1.manifest")).unwrap();
    fs::remove_file(depotcache.join("1.manifest")).unwrap();
    assert_eq!(
        polling_restore_pass(&depotcache, &mut seen, &staging, true, &log),
        0
    );
    assert!(!seen.contains("1.manifest"));
}

#[test]
fn watcher_dirs_and_backup_shim() {
    let tmp = TempDir::new("mp-dirs");
    let steam = tmp.path().join("steam");
    assert_eq!(
        watcher_dirs(&steam),
        vec![steam.join("depotcache"), steam.join("config/depotcache")]
    );
    fs::create_dir_all(steam.join("config/depotcache")).unwrap();
    assert_eq!(
        existing_watcher_dirs(&steam),
        vec![steam.join("config/depotcache")]
    );
    assert!(existing_watcher_dirs(&tmp.path().join("missing")).is_empty());

    assert_eq!(
        backup_manifest(Path::new("/lib"), 730, "gid", Path::new("/src")),
        None
    );
}
