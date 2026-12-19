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

//! Uplay R1/R2 DLC unlocker file management.
//!
//! Port of `sff/dlc_unlockers/uplay_r1.py` and `uplay_r2.py`: backs up the
//! original loader DLL, copies the unlocker DLL in its place, writes the
//! JSONC config with the predecessor's exact layout, and restores the backup
//! on uninstall. Both variants share one implementation selected by
//! [`UplayVariant`].

use std::path::Path;

/// Which Ubisoft loader is being replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UplayVariant {
    /// `uplay_r1_loader.dll` (older Ubisoft Connect titles).
    R1,
    /// `upc_r2_loader.dll` (newer Ubisoft Connect titles).
    R2,
}

impl UplayVariant {
    /// Config file written into the game directory.
    pub fn config_filename(self) -> &'static str {
        match self {
            UplayVariant::R1 => "UplayR1Unlocker.jsonc",
            UplayVariant::R2 => "UplayR2Unlocker.jsonc",
        }
    }

    /// Loader DLL replaced in the game directory.
    pub fn target_dll(self) -> &'static str {
        match self {
            UplayVariant::R1 => "uplay_r1_loader.dll",
            UplayVariant::R2 => "upc_r2_loader.dll",
        }
    }

    /// Unlocker DLL file name inside the release package.
    pub fn unlocker_dll(self) -> &'static str {
        match self {
            UplayVariant::R1 => "uplay_r1_loader.dll",
            UplayVariant::R2 => "UplayR2Unlocker.dll",
        }
    }

    /// Display name used in log/error messages.
    pub fn display_name(self) -> &'static str {
        match self {
            UplayVariant::R1 => "Uplay R1 Unlocker",
            UplayVariant::R2 => "Uplay R2 Unlocker",
        }
    }

    /// Backup file name (`<stem>_o.dll`).
    pub fn backup_dll(self) -> String {
        format!("{}_o.dll", self.target_dll().replace(".dll", ""))
    }
}

/// The unlock-all config, formatted like Python `json.dump(..., indent=2)`.
pub fn config_json() -> String {
    "{\n  \"logging\": false,\n  \"lang\": \"default\",\n  \"blacklist\": []\n}".to_string()
}

/// True when both the config and the backup DLL exist.
pub fn is_installed(variant: UplayVariant, game_dir: &Path) -> bool {
    game_dir.join(variant.config_filename()).exists()
        && game_dir.join(variant.backup_dll()).exists()
}

/// Installs the unlocker into `game_dir`, optionally sourcing the unlocker DLL
/// from `unlocker_dir` instead of `game_dir`.
pub fn install(
    variant: UplayVariant,
    game_dir: &Path,
    unlocker_dir: Option<&Path>,
) -> Result<(), String> {
    let target = game_dir.join(variant.target_dll());
    let backup = game_dir.join(variant.backup_dll());
    match variant {
        UplayVariant::R1 => {
            if !target.exists() {
                return Err(format!("Original DLL not found: {}", target.display()));
            }
        }
        UplayVariant::R2 => {
            if !target.exists() && !backup.exists() {
                return Err(format!("Target DLL not found: {}", target.display()));
            }
        }
    }
    if !backup.exists() {
        if !target.exists() {
            return Err(format!("Original DLL not found: {}", target.display()));
        }
        std::fs::copy(&target, &backup).map_err(|err| err.to_string())?;
    }
    let source_dir = unlocker_dir.unwrap_or(game_dir);
    let source = source_dir.join(variant.unlocker_dll());
    if !source.exists() {
        return Err(format!(
            "{} DLL not found: {}",
            variant.display_name(),
            source.display()
        ));
    }
    std::fs::copy(&source, &target).map_err(|err| err.to_string())?;
    std::fs::write(game_dir.join(variant.config_filename()), config_json())
        .map_err(|err| err.to_string())?;
    Ok(())
}

/// Restores the backed-up loader, removes the config and (for R2) any stray
/// unlocker DLL left in the game directory.
pub fn uninstall(variant: UplayVariant, game_dir: &Path) -> Result<(), String> {
    let config = game_dir.join(variant.config_filename());
    if config.exists() {
        std::fs::remove_file(&config).map_err(|err| err.to_string())?;
    }
    let backup = game_dir.join(variant.backup_dll());
    let target = game_dir.join(variant.target_dll());
    if backup.exists() {
        if target.exists() {
            std::fs::remove_file(&target).map_err(|err| err.to_string())?;
        }
        std::fs::copy(&backup, &target).map_err(|err| err.to_string())?;
        std::fs::remove_file(&backup).map_err(|err| err.to_string())?;
    }
    if variant == UplayVariant::R2 {
        let stray = game_dir.join(variant.unlocker_dll());
        if stray.exists() {
            std::fs::remove_file(&stray).map_err(|err| err.to_string())?;
        }
    }
    Ok(())
}
