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

//! Manifest preserver.
//!
//! Port of `sff/manifest_watcher/preserver.py`: restores manifests Steam
//! wipes from `depotcache` using the canonical staged copies, plus the
//! polling pass, watcher folder selection and setting parser. Platform
//! change-notification loops (ReadDirectoryChangesW/inotify) stay with the
//! CLI thread layer, which calls [`polling_restore_pass`] or
//! [`restore_manifest`].

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

/// Mirrors `_is_preserve_enabled`: default on; `false` or a string in
/// `("false", "0", "no")` (trimmed, case-insensitive) turns it off.
pub fn is_preserve_enabled_value(value: Option<&Value>) -> bool {
    let Some(value) = value else {
        return true;
    };
    if let Value::Bool(false) = value {
        return false;
    }
    if let Value::String(text) = value {
        let normalized = text.trim().to_lowercase();
        if normalization_is_off(&normalized) {
            return false;
        }
    }
    true
}

fn normalization_is_off(normalized: &str) -> bool {
    matches!(normalized, "false" | "0" | "no")
}

/// Kept as a no-op shim: the staging folder is the canonical store.
pub fn backup_manifest(
    _library: &Path,
    _appid: i64,
    _manifest_gid: &str,
    _source_path: &Path,
) -> Option<PathBuf> {
    None
}

/// Restores a missing manifest from `staging_dir` if a staged copy exists.
pub fn restore_manifest(
    deleted_path: &Path,
    staging_dir: &Path,
    enabled: bool,
    log: &dyn Fn(&str),
) -> bool {
    if !enabled {
        return false;
    }
    if deleted_path.is_file() {
        return false;
    }
    if !staging_dir.is_dir() {
        return false;
    }
    let Some(name) = deleted_path.file_name() else {
        return false;
    };
    let source = staging_dir.join(name);
    if !source.is_file() {
        return false;
    }
    if let Some(parent) = deleted_path.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    match std::fs::copy(&source, deleted_path) {
        Ok(_) => {
            if let Ok(file) = std::fs::File::options().write(true).open(deleted_path) {
                let _ = file.set_modified(SystemTime::now());
            }
            log(&format!(
                "restore_manifest: restored {} from staging dir",
                deleted_path.display()
            ));
            true
        }
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            log(&format!(
                "restore_manifest: {} held by Steam ({err})",
                deleted_path.display()
            ));
            false
        }
        Err(err) => {
            log(&format!(
                "restore_manifest failed for {}: {err}",
                deleted_path.display()
            ));
            false
        }
    }
}

fn snapshot_files(depotcache: &Path) -> BTreeSet<String> {
    let Ok(entries) = std::fs::read_dir(depotcache) else {
        return BTreeSet::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .collect()
}

/// One polling pass over `depotcache`: restores files that disappeared since
/// `seen` and re-snapshots the folder afterwards. Returns the number of
/// manifests restored.
pub fn polling_restore_pass(
    depotcache: &Path,
    seen: &mut BTreeSet<String>,
    staging_dir: &Path,
    enabled: bool,
    log: &dyn Fn(&str),
) -> usize {
    let current = snapshot_files(depotcache);
    let gone: Vec<String> = seen.difference(&current).cloned().collect();
    let mut restored = 0;
    for filename in gone {
        if restore_manifest(&depotcache.join(&filename), staging_dir, enabled, log) {
            restored += 1;
        }
    }
    *seen = snapshot_files(depotcache);
    restored
}

/// Cache folders watched for a Steam root: `<root>/depotcache` and
/// `<root>/config/depotcache`.
pub fn watcher_dirs(steam_root: &Path) -> Vec<PathBuf> {
    vec![
        steam_root.join("depotcache"),
        steam_root.join("config").join("depotcache"),
    ]
}

/// Only the watcher folders that exist.
pub fn existing_watcher_dirs(steam_root: &Path) -> Vec<PathBuf> {
    watcher_dirs(steam_root)
        .into_iter()
        .filter(|path| path.is_dir())
        .collect()
}
