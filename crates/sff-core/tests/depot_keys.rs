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

//! Integration tests for the depot-key cache helpers (port of
//! `endpoints._trionine_depotkeys` file handling).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::time::UNIX_EPOCH;

use common::TempDir;
use sff_core::depot_keys::{load_cached_depotkeys, parse_depotkeys_json, save_cached_depotkeys};

fn mtime_secs(path: &std::path::Path) -> u64 {
    fs::metadata(path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[test]
fn parse_depotkeys_json_keeps_non_empty_string_entries() {
    let parsed = parse_depotkeys_json(r#"{"731":"abc","732":"","733":5,"734":null}"#);
    assert_eq!(
        parsed,
        BTreeMap::from([("731".to_string(), "abc".to_string())])
    );
}

#[test]
fn parse_depotkeys_json_rejects_non_objects_and_garbage() {
    assert!(parse_depotkeys_json("[1,2]").is_empty());
    assert!(parse_depotkeys_json("{}").is_empty());
    assert!(parse_depotkeys_json("not json").is_empty());
    assert!(parse_depotkeys_json(r#"{"731":7}"#).is_empty());
}

#[test]
fn load_cached_depotkeys_respects_max_age_and_rejects_bad_files() {
    let tmp = TempDir::new("depotkeys-cache");
    let path = tmp.path().join("trionine_depotkeys.json");
    assert!(load_cached_depotkeys(&path, 100, 1_000_000).is_none());

    fs::write(&path, r#"{"731":"abc"}"#).unwrap();
    let mtime = mtime_secs(&path);
    let fresh = load_cached_depotkeys(&path, 86_400, mtime + 10).unwrap();
    assert_eq!(fresh.get("731").map(String::as_str), Some("abc"));
    assert!(load_cached_depotkeys(&path, 86_400, mtime + 86_401).is_none());
    // A timestamp before the file mtime still counts as fresh.
    let before = load_cached_depotkeys(&path, 86_400, mtime.saturating_sub(50)).unwrap();
    assert_eq!(before.len(), 1);

    fs::write(&path, "broken").unwrap();
    assert!(load_cached_depotkeys(&path, 86_400, mtime + 1).is_none());

    fs::write(&path, "{}").unwrap();
    assert!(load_cached_depotkeys(&path, 86_400, mtime + 1).is_none());
}

#[test]
fn save_cached_depotkeys_round_trips() {
    let tmp = TempDir::new("depotkeys-save");
    let path = tmp.path().join("trionine_depotkeys.json");
    let keys = BTreeMap::from([
        ("731".to_string(), "abc".to_string()),
        ("732".to_string(), "def".to_string()),
    ]);
    save_cached_depotkeys(&path, &keys).unwrap();
    let loaded = load_cached_depotkeys(&path, 86_400, mtime_secs(&path)).unwrap();
    assert_eq!(loaded, keys);
}
