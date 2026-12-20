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

//! Integration tests for Steam path resolution (port of `sff/steam_path.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::TempDir;
use sff_core::library::resolve_path;
use sff_core::steam_path::{
    SteamPathError, first_valid_path, linux_steam_candidates, linux_steam_probe,
    resolve_steam_path, validate_steam_path,
};

fn make_steam_dir(base: &Path) -> PathBuf {
    fs::create_dir_all(base.join("steamapps")).unwrap();
    base.to_path_buf()
}

#[test]
fn validate_steam_path_requires_a_steamapps_directory() {
    let tmp = TempDir::new("steam-path-validate");
    let valid = make_steam_dir(&tmp.path().join("valid"));
    assert!(validate_steam_path(Some(&valid)));
    assert!(!validate_steam_path(Some(tmp.path())));
    assert!(!validate_steam_path(Some(&tmp.path().join("missing"))));
    assert!(!validate_steam_path(None));
}

#[test]
fn linux_candidates_are_listed_in_order() {
    let home = Path::new("/home/user");
    let candidates = linux_steam_candidates(home);
    assert_eq!(
        candidates,
        vec![
            PathBuf::from("/home/user/.steam/steam"),
            PathBuf::from("/home/user/.local/share/Steam"),
            PathBuf::from("/home/user/.var/app/com.valvesoftware.Steam/data/Steam"),
            PathBuf::from("/home/user/snap/steam/common/.steam/steam"),
        ]
    );
}

#[test]
fn linux_probe_picks_the_first_existing_candidate() {
    let tmp = TempDir::new("steam-path-linux");
    let home = tmp.path();
    assert!(linux_steam_probe(home).is_none());

    make_steam_dir(&home.join(".local").join("share").join("Steam"));
    make_steam_dir(
        &home
            .join(".var")
            .join("app")
            .join("com.valvesoftware.Steam")
            .join("data")
            .join("Steam"),
    );
    let found = linux_steam_probe(home).unwrap();
    assert_eq!(
        found,
        resolve_path(&home.join(".local").join("share").join("Steam")).unwrap()
    );

    make_steam_dir(&home.join(".steam").join("steam"));
    let found = linux_steam_probe(home).unwrap();
    assert_eq!(
        found,
        resolve_path(&home.join(".steam").join("steam")).unwrap()
    );
}

#[test]
fn first_valid_path_skips_invalid_probes_and_errors_when_none_match() {
    let tmp = TempDir::new("steam-path-probes");
    let valid = make_steam_dir(&tmp.path().join("steam"));
    let invalid = tmp.path().join("not_steam");
    fs::create_dir_all(&invalid).unwrap();

    let none_probe = || None;
    let invalid_probe = || Some(invalid.clone());
    let valid_probe = || Some(valid.clone());
    let probes: [&dyn Fn() -> Option<PathBuf>; 3] = [&none_probe, &invalid_probe, &valid_probe];
    assert_eq!(first_valid_path(&probes).unwrap(), valid);

    let dead: [&dyn Fn() -> Option<PathBuf>; 2] = [&none_probe, &invalid_probe];
    assert_eq!(
        first_valid_path(&dead).unwrap_err(),
        SteamPathError::NotFound
    );
}

#[test]
fn resolve_steam_path_uses_manual_fallback_and_reports_changes() {
    let tmp = TempDir::new("steam-path-resolve");
    let valid = make_steam_dir(&tmp.path().join("steam"));
    let none_probe = || None;
    let valid_probe = || Some(valid.clone());
    let manual = || Some(valid.clone());

    let probes: [&dyn Fn() -> Option<PathBuf>; 1] = [&valid_probe];
    let first = resolve_steam_path(None, &probes, Some(&manual)).unwrap();
    assert_eq!(first.path, valid);
    assert!(first.changed);
    let canonical = fs::canonicalize(&valid)
        .unwrap()
        .to_string_lossy()
        .trim_start_matches("\\\\?\\")
        .to_string();
    assert_eq!(first.resolved, canonical);

    let again = resolve_steam_path(Some(&first.resolved), &probes, Some(&manual)).unwrap();
    assert!(!again.changed);

    let dead: [&dyn Fn() -> Option<PathBuf>; 1] = [&none_probe];
    let manual_resolved = resolve_steam_path(None, &dead, Some(&manual)).unwrap();
    assert_eq!(manual_resolved.path, valid);
    assert_eq!(
        resolve_steam_path(None, &dead, None).unwrap_err(),
        SteamPathError::NotFound
    );
}
