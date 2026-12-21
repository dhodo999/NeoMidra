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

//! Import user data from a legacy SteaMidra installation folder.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Known top-level files copied from a legacy data folder.
pub const LEGACY_FILES: [&str; 13] = [
    ".sff_encryption_key",
    "settings.bin",
    "recent_files.json",
    "download_queue.json",
    "download_history.json",
    "acf_pending_queue.json",
    "api_cache.json",
    "analytics.json",
    "gdrive_token.json",
    "gdrive_client.json",
    "official_store_items.json",
    "steam_downgrade_versions.json",
    "fallback_depotkeys.json",
];

/// Known top-level folders copied from a legacy data folder.
pub const LEGACY_DIRS: [&str; 7] = [
    "saved_lua",
    "manifests",
    "provider_cache",
    "store_metadata",
    "fix_game_cache",
    "webui_custom",
    "dlc_unlocker_cache",
];

/// Failure opening a legacy import source.
#[derive(Debug)]
pub enum LegacyImportError {
    /// Source directory does not exist.
    SourceMissing(PathBuf),
    /// Source and target resolve to the same directory.
    SameDirectory(PathBuf),
    /// Filesystem error while creating the target directory.
    Io(io::Error),
}

impl fmt::Display for LegacyImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LegacyImportError::SourceMissing(path) => {
                write!(f, "Legacy data folder not found: {}", path.display())
            }
            LegacyImportError::SameDirectory(path) => {
                write!(
                    f,
                    "Legacy data folder is already the active data folder: {}",
                    path.display()
                )
            }
            LegacyImportError::Io(err) => write!(f, "Legacy import failed: {err}"),
        }
    }
}

impl std::error::Error for LegacyImportError {}

/// Summary counts for a detected legacy data folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LegacyDataSummary {
    /// Total files found across known legacy entries.
    pub files: usize,
    /// True when a legacy `settings.bin` exists.
    pub has_settings: bool,
    /// Number of files under `saved_lua`.
    pub saved_lua: usize,
    /// Number of files under `manifests`.
    pub manifests: usize,
}

/// Result of one legacy import pass.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LegacyImportReport {
    /// Files copied successfully.
    pub imported_files: usize,
    /// Files skipped because the target already existed.
    pub skipped_files: usize,
    /// Relative paths copied.
    pub imported: Vec<String>,
    /// Relative paths skipped.
    pub skipped: Vec<String>,
    /// Per-file copy errors.
    pub errors: Vec<String>,
}

fn count_files(root: &Path) -> usize {
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut total = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            total += count_files(&path);
        } else if path.is_file() {
            total += 1;
        }
    }
    total
}

/// True when `root` contains any known legacy data entry.
pub fn is_legacy_data_dir(root: &Path) -> bool {
    if !root.is_dir() {
        return false;
    }
    LEGACY_FILES.iter().any(|name| root.join(name).is_file())
        || LEGACY_DIRS.iter().any(|name| root.join(name).is_dir())
}

/// Counts legacy entries under `root`.
pub fn summarize_legacy_data(root: &Path) -> LegacyDataSummary {
    let mut summary = LegacyDataSummary {
        has_settings: root.join("settings.bin").is_file(),
        ..LegacyDataSummary::default()
    };
    for name in LEGACY_FILES {
        if root.join(name).is_file() {
            summary.files += 1;
        }
    }
    for name in LEGACY_DIRS {
        let count = count_files(&root.join(name));
        if name == "saved_lua" {
            summary.saved_lua = count;
        } else if name == "manifests" {
            summary.manifests = count;
        }
        summary.files += count;
    }
    summary
}

fn copy_one(
    source: &Path,
    target: &Path,
    rel_text: &str,
    overwrite: bool,
    report: &mut LegacyImportReport,
) {
    let destination = target.join(rel_text);
    if destination.exists() && !overwrite {
        report.skipped_files += 1;
        report.skipped.push(rel_text.to_string());
        return;
    }
    if let Some(parent) = destination.parent()
        && let Err(err) = fs::create_dir_all(parent)
    {
        report.errors.push(format!("{rel_text}: {err}"));
        return;
    }
    match fs::copy(source, &destination) {
        Ok(_) => {
            report.imported_files += 1;
            report.imported.push(rel_text.to_string());
        }
        Err(err) => report.errors.push(format!("{rel_text}: {err}")),
    }
}

fn copy_tree(
    source_root: &Path,
    current: &Path,
    target_root: &Path,
    overwrite: bool,
    report: &mut LegacyImportReport,
) {
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_tree(source_root, &path, target_root, overwrite, report);
            continue;
        }
        if !path.is_file() {
            continue;
        }
        let Ok(rel) = path.strip_prefix(source_root) else {
            continue;
        };
        let rel_text = rel.to_string_lossy().replace('\\', "/");
        copy_one(&path, target_root, &rel_text, overwrite, report);
    }
}

/// Copies known legacy data entries from `source` into `target`.
pub fn import_legacy_data(
    source: &Path,
    target: &Path,
    overwrite: bool,
) -> Result<LegacyImportReport, LegacyImportError> {
    if !source.is_dir() {
        return Err(LegacyImportError::SourceMissing(source.to_path_buf()));
    }
    let source_real = source
        .canonicalize()
        .unwrap_or_else(|_| source.to_path_buf());
    let target_real = target
        .canonicalize()
        .unwrap_or_else(|_| target.to_path_buf());
    if source_real == target_real {
        return Err(LegacyImportError::SameDirectory(source.to_path_buf()));
    }
    fs::create_dir_all(target).map_err(LegacyImportError::Io)?;
    let mut report = LegacyImportReport::default();
    for name in LEGACY_FILES {
        let path = source.join(name);
        if path.is_file() {
            copy_one(&path, target, name, overwrite, &mut report);
        }
    }
    for name in LEGACY_DIRS {
        let directory = source.join(name);
        if directory.is_dir() {
            copy_tree(
                &directory,
                &directory,
                &target.join(name),
                overwrite,
                &mut report,
            );
        }
    }
    Ok(report)
}
