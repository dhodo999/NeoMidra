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

//! Tests for the read-only registry helpers (port of
//! `sff/registry_access.py` lookup functions).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sff_core::registry::{RegRoot, find_steam_path_from_registry, key_exists, read_value};

#[test]
fn missing_keys_and_values_report_absent() {
    assert!(!key_exists(
        RegRoot::Hkcu,
        "SOFTWARE\\SteaMidraDoesNotExistXYZ"
    ));
    assert!(read_value(RegRoot::Hklm, "SOFTWARE\\SteaMidraDoesNotExistXYZ", "Path").is_none());
    assert!(read_value(RegRoot::Hkcu, "SOFTWARE\\SteaMidraDoesNotExistXYZ", "Path").is_none());
}

#[cfg(windows)]
#[test]
fn known_windows_key_exists() {
    assert!(key_exists(RegRoot::Hkcu, "SOFTWARE\\Microsoft"));
    assert!(
        !key_exists(
            RegRoot::Hklm,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run"
        ) || key_exists(RegRoot::Hklm, "SOFTWARE\\Microsoft")
    );
    let _ = read_value(
        RegRoot::Hklm,
        "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
        "ProductName",
    );
    let _ = find_steam_path_from_registry();
}

#[cfg(not(windows))]
#[test]
fn non_windows_registry_is_empty() {
    assert!(!key_exists(RegRoot::Hkcu, "SOFTWARE\\Microsoft"));
    assert!(find_steam_path_from_registry().is_none());
}
