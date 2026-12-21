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

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::acf::Acf;
use crate::lua_manager::parse_lua_contents;
use crate::steam_tools::{remove_acf_and_manifests, remove_lua_from_steam};
use crate::vdf::VdfError;
use crate::writer::{WriteError, find_app_manifest_acf, remove_decryption_keys};
use crate::yaml_config;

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

/// Extra locations cleaned during a full removal.
#[derive(Debug, Clone, Copy, Default)]
pub struct RemoveGameExtras<'a> {
    /// SteaMidra `saved_lua` directory used to find the game's depots.
    pub saved_lua_dir: Option<&'a Path>,
    /// SteaMidra staging directory (`<data_dir>/manifests`).
    pub staging_dir: Option<&'a Path>,
    /// SLSsteam `config.yaml` to unpin on full removal.
    pub slssteam_config: Option<&'a Path>,
}

fn purge_saved_lua_manifests(
    steam_path: &Path,
    staging_dir: Option<&Path>,
    depots: &BTreeSet<String>,
) -> usize {
    let mut directories: Vec<PathBuf> = Vec::new();
    if let Some(staging) = staging_dir {
        directories.push(staging.to_path_buf());
    }
    directories.push(steam_path.join("depotcache"));
    directories.push(steam_path.join("config").join("depotcache"));
    let mut removed = 0usize;
    for directory in directories {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !name.ends_with(".manifest") {
                continue;
            }
            let Some((depot, _)) = name.split_once('_') else {
                continue;
            };
            if depots.contains(depot) && std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// Removes metadata for `app_id` from `steam_path` according to `scope`.
pub fn remove_game(
    steam_path: &Path,
    app_id: &str,
    scope: RemoveGameScope,
) -> Result<RemoveGameReport, RemoveGameError> {
    remove_game_with_extras(steam_path, app_id, scope, RemoveGameExtras::default())
}

/// Removes metadata for `app_id`, also cleaning saved-Lua depots, staging
/// manifests and SLSsteam pins when `extras` supplies them.
pub fn remove_game_with_extras(
    steam_path: &Path,
    app_id: &str,
    scope: RemoveGameScope,
    extras: RemoveGameExtras<'_>,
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
    let mut saved_depots = BTreeSet::new();
    if scope.includes_acf() {
        if let Some(saved_dir) = extras.saved_lua_dir {
            let saved_path = saved_dir.join(format!("{app_id}.lua"));
            if let Ok(text) = std::fs::read_to_string(&saved_path)
                && let Some(parsed) = parse_lua_contents(&text, Some(&saved_path))
            {
                for pair in parsed.depots {
                    saved_depots.insert(pair.depot_id);
                }
            }
        }
        if let Some(path) = find_app_manifest_acf(steam_path, app_id) {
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
        if let Some(config) = extras.slssteam_config {
            let _ = yaml_config::remove_additional_app(config, app_id);
            for depot in &saved_depots {
                let _ = yaml_config::remove_manifest_id(config, depot);
            }
        }
        let mut purge_depots = saved_depots;
        purge_depots.insert(app_id.to_string());
        manifests_deleted +=
            purge_saved_lua_manifests(steam_path, extras.staging_dir, &purge_depots);
    }

    Ok(RemoveGameReport {
        app_id: app_id.to_string(),
        lua_removed: had_lua,
        acf_path,
        manifests_deleted,
        keys_removed,
    })
}
