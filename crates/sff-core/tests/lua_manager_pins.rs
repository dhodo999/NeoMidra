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

//! Tests for Lua parsing/pin writing, Set Update prompt override pins and
//! named ids (`sff/lua/manager.py`, `sff/lua/update_pins.py`,
//! `sff/core/storage/named_ids.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;

use common::TempDir;
use sff_core::lua_manager::{
    LuaDepotPair, parse_lua_contents, remove_depots_from_lua, write_manifest_pins_to_lua,
};
use sff_core::named_ids::get_named_ids;
use sff_core::update_pins::{
    apply_selection, apply_selection_json, discover_games, rewrite_pin_lines, set_game_allow_update,
};

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn parse_lua_contents_pairs_stem_and_overrides() {
    assert!(parse_lua_contents("nothing here", Some(Path::new("730.lua"))).is_none());
    assert!(parse_lua_contents("addappid(730)\n", Some(Path::new("730.lua"))).is_none());

    let lua = r#"addappid(730)
addappid(731, 1, "KEY731")
addtoken(730, "TOKEN730")
setManifestid(731, "111111")
setManifestid(732, '222222', 0)
addappid(999)
"#;
    let parsed = parse_lua_contents(lua, Some(Path::new("730.lua"))).unwrap();
    assert_eq!(parsed.app_id, "730");
    assert_eq!(
        parsed.depots,
        vec![
            LuaDepotPair {
                depot_id: "731".into(),
                key: "KEY731".into()
            },
            LuaDepotPair {
                depot_id: "730".into(),
                key: String::new()
            },
            LuaDepotPair {
                depot_id: "999".into(),
                key: String::new()
            },
        ]
    );
    assert_eq!(parsed.manifest_overrides.get("731").unwrap(), "111111");
    assert_eq!(parsed.manifest_overrides.get("732").unwrap(), "222222");
    assert_eq!(parsed.token_overrides.get("730").unwrap(), "TOKEN730");

    // Non-numeric stem: first keyless addappid becomes the app id.
    let parsed = parse_lua_contents(
        "addappid(1001, 1, \"K\")\naddappid(2002)\n",
        Some(Path::new("game.lua")),
    )
    .unwrap();
    assert_eq!(parsed.app_id, "2002");
    // No keyless addappid: first addappid wins (keyed one).
    let parsed = parse_lua_contents("addappid(1001, 1, \"K\")\n", None).unwrap();
    assert_eq!(parsed.app_id, "1001");
}

#[test]
fn manifest_pins_rewrite_insert_and_remove() {
    let tmp = TempDir::new("lm-pins");
    let path = tmp.path().join("730.lua");
    let original = "addappid(730)\naddappid(731, 1, \"K\")\n-- setManifestid(731, \"000\")\nsetManifestid(731, \"111\")\nsetManifestid(731, \"222\")\nsetManifestid(732, \"333\")\n";
    write_file(&path, original);
    let count = write_manifest_pins_to_lua(
        &path,
        &[
            ("731".to_string(), "999".to_string()),
            ("733".to_string(), "888".to_string()),
            ("bad".to_string(), "1".to_string()),
        ],
    );
    assert_eq!(count, 2);
    let expected = "addappid(730)\naddappid(731, 1, \"K\")\nsetManifestid(731, \"999\")\nsetManifestid(732, \"333\")\nsetManifestid(733, \"888\")\n";
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);

    // Insert next to keyed addappid when no active pin exists for the depot.
    let tmp2 = TempDir::new("lm-pins2");
    let path2 = tmp2.path().join("440.lua");
    write_file(
        &path2,
        "addappid(440)\naddappid(441, 1, \"K\")\n-- setManifestid(441, \"old\")\n",
    );
    let count = write_manifest_pins_to_lua(&path2, &[("441".to_string(), "555".to_string())]);
    assert_eq!(count, 1);
    assert_eq!(
        fs::read_to_string(&path2).unwrap(),
        "addappid(440)\naddappid(441, 1, \"K\")\nsetManifestid(441, \"555\")\n"
    );
    assert_eq!(write_manifest_pins_to_lua(&path2, &[]), 0);

    // Removing depots strips addappid/setManifestid (case-insensitive manifest).
    let tmp3 = TempDir::new("lm-remove");
    let path3 = tmp3.path().join("1.lua");
    write_file(
        &path3,
        "addappid(1)\naddappid(2, 1, \"K\")\nsetManifestid(2, \"5\")\nsetmanifestid(2, \"6\")\naddappid(3)\n",
    );
    let removed = remove_depots_from_lua(&path3, &["2".to_string()]);
    assert_eq!(removed, 3);
    assert_eq!(
        fs::read_to_string(&path3).unwrap(),
        "addappid(1)\naddappid(3)\n"
    );
    assert_eq!(remove_depots_from_lua(&path3, &[]), 0);
    assert_eq!(
        remove_depots_from_lua(&tmp3.path().join("missing.lua"), &["2".to_string()]),
        0
    );
}

