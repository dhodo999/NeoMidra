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

//! Integration tests for Lua generation, provider validation and redist parents.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;

use common::TempDir;
use serde_json::json;
use sff_core::lua::{
    LuaDepot, LuaDlc, Provider, ProviderEntry, atomic_save_provider, get_entry, get_key,
    is_valid_id, is_valid_key, load_provider_file, redist_parent, render_grouped_lua,
    validate_provider_data,
};

fn key(digit: char) -> String {
    digit.to_string().repeat(64)
}

fn entry(key: String) -> ProviderEntry {
    ProviderEntry {
        key,
        name: String::new(),
        kind: "unknown".to_string(),
        parent_appid: String::new(),
        parent_name: String::new(),
    }
}

fn provider_of(items: &[(&str, ProviderEntry)]) -> Provider {
    items
        .iter()
        .map(|(id, entry)| (id.to_string(), entry.clone()))
        .collect()
}

fn depot(id: &str, key: &str) -> LuaDepot {
    LuaDepot {
        depot_id: id.to_string(),
        key: key.to_string(),
        name: String::new(),
        parent_appid: String::new(),
        parent_name: String::new(),
        manifest_id: String::new(),
        manifest_size: 0,
    }
}

fn overrides(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    items
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn renders_main_app_and_depots_with_manifests() {
    let k1 = key('1');
    let k2 = key('2');
    let k3 = key('3');
    let provider = provider_of(&[("730", entry(k1.clone()))]);

    let mut first = depot("731", &k2);
    first.name = "Game Content".to_string();
    first.manifest_id = "123".to_string();
    let second = depot("732", &k3);

    let lua = render_grouped_lua(
        &provider,
        "730",
        "Counter-Strike 2",
        &[first, second],
        &overrides(&[("732", "456")]),
        &[],
    );

    let expected = format!(
        "-- MAIN APPLICATION\naddappid(730, 1, \"{k1}\") -- Counter-Strike 2\n\n-- MAIN APP DEPOTS\naddappid(731, 1, \"{k2}\") -- Game Content\nsetManifestid(731, \"123\")\naddappid(732, 1, \"{k3}\") -- Depot 732\nsetManifestid(732, \"456\")\n"
    );
    assert_eq!(lua, expected);
}

#[test]
fn renders_plain_base_app_without_a_valid_key() {
    let provider = Provider::new();
    let lua = render_grouped_lua(&provider, "730", "", &[], &overrides(&[]), &[]);
    assert_eq!(lua, "-- MAIN APPLICATION\naddappid(730)\n");
}

#[test]
fn sorts_depots_numerically_and_adds_manifest_size() {
    let k1 = key('1');
    let k2 = key('2');
    let k3 = key('3');
    let provider = provider_of(&[("730", entry(k1))]);

    let mut thousand = depot("1000", &k2);
    thousand.manifest_id = "9".to_string();
    thousand.manifest_size = 999;
    let mut nine_hundred = depot("900", &k3);
    nine_hundred.manifest_id = "8".to_string();

    let lua = render_grouped_lua(
        &provider,
        "730",
        "",
        &[thousand, nine_hundred],
        &overrides(&[]),
        &[],
    );
    let tail = lua
        .split("-- MAIN APP DEPOTS\n")
        .nth(1)
        .unwrap()
        .to_string();
    let expected = format!(
        "addappid(900, 1, \"{k3}\") -- Depot 900\nsetManifestid(900, \"8\")\naddappid(1000, 1, \"{k2}\") -- Depot 1000\nsetManifestid(1000, \"9\", 999)\n"
    );
    assert_eq!(tail, expected);
}

#[test]
fn uses_provider_defaults_and_skips_invalid_or_duplicate_depots() {
    let k2 = key('2');
    let k3 = key('3');
    let provider = provider_of(&[(
        "731",
        ProviderEntry {
            key: k2.clone(),
            name: "From Provider".to_string(),
            kind: "depot".to_string(),
            parent_appid: "228980".to_string(),
            parent_name: "Steamworks Shared".to_string(),
        },
    )]);

    let mut invalid_key = depot("732", "nothex");
    invalid_key.name = "Bad".to_string();
    let mut non_numeric = depot("abc", &k3);
    non_numeric.name = "Nope".to_string();

    let lua = render_grouped_lua(
        &provider,
        "730",
        "",
        &[depot("731", ""), invalid_key, non_numeric, depot("731", "")],
        &overrides(&[]),
        &[],
    );
    assert!(lua.contains(&format!(
        "addappid(731, 1, \"{k2}\") -- From Provider (Shared from App 228980)"
    )));
    assert!(!lua.contains("Bad"));
    assert!(!lua.contains("Nope"));
    assert_eq!(lua.matches("addappid(731,").count(), 1);
    assert!(!lua.contains("-- MAIN APP DEPOTS"));
}

#[test]
fn classifies_shared_depots_and_redist_parents() {
    let k1 = key('1');
    let k2 = key('2');
    let k3 = key('3');
    let k4 = key('4');
    let provider = provider_of(&[("730", entry(k1))]);

    let mut shared = depot("1500", &k4);
    shared.parent_appid = "228980".to_string();
    let lua = render_grouped_lua(
        &provider,
        "730",
        "",
        &[
            depot("1004", &k2),
            depot("228980", &k3),
            shared,
            depot("1000", &k4),
        ],
        &overrides(&[]),
        &[],
    );

    let shared_section = lua
        .split("-- SHARED DEPOTS (from other apps)\n")
        .nth(1)
        .unwrap();
    let expected = format!(
        "addappid(1004, 1, \"{k2}\") -- Depot 1004 (Shared from App 1007)\naddappid(1500, 1, \"{k4}\") -- Depot 1500 (Shared from App 228980)\naddappid(228980, 1, \"{k3}\") -- Depot 228980 (Shared from App 228980)\n"
    );
    assert_eq!(shared_section, expected);
    assert!(lua.contains("addappid(1000, 1, \"4444"));

    assert_eq!(redist_parent(1004), Some("1007"));
    assert_eq!(redist_parent(1005), Some("1007"));
    assert_eq!(redist_parent(1006), Some("1007"));
    assert_eq!(redist_parent(228980), Some("228980"));
    assert_eq!(redist_parent(1000), None);
    for id in [228500, 228989, 229040, 229080, 229020] {
        assert!(redist_parent(id).is_some(), "missing redist id {id}");
    }
}

#[test]
fn renders_dlcs_filtered_sorted_and_with_tokens() {
    let provider = Provider::new();
    let dlcs = vec![
        LuaDlc {
            app_id: "800".to_string(),
            name: "Big DLC".to_string(),
            token: "to\"ken".to_string(),
        },
        LuaDlc {
            app_id: "800".to_string(),
            name: "dup".to_string(),
            token: String::new(),
        },
        LuaDlc {
            app_id: "730".to_string(),
            name: "base".to_string(),
            token: String::new(),
        },
        LuaDlc {
            app_id: "731".to_string(),
            name: "is a depot".to_string(),
            token: String::new(),
        },
        LuaDlc {
            app_id: "abc".to_string(),
            name: "junk".to_string(),
            token: String::new(),
        },
        LuaDlc {
            app_id: "700".to_string(),
            name: String::new(),
            token: String::new(),
        },
    ];
    let lua = render_grouped_lua(
        &provider,
        "730",
        "",
        &[depot("731", &key('2'))],
        &overrides(&[]),
        &dlcs,
    );
    let dlc_section = lua
        .split("-- DLCS WITHOUT DEDICATED DEPOTS\n")
        .nth(1)
        .unwrap();
    assert_eq!(
        dlc_section,
        "addappid(700)\naddappid(800) -- Big DLC\naddtoken(800, \"token\")\n"
    );
}

#[test]
fn comments_collapse_newlines_and_truncate_to_180_chars() {
    let provider = Provider::new();
    let lua = render_grouped_lua(
        &provider,
        "730",
        "Line1\nLine2\rLine3",
        &[],
        &overrides(&[]),
        &[],
    );
    assert_eq!(
        lua,
        "-- MAIN APPLICATION\naddappid(730) -- Line1 Line2 Line3\n"
    );

    let long_name: String = "x".repeat(300);
    let lua = render_grouped_lua(&provider, "730", &long_name, &[], &overrides(&[]), &[]);
    let comment = lua.lines().nth(1).unwrap();
    let expected = format!("addappid(730) -- {}", "x".repeat(180));
    assert_eq!(comment, expected);
}

#[test]
fn validates_ids_and_keys() {
    assert!(is_valid_id("730"));
    assert!(!is_valid_id(""));
    assert!(!is_valid_id("73a"));
    assert!(is_valid_key(&key('a')));
    assert!(is_valid_key(&"AB".repeat(32)));
    assert!(!is_valid_key(&key('0')));
    assert!(!is_valid_key(&key('a')[1..]));
    assert!(!is_valid_key(&format!("{}g", key('a'))));
}

#[test]
fn provider_validation_normalizes_entries_and_drops_never_valid_ones() {
    let data = json!({
        "730": {
            "key": "AB".repeat(32),
            "name": "  Game\nOne  ",
            "kind": "GAME",
            "parent_appid": "999",
            "parent_name": "ignored"
        },
        "731": {
            "key": key('2'),
            "name": "x".repeat(300),
            "kind": "weird",
            "parent_appid": "228980",
            "parent_name": "Shared"
        },
        "732": key('3'),
        "notanid": {"key": key('4')},
        "733": 5
    });
    let provider = validate_provider_data(&data).unwrap();

    let root = provider.get("730").unwrap();
    assert_eq!(root.key, "ab".repeat(32));
    assert_eq!(root.name, "Game One");
    assert_eq!(root.kind, "game");
    assert!(root.parent_appid.is_empty());
    assert!(root.parent_name.is_empty());

    let child = provider.get("731").unwrap();
    assert_eq!(child.kind, "unknown");
    assert_eq!(child.name.len(), 160);
    assert_eq!(child.parent_appid, "228980");
    assert_eq!(child.parent_name, "Shared");

    assert_eq!(provider.get("732").unwrap().key, key('3'));
    assert!(!provider.contains_key("notanid"));
    assert!(!provider.contains_key("733"));

    assert!(validate_provider_data(&json!(["not", "an", "object"])).is_err());
}

#[test]
fn provider_file_load_save_round_trips() {
    let tmp = TempDir::new("provider-io");
    let source = tmp.path().join("in.json");
    let k2 = key('2');
    let k1 = key('1');
    fs::write(
        &source,
        format!(
            r#"{{
          "731": {{"key": "{k2}", "name": "Depot 731", "kind": "depot", "parent_appid": "228980"}},
          "730": {{"key": "{k1}", "name": "CS2", "kind": "game", "parent_appid": "999"}},
          "732": {{"key": "2222", "name": "short key", "kind": "depot"}}
        }}"#
        ),
    )
    .unwrap();

    let provider = load_provider_file(&source).unwrap();
    assert_eq!(get_key(&provider, "731"), k2);
    assert_eq!(get_key(&provider, "730"), k1);
    assert_eq!(get_key(&provider, "732"), "");
    assert_eq!(get_key(&provider, "missing"), "");
    assert_eq!(get_entry(&provider, "731").parent_appid, "228980");
    assert!(get_entry(&provider, "missing").key.is_empty());

    let target = tmp.path().join("out.json");
    atomic_save_provider(&provider, &target).unwrap();
    let text = fs::read_to_string(&target).unwrap();
    assert!(text.ends_with('\n'));
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(parsed["730"].get("parent_appid").is_none());
    assert_eq!(parsed["731"]["parent_appid"], "228980");

    let reloaded = load_provider_file(&target).unwrap();
    assert_eq!(reloaded, provider);
}
