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

//! Integration tests for the recent-files list.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;

use common::TempDir;
use sff_core::recent_files::{MAX_RECENT_FILES, RecentError, RecentFiles};

fn touch(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, b"x").unwrap();
}

#[test]
fn open_missing_file_starts_empty() {
    let tmp = TempDir::new("recent-missing");
    let manager = RecentFiles::open(tmp.path().join("recent_files.json")).unwrap();
    assert!(manager.get_all().unwrap().is_empty());
}

#[test]
fn open_empty_file_and_corrupt_file() {
    let tmp = TempDir::new("recent-corrupt");
    let empty_path = tmp.path().join("empty.json");
    fs::write(&empty_path, "   ").unwrap();
    assert!(
        RecentFiles::open(empty_path)
            .unwrap()
            .get_all()
            .unwrap()
            .is_empty()
    );

    let bad_path = tmp.path().join("bad.json");
    fs::write(&bad_path, "{not json").unwrap();
    assert!(matches!(
        RecentFiles::open(bad_path.clone()),
        Err(RecentError::Json(_))
    ));
    assert!(RecentFiles::empty(bad_path).get_all().unwrap().is_empty());
}

#[test]
fn add_moves_to_front_dedupes_and_caps_the_list() {
    let tmp = TempDir::new("recent-add");
    let path = tmp.path().join("recent_files.json");
    let manager = RecentFiles::open(path.clone()).unwrap();

    let mut files = Vec::new();
    for index in 0..(MAX_RECENT_FILES + 2) {
        let file = tmp.path().join(format!("f{index}.lua"));
        touch(&file);
        manager.add(&file).unwrap();
        files.push(file);
    }

    let listed = manager.get_all().unwrap();
    assert_eq!(listed.len(), MAX_RECENT_FILES);
    assert_eq!(listed[0], files[files.len() - 1]);
    assert_eq!(listed[listed.len() - 1], files[2]);

    // Re-adding an existing entry moves it to the front without duplicating.
    manager.add(&files[2]).unwrap();
    let listed = manager.get_all().unwrap();
    assert_eq!(listed.len(), MAX_RECENT_FILES);
    assert_eq!(listed[0], files[2]);

    let reopened = RecentFiles::open(path).unwrap();
    assert_eq!(reopened.get_all().unwrap(), listed);
}

#[test]
fn get_all_prunes_missing_files_and_persists() {
    let tmp = TempDir::new("recent-prune");
    let path = tmp.path().join("recent_files.json");
    let first = tmp.path().join("first.lua");
    let second = tmp.path().join("second.lua");
    touch(&first);
    touch(&second);

    let manager = RecentFiles::open(path.clone()).unwrap();
    manager.add(&first).unwrap();
    manager.add(&second).unwrap();
    fs::remove_file(&first).unwrap();

    let listed = manager.get_all().unwrap();
    assert_eq!(listed, vec![second.clone()]);
    let reopened = RecentFiles::open(path).unwrap();
    assert_eq!(reopened.get_all().unwrap(), vec![second]);
}

#[test]
fn remove_and_clear_persist() {
    let tmp = TempDir::new("recent-remove");
    let path = tmp.path().join("recent_files.json");
    let first = tmp.path().join("a.lua");
    let second = tmp.path().join("b.lua");
    touch(&first);
    touch(&second);

    let manager = RecentFiles::open(path.clone()).unwrap();
    manager.add(&first).unwrap();
    manager.add(&second).unwrap();

    assert!(manager.remove(&second).unwrap());
    assert!(!manager.remove(&second).unwrap());
    assert_eq!(
        RecentFiles::open(path.clone()).unwrap().get_all().unwrap(),
        vec![first.clone()]
    );

    manager.clear().unwrap();
    assert!(manager.get_all().unwrap().is_empty());
    assert!(
        RecentFiles::open(path)
            .unwrap()
            .get_all()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn save_writes_indented_json_object() {
    let tmp = TempDir::new("recent-format");
    let path = tmp.path().join("recent_files.json");
    let file = tmp.path().join("x.lua");
    touch(&file);
    let manager = RecentFiles::open(path.clone()).unwrap();
    manager.add(&file).unwrap();

    let text = fs::read_to_string(&path).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    let files = parsed["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert!(text.contains('\n'));
}