#[test]
fn discover_games_and_pin_rewrites() {
    let tmp = TempDir::new("up-discover");
    let steam = tmp.path().join("steam");
    let plug = steam.join("config/stplug-in");
    write_file(
        &plug.join("730.lua"),
        "addappid(730) -- Counter-Strike 2\naddappid(731, 1, \"K\")\nsetManifestid(731, \"111\")\n",
    );
    write_file(
        &plug.join("440.lua"),
        "addappid(440) -- Team Fortress 2\naddappid(441, 1, \"K\")\n-- setManifestid(441, \"222\")\n",
    );
    write_file(
        &plug.join("00_LetUpdate_override.lua"),
        "setManifestid(1, \"1\")",
    );
    write_file(
        &plug.join("sub/999.lua"),
        "addappid(999, 1, \"K\") -- Depot 999\n-- setManifestid(999, \"333\")\n",
    );
    write_file(&plug.join("100.lua"), "addappid(100)\n");
    write_file(&plug.join("readme.txt"), "x");

    let catalog = |id: &str| format!("Catalog {id}");
    let games = discover_games(Some(&steam), &catalog);
    assert_eq!(games.len(), 3);
    // Sorted by lowercase name: Catalog 999, Counter-Strike 2, Team Fortress 2.
    assert_eq!(games[0].app_id, "999");
    // "Depot 999" comment is ignored -> catalog name.
    assert_eq!(games[0].name, "Catalog 999");
    assert!(games[0].allow_update);
    assert_eq!(games[1].app_id, "730");
    assert_eq!(games[1].name, "Counter-Strike 2");
    assert!(!games[1].allow_update);
    assert_eq!(games[1].active_pins, 1);
    assert_eq!(games[1].commented_pins, 0);
    assert_eq!(games[1].pin_depots, vec!["731".to_string()]);
    assert_eq!(games[2].app_id, "440");
    assert_eq!(games[2].name, "Team Fortress 2");
    assert!(games[2].allow_update);
    assert_eq!(games[2].commented_pins, 1);

    // Rewrite directions.
    let (text, changed) = rewrite_pin_lines(
        "  setManifestid(1, \"1\")\n-- setManifestid(2, \"2\")\n",
        true,
    );
    assert_eq!(changed, 1);
    assert_eq!(
        text,
        "  -- setManifestid(1, \"1\")\n-- setManifestid(2, \"2\")\n"
    );
    let (text, changed) = rewrite_pin_lines(
        "  -- setManifestid(1, \"1\")\nsetManifestid(2, \"2\")\n",
        false,
    );
    assert_eq!(changed, 1);
    assert_eq!(text, "  setManifestid(1, \"1\")\nsetManifestid(2, \"2\")\n");
    let (text, changed) = rewrite_pin_lines("no pins", true);
    assert_eq!(changed, 0);
    assert_eq!(text, "no pins");
}

