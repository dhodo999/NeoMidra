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

//! Tests for the app string constants (port of `sff/core/strings.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sff_core::strings::{
    GITHUB_UPDATE_USERNAME, GITHUB_USERNAME, LINUX_RELEASE_PREFIX, RELEASE_PAGE_URL, REPO_NAME,
    REPO_UPDATE_NAME, VERSION, WINDOWS_RELEASE_PREFIX, steam_web_api_key,
};

#[test]
fn version_and_repo_constants_match_predecessor() {
    assert_eq!(VERSION, "6.11.0");
    assert_eq!(GITHUB_USERNAME, "Midrags");
    assert_eq!(REPO_NAME, "sff");
    assert_eq!(GITHUB_UPDATE_USERNAME, "drappula");
    assert_eq!(REPO_UPDATE_NAME, "SFF");
    assert_eq!(
        RELEASE_PAGE_URL,
        "https://github.com/drappula/SFF/releases/"
    );
    assert_eq!(WINDOWS_RELEASE_PREFIX, "0_windows_x86-64");
    assert_eq!(LINUX_RELEASE_PREFIX, "1_linux_x86-64");
}

#[test]
fn default_steam_web_api_key_is_decoded() {
    let key = steam_web_api_key();
    assert_eq!(key.len(), 32);
    assert!(key.chars().all(|ch| ch.is_ascii_alphanumeric()));
    assert_eq!(key, steam_web_api_key());
}
