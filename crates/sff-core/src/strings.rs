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

//! Application constants.
//!
//! Port of `sff/core/strings.py`: version, repository/release metadata and the
//! shared public Steam Web API key used by the free manifest providers.

use std::sync::OnceLock;

/// Application version.
pub const VERSION: &str = "6.10.1";

/// Base64 form of the shared provider Steam Web API key.
const STEAM_WEB_API_KEY_BASE64: &str = "MUREMDQ1MEE5OUY1NzM2OTNDRDAzMUVCQjE2MDkwN0Q=";

/// Shared public Steam Web API key (used when the user has not set their own).
pub fn steam_web_api_key() -> &'static str {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(STEAM_WEB_API_KEY_BASE64)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default()
    })
    .as_str()
}

/// GitHub account owning the SteaMidra source repository.
pub const GITHUB_USERNAME: &str = "Midrags";
/// SteaMidra source repository name.
pub const REPO_NAME: &str = "sff";
/// GitHub account hosting the upstream update source.
pub const GITHUB_UPDATE_USERNAME: &str = "drappula";
/// Upstream update repository name.
pub const REPO_UPDATE_NAME: &str = "SFF";
/// Upstream release page URL.
pub const RELEASE_PAGE_URL: &str = "https://github.com/drappula/SFF/releases/";
/// Windows release asset prefix.
pub const WINDOWS_RELEASE_PREFIX: &str = "0_windows_x86-64";
/// Linux release asset prefix.
pub const LINUX_RELEASE_PREFIX: &str = "1_linux_x86-64";
