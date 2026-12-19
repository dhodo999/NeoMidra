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

//! Install Lua files and manifests into Steam's config directories.
//!
//! Port of `sff/steam_tools_compat.py`: Lua files go to
//! `Steam/config/stplug-in/<app_id>.lua`, manifests to `Steam/depotcache` and
//! `Steam/config/depotcache`. The Linux-only "stop Steam before writing
//! stplug-in" guard is a process-control hook owned by the platform layer
//! (P3.3); these functions are pure filesystem operations that return I/O
//! errors instead of swallowing them.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// Sub-directory of `Steam/config` holding installed Lua files.
pub const STPLUGIN_DIR: &str = "stplug-in";

/// Copies a Lua file into `steam/config/stplug-in/<app_id>.lua`. Returns
/// `Ok(false)` when the source file does not exist.
pub fn install_lua_to_steam(
    steam_path: &Path,
    app_id: &str,
    lua_source_path: &Path,
) -> io::Result<bool> {
    if !lua_source_path.exists() {
        return Ok(false);
    }
    let dest_dir = steam_path.join("config").join(STPLUGIN_DIR);
    std::fs::create_dir_all(&dest_dir)?;
    let dest_file = dest_dir.join(format!("{app_id}.lua"));
    std::fs::copy(lua_source_path, &dest_file)?;
    Ok(true)
}

/// Splits a canonical `<appid>_<manifest_id>.manifest` name into its two
/// numeric parts, `None` for other names.
pub fn detect_manifest_appid_and_gid(manifest_path: &Path) -> Option<(String, String)> {
    let stem = manifest_path.file_stem()?.to_str()?;
    let (head, tail) = stem.split_once('_')?;
    if !is_digits(head) || !is_digits(tail) {
        return None;
    }
    Some((head.to_string(), tail.to_string()))
}

/// Copies a manifest into `steam/config/depotcache`. Returns `Ok(false)` when
/// the source does not exist.
pub fn sync_manifest_to_config_depotcache(
    steam_path: &Path,
    manifest_path: &Path,
) -> io::Result<bool> {
    if !manifest_path.exists() {
        return Ok(false);
    }
    let config_depot = config_depotcache(steam_path);
    std::fs::create_dir_all(&config_depot)?;
    let Some(name) = manifest_path.file_name() else {
        return Ok(true);
    };
    let dest = config_depot.join(name);
    let same = match (dest.canonicalize(), manifest_path.canonicalize()) {
        (Ok(dest_real), Ok(source_real)) => dest_real == source_real,
        _ => dest == manifest_path,
    };
    if !same {
        std::fs::copy(manifest_path, &dest)?;
    }
    Ok(true)
}

/// Removes `steam/config/stplug-in/<app_id>.lua` and the legacy stray
/// `steam/config/<app_id>.lua`. Returns `Ok(true)` whether or not files
/// existed.
pub fn remove_lua_from_steam(steam_path: &Path, app_id: &str) -> io::Result<bool> {
    let targets = [
        steam_path
            .join("config")
            .join(STPLUGIN_DIR)
            .join(format!("{app_id}.lua")),
        steam_path.join("config").join(format!("{app_id}.lua")),
    ];
    for target in targets {
        match std::fs::remove_file(&target) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    Ok(true)
}

/// Deletes every `mounted_depots` manifest from both depotcache folders, plus
/// `acf_path` when given. Returns how many files were deleted.
pub fn remove_acf_and_manifests(
    steam_path: &Path,
    mounted_depots: &BTreeMap<String, String>,
    acf_path: Option<&Path>,
) -> io::Result<usize> {
    let mut deleted = 0;
    let caches = [steam_path.join("depotcache"), config_depotcache(steam_path)];
    for (depot_id, manifest_id) in mounted_depots {
        let filename = format!("{depot_id}_{manifest_id}.manifest");
        for cache in &caches {
            let target = cache.join(&filename);
            if target.exists() {
                std::fs::remove_file(&target)?;
                deleted += 1;
            }
        }
    }
    if let Some(acf) = acf_path
        && acf.exists()
    {
        std::fs::remove_file(acf)?;
        deleted += 1;
    }
    Ok(deleted)
}

fn config_depotcache(steam_path: &Path) -> PathBuf {
    steam_path.join("config").join("depotcache")
}

fn is_digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}
