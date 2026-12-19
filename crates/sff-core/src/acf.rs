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

//! `appmanifest_<appid>.acf` field access and Steam `AppState` bitflags.
//!
//! Port of `sff/core/storage/acf.py` (`AppState`, `ACFParser`).

use crate::vdf::{Vdf, VdfError};

/// Steam's `AppState.StateFlags` bit set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AppState(u32);

impl AppState {
    /// No flags set.
    pub const INVALID: AppState = AppState(0);
    /// App is not installed.
    pub const UNINSTALLED: AppState = AppState(1);
    /// An update is queued.
    pub const UPDATE_REQUIRED: AppState = AppState(2);
    /// App is installed and usable.
    pub const FULLY_INSTALLED: AppState = AppState(4);
    /// App files are encrypted.
    pub const ENCRYPTED: AppState = AppState(8);
    /// App is locked by Steam.
    pub const LOCKED: AppState = AppState(16);
    /// Files are missing.
    pub const FILES_MISSING: AppState = AppState(32);
    /// App process is running.
    pub const APP_RUNNING: AppState = AppState(64);
    /// Files are corrupt.
    pub const FILES_CORRUPT: AppState = AppState(128);
    /// Update is running.
    pub const UPDATE_RUNNING: AppState = AppState(256);
    /// Update is paused.
    pub const UPDATE_PAUSED: AppState = AppState(512);
    /// Update has started.
    pub const UPDATE_STARTED: AppState = AppState(1024);
    /// App is uninstalling.
    pub const UNINSTALLING: AppState = AppState(2048);
    /// Backup is running.
    pub const BACKUP_RUNNING: AppState = AppState(4096);
    /// App is reconfiguring.
    pub const RECONFIGURING: AppState = AppState(65_536);
    /// App is validating files.
    pub const VALIDATING: AppState = AppState(131_072);
    /// Files are being added.
    pub const ADDING_FILES: AppState = AppState(262_144);
    /// Disk space is being preallocated.
    pub const PREALLOCATING: AppState = AppState(524_288);
    /// App is downloading.
    pub const DOWNLOADING: AppState = AppState(1_048_576);
    /// Update is staging.
    pub const STAGING: AppState = AppState(2_097_152);
    /// Update is committing.
    pub const COMMITTING: AppState = AppState(4_194_304);
    /// Update is stopping.
    pub const UPDATE_STOPPING: AppState = AppState(8_388_608);
    /// Reserved flag 1.
    pub const RESERVED1: AppState = AppState(16_777_216);
    /// Reserved flag 2.
    pub const RESERVED2: AppState = AppState(33_554_432);

    /// Raw bit value.
    pub fn bits(self) -> u32 {
        self.0
    }

    /// Wraps raw bits from an ACF file.
    pub fn from_bits(bits: u32) -> AppState {
        AppState(bits)
    }

    /// True when every bit in `other` is set.
    pub fn contains(self, other: AppState) -> bool {
        (self.0 & other.0) == other.0
    }

    /// True when no flag bit is set.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl std::ops::BitOr for AppState {
    type Output = AppState;

    fn bitor(self, rhs: AppState) -> AppState {
        AppState(self.0 | rhs.0)
    }
}

/// A parsed `appmanifest_<appid>.acf` document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Acf {
    root: Vdf,
}

impl Acf {
    /// Parses ACF text.
    pub fn parse(text: &str) -> Result<Acf, VdfError> {
        Ok(Acf::from_vdf(Vdf::parse(text)?))
    }

    /// Wraps an already parsed VDF tree.
    pub fn from_vdf(root: Vdf) -> Acf {
        Acf { root }
    }

    /// `AppState.name`, if present.
    pub fn name(&self) -> Option<&str> {
        self.app_state().and_then(|state| state.get_str("name"))
    }

    /// `AppState.appid` as a number; `None` unless it is all digits.
    pub fn app_id(&self) -> Option<u64> {
        self.digits("appid").and_then(|raw| raw.parse().ok())
    }

    /// `AppState.StateFlags` as flags; `None` unless it is all digits.
    pub fn state(&self) -> Option<AppState> {
        self.digits("StateFlags")
            .and_then(|raw| raw.parse::<u32>().ok())
            .map(AppState::from_bits)
    }

    /// `AppState.installdir`, or `""` when absent.
    pub fn install_dir(&self) -> &str {
        self.app_state()
            .and_then(|state| state.get_str("installdir"))
            .unwrap_or("")
    }

    /// True when `StateFlags` has the update-required bit.
    pub fn needs_update(&self) -> bool {
        self.state()
            .is_some_and(|state| state.contains(AppState::UPDATE_REQUIRED))
    }

    /// `AppState.MountedDepots` as `(depot_id, manifest_id)` pairs in file order.
    pub fn mounted_depots(&self) -> Vec<(&str, &str)> {
        let Some(depots) = self
            .app_state()
            .and_then(|state| state.get_block("MountedDepots"))
        else {
            return Vec::new();
        };
        depots
            .entries()
            .iter()
            .filter_map(|(key, value)| match value {
                crate::vdf::Value::Str(manifest) => Some((key.as_str(), manifest.as_str())),
                crate::vdf::Value::Block(_) => None,
            })
            .collect()
    }

    /// `AppState.InstalledDepots` as `(depot_id, manifest_id)` pairs in file
    /// order, skipping entries without a string `manifest`.
    pub fn installed_depots(&self) -> Vec<(&str, &str)> {
        let Some(depots) = self
            .app_state()
            .and_then(|state| state.get_block("InstalledDepots"))
        else {
            return Vec::new();
        };
        depots
            .entries()
            .iter()
            .filter_map(|(key, value)| match value {
                crate::vdf::Value::Block(entry) => Some((key.as_str(), entry.get_str("manifest")?)),
                crate::vdf::Value::Str(_) => None,
            })
            .collect()
    }

    fn app_state(&self) -> Option<&Vdf> {
        self.root.get_block("AppState")
    }

    fn digits(&self, key: &str) -> Option<&str> {
        self.app_state()
            .and_then(|state| state.get_str(key))
            .filter(|raw| !raw.is_empty() && raw.bytes().all(|byte| byte.is_ascii_digit()))
    }
}
