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

//! Tests for the unlocker manager (port of `sff/dlc_unlockers/manager.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use sff_core::dlc_unlockers::{
    Platform, UnlockerType, compatible_unlockers, detect_platform, get_active_unlocker,
    set_active_unlocker,
};
use sff_core::settings::SettingsStore;

#[test]
fn detect_platform_recognises_dlls_and_defaults_to_steam() {
    let tmp = TempDir::new("unlocker-platform");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    assert_eq!(detect_platform(&game), Platform::Steam);

    fs::write(game.join("steam_api.dll"), b"x").unwrap();
    assert_eq!(detect_platform(&game), Platform::Steam);
    fs::remove_file(game.join("steam_api.dll")).unwrap();

    fs::write(game.join("uplay_r1_loader.dll"), b"x").unwrap();
    assert_eq!(detect_platform(&game), Platform::Ubisoft);
    fs::remove_file(game.join("uplay_r1_loader.dll")).unwrap();

    fs::write(game.join("upc_r2_loader.dll"), b"x").unwrap();
    assert_eq!(detect_platform(&game), Platform::Ubisoft);
}

#[test]
fn compatible_unlockers_follow_platform_support() {
    assert_eq!(
        compatible_unlockers(Platform::Steam),
        vec![UnlockerType::SmokeApi, UnlockerType::CreamApi]
    );
    assert_eq!(
        compatible_unlockers(Platform::Ubisoft),
        vec![UnlockerType::UplayR1, UnlockerType::UplayR2]
    );
    assert_eq!(UnlockerType::SmokeApi.as_str(), "smokeapi");
    assert_eq!(UnlockerType::parse("uplay_r2"), Some(UnlockerType::UplayR2));
    assert_eq!(UnlockerType::parse("bogus"), None);
}

#[test]
fn active_unlocker_roundtrip_and_invalid_values() {
    let tmp = TempDir::new("unlocker-active");
    let store = SettingsStore::new(tmp.path().join("settings.bin"), tmp.path().join("key.bin"));
    assert_eq!(get_active_unlocker(&store, 730), None);

    set_active_unlocker(&store, 730, UnlockerType::SmokeApi).unwrap();
    set_active_unlocker(&store, 440, UnlockerType::UplayR1).unwrap();
    assert_eq!(
        get_active_unlocker(&store, 730),
        Some(UnlockerType::SmokeApi)
    );
    assert_eq!(
        get_active_unlocker(&store, 440),
        Some(UnlockerType::UplayR1)
    );
    assert_eq!(get_active_unlocker(&store, 1), None);

    store
        .set(
            "active_unlocker_per_game",
            rmpv::Value::Map(vec![
                (rmpv::Value::from("730"), rmpv::Value::from("smokeapi")),
                (rmpv::Value::from("999"), rmpv::Value::from("bogus")),
            ]),
        )
        .unwrap();
    assert_eq!(
        get_active_unlocker(&store, 730),
        Some(UnlockerType::SmokeApi)
    );
    assert_eq!(get_active_unlocker(&store, 999), None);
}
