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

//! Remove-game metadata cleanup: Lua file, ACF, cached manifests and
//! `config.vdf` decryption keys. Port of the non-interactive part of
//! `UI.remove_game_menu` in `sff/ui/ui.py`.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::acf::Acf;
use crate::steam_tools::{remove_acf_and_manifests, remove_lua_from_steam};
use crate::vdf::VdfError;
use crate::writer::{WriteError, find_app_manifest_acf, remove_decryption_keys};

/// How much metadata to remove for an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveGameScope {
    /// Only `config/stplug-in/<app>.lua` (and the legacy stray copy).
    LuaOnly,
    /// Lua + ACF + manifests referenced by the ACF.
    Full,
    /// Full clean plus `config.vdf` decryption keys for those depots.
    FullWithKeys,
}

impl RemoveGameScope {
    /// Whether the ACF and cached manifests are removed.
    pub fn includes_acf(self) -> bool {
        matches!(self, RemoveGameScope::Full | RemoveGameScope::FullWithKeys)
    }

    /// Whether depot decryption keys are removed from `config.vdf`.
    pub fn includes_keys(self) -> bool {
        matches!(self, RemoveGameScope::FullWithKeys)
    }
}

/// Failure from remove-game cleanup.
#[derive(Debug)]
pub enum RemoveGameError {
    /// App id was missing or not numeric.
    InvalidAppId(String),
    /// Filesystem error.
    Io(io::Error),
    /// ACF parse error.
    Vdf(VdfError),
    /// `config.vdf` edit error.
    Write(WriteError),
}

impl fmt::Display for RemoveGameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RemoveGameError::InvalidAppId(raw) => {
                write!(f, "invalid app id: '{raw}' is not numeric")
            }
            RemoveGameError::Io(err) => write!(f, "i/o error: {err}"),
            RemoveGameError::Vdf(err) => write!(f, "ACF parse error: {err}"),
            RemoveGameError::Write(err) => write!(f, "Steam config write error: {err}"),
        }
    }
}

impl std::error::Error for RemoveGameError {}

impl From<io::Error> for RemoveGameError {
    fn from(err: io::Error) -> RemoveGameError {
        RemoveGameError::Io(err)
    }
}

impl From<VdfError> for RemoveGameError {
    fn from(err: VdfError) -> RemoveGameError {
        RemoveGameError::Vdf(err)
    }
}

impl From<WriteError> for RemoveGameError {
    fn from(err: WriteError) -> RemoveGameError {
        RemoveGameError::Write(err)
    }
}

/// Result of one remove-game run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveGameReport {
    /// App id cleaned.
    pub app_id: String,
    /// Whether a Lua file existed and was removed.
    pub lua_removed: bool,
    /// ACF path that was removed, if any.
    pub acf_path: Option<PathBuf>,
    /// Manifest files deleted from both depotcache folders.
    pub manifests_deleted: usize,
    /// Decryption keys removed from `config.vdf`.
    pub keys_removed: usize,
}

/// Removes metadata for `app_id` from `steam_path` according to `scope`.
pub fn remove_game(
    steam_path: &Path,
    app_id: &str,
    scope: RemoveGameScope,
) -> Result<RemoveGameReport, RemoveGameError> {
    let app_id = app_id.trim();
    if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(RemoveGameError::InvalidAppId(app_id.to_string()));
    }
    let lua_targets = [
        steam_path
            .join("config")
            .join("stplug-in")
            .join(format!("{app_id}.lua")),
        steam_path.join("config").join(format!("{app_id}.lua")),
    ];
    let had_lua = lua_targets.iter().any(|path| path.exists());
    remove_lua_from_steam(steam_path, app_id)?;

    let mut acf_path = None;
    let mut manifests_deleted = 0usize;
    let mut keys_removed = 0usize;
    if scope.includes_acf()
        && let Some(path) = find_app_manifest_acf(steam_path, app_id)
    {
        let text = std::fs::read_to_string(&path)?;
        let acf = Acf::parse(&text)?;
        let mut depots = BTreeMap::new();
        for (depot_id, manifest_id) in acf.mounted_depots() {
            if !depot_id.is_empty() && !manifest_id.is_empty() {
                depots.insert(depot_id.to_string(), manifest_id.to_string());
            }
        }
        for (depot_id, manifest_id) in acf.installed_depots() {
            if !depot_id.is_empty() && !manifest_id.is_empty() {
                depots
                    .entry(depot_id.to_string())
                    .or_insert_with(|| manifest_id.to_string());
            }
        }
        let total = remove_acf_and_manifests(steam_path, &depots, Some(&path))?;
        manifests_deleted = total.saturating_sub(1);
        acf_path = Some(path);
        if scope.includes_keys() && !depots.is_empty() {
            let depot_ids: Vec<String> = depots.keys().cloned().collect();
            match remove_decryption_keys(steam_path, &depot_ids) {
                Ok(removed) => keys_removed = removed,
                Err(WriteError::Io(err)) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(err.into()),
            }
        }
    }

    Ok(RemoveGameReport {
        app_id: app_id.to_string(),
        lua_removed: had_lua,
        acf_path,
        manifests_deleted,
        keys_removed,
    })
}