#[test]
fn apply_selection_and_toggles() {
    let tmp = TempDir::new("up-apply");
    let steam = tmp.path().join("steam");
    let plug = steam.join("config/stplug-in");
    write_file(
        &plug.join("730.lua"),
        "addappid(730)\naddappid(731, 1, \"K\")\nsetManifestid(731, \"111\")\n",
    );
    write_file(
        &plug.join("440.lua"),
        "addappid(440)\naddappid(441, 1, \"K\")\n-- setManifestid(441, \"222\")\n",
    );
    let recorded: std::cell::RefCell<Vec<Vec<String>>> = std::cell::RefCell::new(Vec::new());
    let global_ok = |_: Option<&Path>, depots: &[String]| -> bool {
        recorded.borrow_mut().push(depots.to_vec());
        true
    };

    // Allow updates for 440 (was already fully allowed) -> 730 keeps active pin.
    let lookup = |id: &str| format!("App {id}");
    let result = apply_selection(Some(&steam), &["440".to_string()], &global_ok, &lookup);
    assert!(result.ok);
    assert_eq!(result.changed_games, 0);
    assert!(result.global_override);
    assert!(
        result
            .games
            .iter()
            .find(|g| g.app_id == "440")
            .unwrap()
            .allow_update
    );
    // 440's only depot 441 is not redist -> recorded.
    assert_eq!(recorded.borrow()[0], vec!["441".to_string()]);

    // Allow 730 -> its pin is commented out; depot 731 (non-redist) recorded.
    let result = apply_selection(Some(&steam), &["730".to_string()], &global_ok, &lookup);
    assert!(result.ok);
    assert_eq!(result.changed_games, 2);
    assert_eq!(result.changed_lines, 2);
    let lua = fs::read_to_string(plug.join("730.lua")).unwrap();
    assert!(lua.contains("-- setManifestid(731, \"111\")"));
    assert!(
        result
            .games
            .iter()
            .find(|g| g.app_id == "730")
            .unwrap()
            .allow_update
    );
    let last = recorded.borrow().last().unwrap().clone();
    assert!(last.contains(&"731".to_string()));

    // Toggle off 730 via set_game_allow_update -> pin restored.
    let result = set_game_allow_update(Some(&steam), "730", false, &global_ok, &lookup);
    assert!(result.ok);
    assert!(result.target_found);
    assert!(!result.target_allow_update);
    let lua = fs::read_to_string(plug.join("730.lua")).unwrap();
    assert!(lua.contains("\nsetManifestid(731, \"111\")\n"));
    assert!(
        !result
            .games
            .iter()
            .find(|g| g.app_id == "730")
            .unwrap()
            .allow_update
    );

    let invalid = set_game_allow_update(Some(&steam), "abc", true, &global_ok, &lookup);
    assert!(!invalid.ok);
    assert_eq!(invalid.error.as_deref(), Some("invalid app_id"));
    let missing = set_game_allow_update(Some(&steam), "999", true, &global_ok, &lookup);
    assert!(!missing.ok);
    assert_eq!(
        missing.error.as_deref(),
        Some("no pinned lua found for app_id")
    );

    // JSON wrapper.
    let bad_json = apply_selection_json(Some(&steam), "{oops", &global_ok, &lookup);
    assert!(bad_json.contains("\"ok\":false"));
    let bad_list = apply_selection_json(
        Some(&steam),
        "{\"allow_updates\": \"730\"}",
        &global_ok,
        &lookup,
    );
    assert!(bad_list.contains("allow_updates must be a list"));
    let ok_json = apply_selection_json(
        Some(&steam),
        "{\"allow_updates\": [\"730\"]}",
        &global_ok,
        &lookup,
    );
    assert!(ok_json.contains("\"ok\":true"));
    assert!(ok_json.contains("\"allow_update\":true"));
}

#[test]
fn named_ids_backfills_skips_depots_and_keeps_cache() {
    let tmp = TempDir::new("nid");
    let folder = tmp.path().join("saved_lua");
    assert_eq!(
        get_named_ids(&folder, &|id| format!("Name {id}"))
            .unwrap()
            .len(),
        0
    );
    assert!(folder.is_dir());

    write_file(
        &folder.join("730.lua"),
        "addappid(730)\naddappid(731, 1, \"K\")\n",
    );
    write_file(
        &folder.join("440.lua"),
        "addappid(440)\naddappid(441, 1, \"K\")\n",
    );
    let called: std::cell::RefCell<Vec<String>> = std::cell::RefCell::new(Vec::new());
    let lookup = |id: &str| {
        called.borrow_mut().push(id.to_string());
        format!("Name {id}")
    };
    let names = get_named_ids(&folder, &lookup).unwrap();
    assert_eq!(names.len(), 2);
    assert_eq!(names.get("730").unwrap(), "Name 730");
    assert_eq!(names.get("440").unwrap(), "Name 440");
    let called_now = called.borrow().clone();
    assert!(called_now.contains(&"730".to_string()));
    assert!(!called_now.contains(&"731".to_string()));
    assert!(!called_now.contains(&"441".to_string()));

    // Cache file written and reused: lookup not called again.
    let cache_text = fs::read_to_string(folder.join("names.json")).unwrap();
    assert!(cache_text.contains("\"730\": \"Name 730\""));
    write_file(&folder.join("100.lua"), "addappid(100)\n");
    called.borrow_mut().clear();
    let names = get_named_ids(&folder, &lookup).unwrap();
    assert_eq!(names.len(), 3);
    assert_eq!(called.borrow().as_slice(), &["100".to_string()]);

    // Corrupt cache falls back to empty and refills.
    write_file(&folder.join("names.json"), "{broken");
    let names = get_named_ids(&folder, &|_| "Fixed".to_string()).unwrap();
    assert_eq!(names.len(), 3);
    assert_eq!(names.get("100").unwrap(), "Fixed");
}
