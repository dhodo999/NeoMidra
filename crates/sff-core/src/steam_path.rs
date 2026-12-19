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

//! Steam installation path discovery.
//!
//! Port of `sff/steam_path.py`: probe chain (saved setting, platform probe,
//! manual prompt) with `steamapps` validation, Linux candidate locations and
//! the resolved-path change check. The Windows registry probe stays with the
//! platform layer (P3.2) and is passed in as a probe closure.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::library::resolve_path;

/// Failure to resolve a Steam installation path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SteamPathError {
    /// No probe produced a valid Steam directory.
    NotFound,
}

impl fmt::Display for SteamPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SteamPathError::NotFound => write!(f, "Steam path could not be resolved."),
        }
    }
}

impl std::error::Error for SteamPathError {}

/// Result of [`resolve_steam_path`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamPathResolution {
    /// Validated Steam root.
    pub path: PathBuf,
    /// Canonical path string without the Windows verbatim prefix.
    pub resolved: String,
    /// True when `resolved` differs from the previous saved setting.
    pub changed: bool,
}

/// True when `path` is a directory containing a `steamapps` folder.
pub fn validate_steam_path(path: Option<&Path>) -> bool {
    let Some(path) = path else {
        return false;
    };
    path.join("steamapps").is_dir()
}

/// Candidate Steam roots on Linux, in the predecessor's probe order.
pub fn linux_steam_candidates(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".steam").join("steam"),
        home.join(".local").join("share").join("Steam"),
        home.join(".var")
            .join("app")
            .join("com.valvesoftware.Steam")
            .join("data")
            .join("Steam"),
        home.join("snap")
            .join("steam")
            .join("common")
            .join(".steam")
            .join("steam"),
    ]
}

/// First Linux candidate containing `steamapps`, canonicalized.
pub fn linux_steam_probe(home: &Path) -> Option<PathBuf> {
    for candidate in linux_steam_candidates(home) {
        if validate_steam_path(Some(&candidate)) {
            return Some(resolve_path(&candidate).unwrap_or(candidate));
        }
    }
    None
}

/// Runs the probes in order and returns the first valid candidate.
pub fn first_valid_path(
    probes: &[&dyn Fn() -> Option<PathBuf>],
) -> Result<PathBuf, SteamPathError> {
    for probe in probes {
        if let Some(candidate) = probe()
            && validate_steam_path(Some(&candidate))
        {
            return Ok(candidate);
        }
    }
    Err(SteamPathError::NotFound)
}

/// Resolves the Steam path from the probes, falling back to the manual probe,
/// and reports the canonical string plus whether it changed.
pub fn resolve_steam_path(
    previous_setting: Option<&str>,
    probes: &[&dyn Fn() -> Option<PathBuf>],
    manual: Option<&dyn Fn() -> Option<PathBuf>>,
) -> Result<SteamPathResolution, SteamPathError> {
    let mut all_probes: Vec<&dyn Fn() -> Option<PathBuf>> = probes.to_vec();
    if let Some(manual) = manual {
        all_probes.push(manual);
    }
    let path = first_valid_path(&all_probes)?;
    let resolved = resolve_path(&path)
        .map(|canonical| canonical.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string_lossy().into_owned());
    let changed = previous_setting != Some(resolved.as_str());
    Ok(SteamPathResolution {
        path,
        resolved,
        changed,
    })
}
