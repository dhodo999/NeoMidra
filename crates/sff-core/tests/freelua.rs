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

//! Integration tests for the client-side trionine Lua builder (port of the
//! step-1 branch of `get_freelua` in `sff/lua/endpoints.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;

use serde_json::json;
use sff_core::freelua::{build_trionine_lua, trionine_depot_ids};

fn keys(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    items
        .iter()
        .map(|(depot, key)| (depot.to_string(), key.to_string()))
        .collect()
}

#[test]
fn trionine_lua_pins_keyed_depots_and_lists_dlcs() {
    let info = json!({
        "depots": {
            "731": { "manifests": { "public": { "gid": "111" } } },
            "732": { "manifests": { "public": { "gid": 222 } } },
            "733": { "manifests": { "public": { "gid": "abc" } } },
            "9999": {}
        },
        "extended": { "listofdlc": "400,401;402 730" }
    });
    let built = build_trionine_lua(
        "730",
        &info,
        &keys(&[("731", "k1"), ("732", "k2"), ("733", "k3")]),
    )
    .unwrap();
    let expected = concat!(
        "addappid(730)\n",
        "addappid(731,0,\"k1\")\n",
        "setManifestid(731,\"111\")\n",
        "addappid(732,0,\"k2\")\n",
        "setManifestid(732,\"222\")\n",
        "addappid(733,0,\"k3\")\n",
        "addappid(400)\n",
        "addappid(401)\n",
        "addappid(402)\n",
    );
    assert_eq!(built.text, expected);
    assert_eq!(
        built.pins,
        vec![
            ("731".to_string(), "111".to_string()),
            ("732".to_string(), "222".to_string())
        ]
    );
}

#[test]
fn trionine_lua_handles_missing_manifests_and_numeric_dlc_list() {
    let info = json!({
        "depots": {
            "731": {},
            "732": { "manifests": { "public": [] } }
        },
        "extended": { "listofdlc": 400 }
    });
    let built = build_trionine_lua("730", &info, &keys(&[("731", "k1"), ("732", "k2")])).unwrap();
    assert_eq!(
        built.text,
        "addappid(730)\naddappid(731,0,\"k1\")\naddappid(732,0,\"k2\")\naddappid(400)\n"
    );
    assert!(built.pins.is_empty());
}

#[test]
fn trionine_lua_returns_none_without_any_keyed_line() {
    let info = json!({ "depots": { "731": {}, "732": {} } });
    assert!(build_trionine_lua("730", &info, &BTreeMap::new()).is_none());
    assert!(build_trionine_lua("730", &info, &keys(&[("999", "other")])).is_none());
    assert!(build_trionine_lua("730", &json!({}), &keys(&[("731", "k1")])).is_none());
}

#[test]
fn trionine_depot_ids_sorts_numeric_ids_as_strings() {
    let info = json!({ "depots": { "9": {}, "10": {}, "x": {}, "731": {} } });
    assert_eq!(trionine_depot_ids(&info), vec!["10", "731", "9"]);
    assert!(trionine_depot_ids(&json!({})).is_empty());
}
