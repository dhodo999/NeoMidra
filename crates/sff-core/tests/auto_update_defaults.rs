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

//! Tests for the auto-enable-updates default (port of
//! `sff/game/auto_update_defaults.py`, setting parser only).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::TempDir;
use sff_core::auto_update_defaults::auto_enable_new_games_enabled;
use sff_core::settings::SettingsStore;

#[test]
fn auto_enable_new_games_setting_parsing() {
    let tmp = TempDir::new("auto-update");
    let store = SettingsStore::new(tmp.path().join("settings.bin"), tmp.path().join("key.bin"));
    assert!(!auto_enable_new_games_enabled(&store));

    store
        .set("auto_enable_updates_new_games", rmpv::Value::Boolean(true))
        .unwrap();
    assert_eq!(auto_enable_new_games_enabled(&store), cfg!(windows));

    store
        .set("auto_enable_updates_new_games", rmpv::Value::from(" YES "))
        .unwrap();
    assert_eq!(auto_enable_new_games_enabled(&store), cfg!(windows));

    store
        .set("auto_enable_updates_new_games", rmpv::Value::from("off"))
        .unwrap();
    assert!(!auto_enable_new_games_enabled(&store));

    store
        .set("auto_enable_updates_new_games", rmpv::Value::Boolean(false))
        .unwrap();
    assert!(!auto_enable_new_games_enabled(&store));
}
