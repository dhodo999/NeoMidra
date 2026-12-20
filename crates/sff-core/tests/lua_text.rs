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

//! Integration tests for Lua text parsing, cache usability checks and DLC
//! line appending (port of `endpoints.py` helpers and `dlc_appid_enricher.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeSet;
use std::fs;

use common::TempDir;
use sff_core::lua_text::{
    append_depotless_lines, cached_lua_usable, existing_addappid_ids, has_depot_keys,
    lua_missing_pins, missing_depotless_ids, parse_manifest_pins,
};

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(depot, gid)| (depot.to_string(), gid.to_string()))
        .collect()
}

#[test]
fn parse_manifest_pins_extracts_depot_gid_pairs_in_order() {
    let text = concat!(
        "setManifestid(731, \"111\")\n",
        "setManifestid( 732 , 222 )\n",
        "setManifestid(733)\n",
        "addappid(731, 1, \"key\")\n",
        "setManifestid(731, \"111\")\n",
    );
    assert_eq!(
        parse_manifest_pins(text),
        pairs(&[("731", "111"), ("732", "222"), ("731", "111")])
    );
}

#[test]
fn has_depot_keys_detects_the_keyed_zero_flag_form() {
    assert!(has_depot_keys("addappid(731, 0, \"abc\")"));
    assert!(has_depot_keys("addappid( 731 ,0,  \"abc\" )"));
    assert!(!has_depot_keys("addappid(731, 1, \"abc\")"));
    assert!(!has_depot_keys("addappid(731)"));
    assert!(!has_depot_keys(""));
}

#[test]
fn cached_lua_usable_requires_keys_and_present_manifests() {
    let tmp = TempDir::new("lua-usable");
    let depotcache = tmp.path().join("depotcache");
    fs::create_dir_all(&depotcache).unwrap();
    let lua = tmp.path().join("730.lua");

    assert_eq!(
        cached_lua_usable(&tmp.path().join("absent.lua"), Some(&depotcache)),
        (false, "unreadable".to_string())
    );

    fs::write(
        &lua,
        "addappid(731, 1, \"key\")\nsetManifestid(731, \"111\")\n",
    )
    .unwrap();
    assert_eq!(
        cached_lua_usable(&lua, Some(&depotcache)),
        (false, "no depot keys".to_string())
    );

    fs::write(
        &lua,
        "addappid(731, 0, \"key\")\nsetManifestid(731, \"111\")\n",
    )
    .unwrap();
    assert_eq!(
        cached_lua_usable(&lua, Some(&depotcache)),
        (false, "missing manifest 731_111".to_string())
    );

    fs::write(depotcache.join("731_111.manifest"), b"m").unwrap();
    assert_eq!(
        cached_lua_usable(&lua, Some(&depotcache)),
        (true, String::new())
    );

    // Without a depotcache the pins are not checked.
    assert_eq!(cached_lua_usable(&lua, None), (true, String::new()));

    // Keyed Lua without pins is usable.
    fs::write(&lua, "addappid(731, 0, \"key\")\n").unwrap();
    assert_eq!(
        cached_lua_usable(&lua, Some(&depotcache)),
        (true, String::new())
    );
}

#[test]
fn lua_missing_pins_lists_only_missing_manifests_when_keys_exist() {
    let tmp = TempDir::new("lua-missing-pins");
    let depotcache = tmp.path().join("depotcache");
    fs::create_dir_all(&depotcache).unwrap();
    fs::write(depotcache.join("731_111.manifest"), b"m").unwrap();
    let lua = tmp.path().join("730.lua");

    assert!(lua_missing_pins(&lua, Some(&depotcache)).is_empty());

    fs::write(
        &lua,
        "addappid(731, 1, \"key\")\nsetManifestid(732, \"222\")\n",
    )
    .unwrap();
    assert!(lua_missing_pins(&lua, Some(&depotcache)).is_empty());

    fs::write(
        &lua,
        "addappid(731, 0, \"key\")\nsetManifestid(731, \"111\")\nsetManifestid(732, \"222\")\n",
    )
    .unwrap();
    assert_eq!(
        lua_missing_pins(&lua, Some(&depotcache)),
        pairs(&[("732", "222")])
    );
    assert!(lua_missing_pins(&lua, None).is_empty());
}

#[test]
fn existing_addappid_ids_matches_plain_and_keyed_lines() {
    let text = concat!(
        "addappid(123)\n",
        "addappid(456, 1, \"ABCD\")\n",
        "addappid(789, 0, \"abc\")\n",
        "ADDAPPID( 321 ) -- comment\n",
        "addappid(999, 2, \"x\")\n",
        "addappid(abc)\n",
        "setManifestid(731, \"111\")\n",
    );
    let ids = existing_addappid_ids(text);
    assert_eq!(ids, BTreeSet::from([123u64, 321, 456, 789]));
}

#[test]
fn append_depotless_lines_keeps_newline_handling() {
    let tmp = TempDir::new("lua-append");
    let lua = tmp.path().join("730.lua");

    assert_eq!(append_depotless_lines(&lua, &[]).unwrap(), 0);
    assert!(!lua.exists());

    fs::write(&lua, "addappid(730)\n").unwrap();
    assert_eq!(append_depotless_lines(&lua, &[800, 900]).unwrap(), 2);
    assert_eq!(
        fs::read_to_string(&lua).unwrap(),
        "addappid(730)\naddappid(800)\naddappid(900)\n"
    );

    fs::write(&lua, "addappid(730)").unwrap();
    assert_eq!(append_depotless_lines(&lua, &[800]).unwrap(), 1);
    assert_eq!(
        fs::read_to_string(&lua).unwrap(),
        "addappid(730)\naddappid(800)\n"
    );

    let fresh = tmp.path().join("fresh.lua");
    assert_eq!(append_depotless_lines(&fresh, &[800]).unwrap(), 1);
    assert_eq!(fs::read_to_string(&fresh).unwrap(), "addappid(800)\n");
}

#[test]
fn missing_depotless_ids_filters_existing_and_parent_sorted() {
    let existing = BTreeSet::from([900u64]);
    assert_eq!(
        missing_depotless_ids(&[900, 800, 730, 800], &existing, 730),
        vec![800]
    );
    assert!(missing_depotless_ids(&[], &existing, 730).is_empty());
}
