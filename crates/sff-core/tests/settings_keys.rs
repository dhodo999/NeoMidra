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

//! Integration tests for the settings registry ported from `structs.py`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sff_core::settings_keys::{SETTINGS, SettingKind, find};

#[test]
fn registry_covers_every_predecessor_setting_with_unique_keys() {
    assert_eq!(SETTINGS.len(), 79);
    let mut keys: Vec<&str> = SETTINGS.iter().map(|def| def.key).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), 79);
    assert!(SETTINGS.iter().all(|def| !def.key.is_empty()));
    assert!(SETTINGS.iter().all(|def| !def.label.is_empty()));
}

#[test]
fn lookups_resolve_metadata_types_and_secrecy() {
    let advanced = find("advanced_mode").unwrap();
    assert_eq!(advanced.label, "Advanced Mode");
    assert!(!advanced.secret);
    assert_eq!(advanced.kind, SettingKind::Bool);

    let hubcap = find("morrenus_key").unwrap();
    assert!(hubcap.secret);
    assert_eq!(hubcap.kind, SettingKind::Str);

    let unlocker = find("active_unlocker_per_game").unwrap();
    assert_eq!(unlocker.kind, SettingKind::Map);

    assert!(find("no_such_setting").is_none());
}

#[test]
fn secret_settings_match_the_predecessor_list() {
    let mut secret: Vec<&str> = SETTINGS
        .iter()
        .filter(|def| def.secret)
        .map(|def| def.key)
        .collect();
    secret.sort_unstable();
    assert_eq!(
        secret,
        vec![
            "depotbox_key",
            "manifesthub_api_key",
            "morrenus_key",
            "ryuu_api_key",
            "ryuu_key",
            "ryuu_session",
            "steam_pass",
            "steam_web_api_key",
        ]
    );
}

#[test]
fn dir_file_and_language_settings_validate_as_strings() {
    assert_eq!(find("steam_path").unwrap().kind, SettingKind::Str);
    assert_eq!(find("sls_config_loc").unwrap().kind, SettingKind::Str);
    assert_eq!(find("language").unwrap().kind, SettingKind::Str);
}
