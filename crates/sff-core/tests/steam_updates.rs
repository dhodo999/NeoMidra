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

//! Tests for `sff/quick_tools/steam_updates.py`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use sff_core::steam_updates::{block_updates, get_state, set_inhibit, unblock_updates};

#[test]
fn get_state_parses_steam_cfg_values() {
    let dir = TempDir::new("steam_cfg_state");
    let steam = dir.path();
    assert_eq!(get_state(steam), "unknown");

    fs::write(
        steam.join("steam.cfg"),
        "# comment\nBootStrapperInhibitAll=Enable\nother=1\n",
    )
    .unwrap();
    assert_eq!(get_state(steam), "blocked");

    for value in ["False", "0", "no", "disable", "disabled", " FALSE "] {
        fs::write(
            steam.join("steam.cfg"),
            format!(" bootstrapperinhibitall = {value} \n"),
        )
        .unwrap();
        assert_eq!(get_state(steam), "unblocked", "value={value}");
    }
    for value in ["Enable", "enabled", "true", "1", "yes"] {
        fs::write(
            steam.join("steam.cfg"),
            format!("BootStrapperInhibitAll={value}\n"),
        )
        .unwrap();
        assert_eq!(get_state(steam), "blocked", "value={value}");
    }
    fs::write(steam.join("steam.cfg"), "BootStrapperInhibitAll=maybe\n").unwrap();
    assert_eq!(get_state(steam), "unknown");
    fs::write(
        steam.join("steam.cfg"),
        "# BootStrapperInhibitAll=Enable\nnoequals\n",
    )
    .unwrap();
    assert_eq!(get_state(steam), "unknown");
}

#[test]
fn block_and_unblock_rewrite_cfg_atomically() {
    let dir = TempDir::new("steam_cfg_set");
    let steam = dir.path().join("nested");
    block_updates(&steam).unwrap();
    let cfg = steam.join("steam.cfg");
    assert_eq!(
        fs::read_to_string(&cfg).unwrap(),
        "BootStrapperInhibitAll=Enable\n"
    );
    assert!(!steam.join("steam.cfg.tmp").exists());
    assert_eq!(get_state(&steam), "blocked");

    fs::write(
        &cfg,
        "# keep me\nOther=Value\n  bootstrapperinhibitall = False\nTail=1\n",
    )
    .unwrap();
    block_updates(&steam).unwrap();
    let after = fs::read_to_string(&cfg).unwrap();
    assert!(after.contains("# keep me"));
    assert!(after.contains("Other=Value"));
    assert!(after.contains("Tail=1"));
    assert!(after.contains("BootStrapperInhibitAll=Enable"));
    assert!(!after.contains("False"));
    assert_eq!(after.matches("BootStrapperInhibitAll=").count(), 1);

    block_updates(&steam).unwrap();
    let again = fs::read_to_string(&cfg).unwrap();
    assert_eq!(again.matches("BootStrapperInhibitAll=").count(), 1);

    unblock_updates(&steam).unwrap();
    assert_eq!(get_state(&steam), "unblocked");
    let unblocked = fs::read_to_string(&cfg).unwrap();
    assert!(unblocked.contains("BootStrapperInhibitAll=False"));
    assert!(unblocked.ends_with('\n'));
}

#[test]
fn set_inhibit_handles_crlf_and_empty_file() {
    let dir = TempDir::new("steam_cfg_crlf");
    let steam = dir.path();
    fs::write(steam.join("steam.cfg"), "").unwrap();
    set_inhibit(steam, "Enable").unwrap();
    assert_eq!(get_state(steam), "blocked");
    assert_eq!(
        fs::read_to_string(steam.join("steam.cfg")).unwrap(),
        "BootStrapperInhibitAll=Enable\n"
    );
}
