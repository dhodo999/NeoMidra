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

//! Integration tests for `libraryfolders.vdf` helpers.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::TempDir;
use sff_core::library::{ensure_library_has_app, library_folders_path, resolve_path, steam_libs};
use sff_core::vdf::Vdf;

fn vdf_path(path: &Path) -> String {
    path.display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

fn write_library_folders(steam: &Path, libs: &[(u32, &Path, bool)]) {
    let mut text = String::from("\"libraryfolders\"\n{\n");
    for (key, lib, with_apps) in libs {
        text.push_str(&format!("\t\"{key}\"\n\t{{\n"));
        text.push_str(&format!("\t\t\"path\"\t\t\"{}\"\n", vdf_path(lib)));
        text.push_str("\t\t\"label\"\t\t\"\"\n");
        if *with_apps {
            text.push_str("\t\t\"apps\"\n\t\t{\n\t\t\t\"228980\"\t\t\"1234\"\n\t\t}\n");
        }
        text.push_str("\t}\n");
    }
    text.push_str("\t\"contentstatsid\"\t\t\"-1234567890\"\n}\n");
    let target = steam.join("config").join("libraryfolders.vdf");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(target, text).unwrap();
}

fn read_library_folders(steam: &Path) -> Vdf {
    let text = fs::read_to_string(library_folders_path(steam)).unwrap();
    Vdf::parse(&text).unwrap()
}

#[test]
fn library_folders_path_is_config_relative() {
    let steam = Path::new("steamroot");
    assert_eq!(
        library_folders_path(steam),
        steam.join("config").join("libraryfolders.vdf")
    );
}

#[test]
fn steam_libs_returns_existing_dirs_in_file_order() {
    let tmp = TempDir::new("libs");
    let steam = tmp.path().join("steam");
    let lib0 = tmp.path().join("lib0");
    let lib1 = tmp.path().join("lib1");
    fs::create_dir_all(&lib0).unwrap();
    write_library_folders(&steam, &[(0, &lib0, true), (1, &lib1, false)]);

    let libs = steam_libs(&steam).unwrap();
    assert_eq!(libs, vec![lib0]);
}

#[test]
fn steam_libs_errors_when_the_file_is_missing() {
    let tmp = TempDir::new("libs-missing");
    assert!(steam_libs(tmp.path()).is_err());
}

#[test]
fn steam_libs_without_libraryfolders_block_is_empty() {
    let tmp = TempDir::new("libs-empty");
    let config = tmp.path().join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("libraryfolders.vdf"), "\"other\"\n{\n}\n").unwrap();
    assert_eq!(steam_libs(tmp.path()).unwrap(), Vec::<PathBuf>::new());
}

#[test]
fn ensure_library_adds_app_and_is_idempotent() {
    let tmp = TempDir::new("ensure-add");
    let steam = tmp.path().join("steam");
    let lib0 = tmp.path().join("lib0");
    fs::create_dir_all(&lib0).unwrap();
    write_library_folders(&steam, &[(0, &lib0, true)]);

    assert!(ensure_library_has_app(&steam, &lib0, 730).unwrap());
    let doc = read_library_folders(&steam);
    assert_eq!(
        doc.enter_str(&["libraryfolders", "0", "apps", "730"]),
        Some("1")
    );
    assert_eq!(
        doc.enter_str(&["libraryfolders", "0", "apps", "228980"]),
        Some("1234")
    );
    assert_eq!(doc.enter_str(&["libraryfolders", "0", "label"]), Some(""));
    assert_eq!(
        doc.enter_str(&["libraryfolders", "contentstatsid"]),
        Some("-1234567890")
    );

    assert!(!ensure_library_has_app(&steam, &lib0, 730).unwrap());
}

#[test]
fn ensure_library_creates_missing_entry_with_next_index() {
    let tmp = TempDir::new("ensure-new");
    let steam = tmp.path().join("steam");
    let lib0 = tmp.path().join("lib0");
    let lib1 = tmp.path().join("lib1");
    fs::create_dir_all(&lib0).unwrap();
    write_library_folders(&steam, &[(0, &lib0, true)]);
    fs::create_dir_all(&lib1).unwrap();

    assert!(ensure_library_has_app(&steam, &lib1, 440).unwrap());
    let doc = read_library_folders(&steam);
    assert_eq!(
        doc.enter_str(&["libraryfolders", "1", "apps", "440"]),
        Some("1")
    );

    let written = doc
        .enter_str(&["libraryfolders", "1", "path"])
        .unwrap()
        .to_string();
    assert!(
        !written.starts_with(r"\\?\"),
        "path must be written without the Windows verbatim prefix: {written}"
    );
    assert_eq!(
        resolve_path(Path::new(&written)).unwrap(),
        resolve_path(&lib1).unwrap()
    );
    let resolved = |path: &Path| resolve_path(path).unwrap();
    assert_eq!(
        steam_libs(&steam)
            .unwrap()
            .iter()
            .map(|path| resolved(path))
            .collect::<Vec<_>>(),
        vec![resolved(&lib0), resolved(&lib1)]
    );
}

#[test]
fn ensure_library_matches_entries_by_resolved_path() {
    let tmp = TempDir::new("ensure-resolve");
    let steam = tmp.path().join("steam");
    let lib0 = tmp.path().join("lib0");
    fs::create_dir_all(&lib0).unwrap();
    // The entry is written with a "." component so only path resolution can match it.
    let odd_path = lib0.join(".");
    write_library_folders(&steam, &[(0, &odd_path, false)]);

    assert!(ensure_library_has_app(&steam, &lib0, 730).unwrap());
    let doc = read_library_folders(&steam);
    assert_eq!(
        doc.enter_str(&["libraryfolders", "0", "apps", "730"]),
        Some("1")
    );
    assert!(
        doc.get_block("libraryfolders")
            .unwrap()
            .get_block("1")
            .is_none()
    );
}

#[test]
fn ensure_library_returns_false_when_file_is_missing() {
    let tmp = TempDir::new("ensure-nofile");
    assert!(!ensure_library_has_app(tmp.path(), tmp.path(), 730).unwrap());
}
