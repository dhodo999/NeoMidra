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

//! Timestamped backups of critical files and folders.
//!
//! Port of `sff/backup.py`. The timestamp and retention count are passed in
//! by the caller instead of reading the clock and settings globally.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Default number of backups kept per source.
pub const DEFAULT_RETENTION: usize = 5;

fn copy_dir_recursive(source: &Path, destination: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn set_mtime(path: &Path, time: SystemTime) {
    if let Ok(file) = std::fs::File::options().write(true).open(path) {
        let _ = file.set_modified(time);
    }
}

fn copy_entry(source: &Path, destination: &Path) -> std::io::Result<()> {
    if source.is_dir() {
        copy_dir_recursive(source, destination)?;
        let now = SystemTime::now();
        set_mtime(destination, now);
    } else {
        std::fs::copy(source, destination)?;
    }
    Ok(())
}

fn entry_mtime(path: &Path) -> SystemTime {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

fn remove_entry(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// Creates a `<name>_<timestamp>` backup of `source` under `backup_dir` and
/// prunes old backups matching the source name beyond `retention`.
pub fn create_backup(
    backup_dir: &Path,
    source: &Path,
    backup_name: Option<&str>,
    timestamp: &str,
    retention: usize,
) -> Option<PathBuf> {
    if !source.exists() {
        return None;
    }
    if std::fs::create_dir_all(backup_dir).is_err() {
        return None;
    }
    let source_name = source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let folder_name = match backup_name {
        Some(name) => format!("{name}_{timestamp}"),
        None => format!("{source_name}_{timestamp}"),
    };
    let backup_path = backup_dir.join(folder_name);
    if copy_entry(source, &backup_path).is_err() {
        return None;
    }
    cleanup_old_backups(backup_dir, &source_name, retention.max(1));
    Some(backup_path)
}

/// Whether a backup looks usable: non-empty file or non-empty folder.
pub fn verify_backup(backup_path: &Path) -> bool {
    if !backup_path.exists() {
        return false;
    }
    if backup_path.is_dir() {
        std::fs::read_dir(backup_path)
            .map(|mut entries| entries.next().is_some())
            .unwrap_or(false)
    } else {
        std::fs::metadata(backup_path)
            .map(|meta| meta.len() > 0)
            .unwrap_or(false)
    }
}

/// Replaces `destination` with the contents of `backup_path`.
pub fn restore_backup(backup_path: &Path, destination: &Path) -> bool {
    if !backup_path.exists() || !verify_backup(backup_path) {
        return false;
    }
    if destination.exists() && remove_entry(destination).is_err() {
        return false;
    }
    if let Some(parent) = destination.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    copy_entry(backup_path, destination).is_ok()
}

/// Lists backups in `backup_dir`, optionally filtered by name prefix, newest
/// first by modification time.
pub fn list_backups(backup_dir: &Path, filter_name: Option<&str>) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(backup_dir) else {
        return Vec::new();
    };
    let mut backups: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| match filter_name {
            Some(prefix) => path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(prefix)),
            None => true,
        })
        .collect();
    backups.sort_by_key(|path| std::cmp::Reverse(entry_mtime(path)));
    backups
}

/// Deletes backups matching `source_name` beyond the newest `retention`.
pub fn cleanup_old_backups(backup_dir: &Path, source_name: &str, retention: usize) {
    let backups = list_backups(backup_dir, Some(source_name));
    for backup in backups.into_iter().skip(retention) {
        let _ = remove_entry(&backup);
    }
}

/// Total size in bytes of all files under `backup_dir`.
pub fn backup_size(backup_dir: &Path) -> u64 {
    fn walk(directory: &Path, total: &mut u64) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, total);
            } else if let Ok(meta) = std::fs::metadata(&path) {
                *total += meta.len();
            }
        }
    }
    let mut total = 0;
    walk(backup_dir, &mut total);
    total
}
