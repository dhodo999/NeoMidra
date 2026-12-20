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

//! Tests for the LetUpdate override Lua files (port of
//! `sff/game/update_prompt_override.py` and `sff/game/let_update_override.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use common::TempDir;
use sff_core::game_overrides::{
    OVERRIDE_FILENAME, apply_setting, get_excluded_depots, install, install_with_exclusions,
    is_enabled, load_overrides, migrate_old_format, remove, remove_override, render_override_body,
    save_overrides, set_enabled, write_override,
};
use sff_core::settings::SettingsStore;

fn storage_path(steam: &std::path::Path) -> std::path::PathBuf {
    steam
        .join("config")
        .join("stplug-in")
        .join(OVERRIDE_FILENAME)
}

#[test]
fn render_override_body_handles_empty_and_sorted_depots() {
    let empty = render_override_body(&[]);
    assert!(empty.starts_with("-- 00_LetUpdate_override.lua\n"));
    assert!(empty.contains("-- STEAMIDRA_EXCLUDED_DEPOTS: []\n"));
    assert!(empty.contains("    -- empty means every setManifestid call is skipped\n"));
    assert!(empty.contains("function setmanifestid(depot_id, manifest_id, size)"));
    assert!(empty.ends_with("end\n"));

    let body = render_override_body(&[300, 200, 300]);
    assert!(body.contains("-- STEAMIDRA_EXCLUDED_DEPOTS: [200,300]\n"));
    assert!(
        body.contains("local auto_update_depots = {\n    [200] = true,\n    [300] = true,\n}\n")
    );
    assert!(!body.contains("-- empty means"));
    assert!(body.contains("if skipmanifestpin then skipmanifestpin(depot_id) end"));
}

#[test]
fn global_install_remove_apply_and_exclusions() {
    let tmp = TempDir::new("override-global");
    let steam = tmp.path().join("steam");
    fs::create_dir_all(&steam).unwrap();
    let target = storage_path(&steam);
    assert!(!target.exists());
    assert!(get_excluded_depots(&steam).is_empty());

    assert!(install(&steam));
    assert!(target.exists());
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        render_override_body(&[])
    );

    assert!(install_with_exclusions(&steam, &[5, 7]));
    assert_eq!(
        get_excluded_depots(&steam),
        BTreeSet::from(["5".to_string(), "7".to_string()])
    );

    assert!(remove(&steam));
    assert!(!target.exists());
    assert!(remove(&steam));
    assert!(apply_setting(&steam, true));
    assert!(target.exists());
    assert!(apply_setting(&steam, false));
    assert!(!target.exists());
}

#[test]
fn migrate_old_format_rewrites_only_old_templates() {
    let tmp = TempDir::new("override-migrate");
    let steam = tmp.path().join("steam");
    fs::create_dir_all(&steam).unwrap();
    assert!(!migrate_old_format(&steam));

    assert!(install_with_exclusions(&steam, &[1]));
    assert!(!migrate_old_format(&steam));

    let target = storage_path(&steam);
    fs::write(
        &target,
        "local pinned_depots = {\n}\nif should_keep_pin(depot_id) and original_setManifestid then end\n",
    )
    .unwrap();
    assert!(migrate_old_format(&steam));
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        render_override_body(&[])
    );

    fs::write(&target, "local pinned_depots = {}\n").unwrap();
    assert!(migrate_old_format(&steam));

    fs::write(
        &target,
        "old text pinned_depots auto_update_depots skipmanifestpin",
    )
    .unwrap();
    assert!(!migrate_old_format(&steam));
}

#[test]
fn excluded_depots_parses_json_line_and_ignores_bad_input() {
    let tmp = TempDir::new("override-excluded");
    let steam = tmp.path().join("steam");
    let target = storage_path(&steam);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, "-- STEAMIDRA_EXCLUDED_DEPOTS: [1,\"22\",\"x\"]\n").unwrap();
    assert_eq!(
        get_excluded_depots(&steam),
        BTreeSet::from(["1".to_string(), "22".to_string()])
    );
    fs::write(&target, "-- STEAMIDRA_EXCLUDED_DEPOTS: {bad\n").unwrap();
    assert!(get_excluded_depots(&steam).is_empty());
    fs::write(&target, "-- STEAMIDRA_EXCLUDED_DEPOTS: {\"a\":1}\n").unwrap();
    assert!(get_excluded_depots(&steam).is_empty());
}

#[test]
fn per_game_override_writes_and_removes_both_locations() {
    let tmp = TempDir::new("override-pergame");
    let steam = tmp.path().join("steam");
    assert!(write_override(&steam, 730));
    let target = steam
        .join("config")
        .join("stplug-in")
        .join("730")
        .join("00_LetUpdate_override.lua");
    let text = fs::read_to_string(&target).unwrap();
    assert!(text.starts_with("-- LumaCore per-game LetUpdate override (managed by SteaMidra)\n"));
    assert!(text.contains(
        "local original_setmanifestid = _originals and _originals.setmanifestid or setmanifestid"
    ));
    assert!(text.ends_with("end\n"));

    let legacy = steam
        .join("config")
        .join("stplug-in")
        .join("730_LetUpdate_override.lua");
    fs::write(&legacy, "old").unwrap();
    assert!(remove_override(&steam, 730));
    assert!(!target.exists());
    assert!(!legacy.exists());
    assert!(remove_override(&steam, 730));
}

#[test]
fn overrides_settings_roundtrip_and_toggle() {
    let tmp = TempDir::new("override-settings");
    let steam = tmp.path().join("steam");
    fs::create_dir_all(&steam).unwrap();
    let store = SettingsStore::new(tmp.path().join("settings.bin"), tmp.path().join("key.bin"));
    assert!(load_overrides(&store).is_empty());
    assert!(!is_enabled(&store, 730));

    assert!(set_enabled(&store, &steam, 730, true));
    assert!(is_enabled(&store, 730));
    let stored = store.get("game_update_override").unwrap().unwrap();
    assert_eq!(stored.as_str(), Some("{\"730\":true}"));
    let target = steam
        .join("config")
        .join("stplug-in")
        .join("730")
        .join("00_LetUpdate_override.lua");
    assert!(target.exists());

    assert!(set_enabled(&store, &steam, 730, false));
    assert!(!is_enabled(&store, 730));
    assert!(!target.exists());
    assert_eq!(
        store.get("game_update_override").unwrap().unwrap().as_str(),
        Some("{}")
    );

    let mut map = BTreeMap::new();
    map.insert("440".to_string(), true);
    save_overrides(&store, &map);
    assert_eq!(load_overrides(&store), map);

    store
        .set("game_update_override", rmpv::Value::from("not json"))
        .unwrap();
    assert!(load_overrides(&store).is_empty());
    store
        .set("game_update_override", rmpv::Value::Boolean(true))
        .unwrap();
    assert!(load_overrides(&store).is_empty());
}
