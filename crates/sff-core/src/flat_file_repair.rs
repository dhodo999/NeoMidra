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

//! Repair for legacy flat backslash filenames ported from
//! `sff/linux/flat_file_repair.py`.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Minimum seconds between repair sweeps.
pub const CHECK_INTERVAL_S: u64 = 24 * 60 * 60;
/// Per-file pause used by the default wrapper.
pub const MOVE_PAUSE_S: f64 = 0.02;

/// Summary of one repair sweep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FlatRepairSummary {
    /// Game folders inspected.
    pub scanned_games: usize,
    /// Backslash-named files moved into place.
    pub repaired: usize,
    /// Files that could not be moved.
    pub failed: usize,
    /// Files whose destination already exists.
    pub skipped: usize,
}

/// True when the stamp is missing, unreadable, or older than the interval.
pub fn needs_check(stamp_file: &Path, now: f64) -> bool {
    let Ok(content) = fs::read_to_string(stamp_file) else {
        return true;
    };
    let trimmed = content.trim();
    let text = if trimmed.is_empty() { "0" } else { trimmed };
    let Ok(last) = text.parse::<f64>() else {
        return true;
    };
    now - last >= CHECK_INTERVAL_S as f64
}

/// Records the last sweep time.
pub fn mark_checked(stamp_file: &Path, now: f64) {
    if let Some(parent) = stamp_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(stamp_file, now.to_string());
}

/// Lists `steamapps/common/*` game folders across libraries and `steam_path`.
pub fn game_dirs(steam_path: &Path, libs: &[PathBuf]) -> Vec<PathBuf> {
    let mut all_libs: Vec<PathBuf> = libs.to_vec();
    all_libs.push(steam_path.to_path_buf());
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut out: Vec<PathBuf> = Vec::new();
    for lib in all_libs {
        let common = lib.join("steamapps").join("common");
        if !common.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&common) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        children.sort();
        for child in children {
            let key = fs::canonicalize(&child).unwrap_or_else(|_| child.clone());
            if seen.insert(key) {
                out.push(child);
            }
        }
    }
    out
}

fn move_file(src: &Path, dest: &Path) -> std::io::Result<()> {
    if fs::rename(src, dest).is_ok() {
        return Ok(());
    }
    fs::copy(src, dest)?;
    fs::remove_file(src)
}

/// Repairs flat backslash filenames with an explicit platform switch.
#[allow(clippy::too_many_arguments)]
pub fn repair_flat_files_with_platform(
    steam_path: &Path,
    libs: &[PathBuf],
    stamp_file: &Path,
    now: f64,
    pause: Option<Duration>,
    is_linux: bool,
    log: &dyn Fn(&str),
) -> FlatRepairSummary {
    let mut summary = FlatRepairSummary::default();
    if !is_linux {
        return summary;
    }
    if steam_path.as_os_str().is_empty() {
        return summary;
    }
    if !needs_check(stamp_file, now) {
        return summary;
    }
    for game_dir in game_dirs(steam_path, libs) {
        summary.scanned_games += 1;
        let Ok(entries) = fs::read_dir(&game_dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        paths.sort();
        for entry in paths {
            if !entry.is_file() {
                continue;
            }
            let Some(name) = entry.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !name.contains('\\') {
                continue;
            }
            let relative = name.replace('\\', "/");
            if relative.split('/').any(|part| part == "..") {
                summary.failed += 1;
                continue;
            }
            let dest = game_dir.join(&relative);
            if dest.exists() {
                summary.skipped += 1;
                continue;
            }
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match move_file(&entry, &dest) {
                Ok(()) => {
                    summary.repaired += 1;
                    if let Some(delay) = pause
                        && !delay.is_zero()
                    {
                        std::thread::sleep(delay);
                    }
                }
                Err(err) => {
                    log(&format!(
                        "flat-file repair failed for {}: {err}",
                        entry.display()
                    ));
                    summary.failed += 1;
                }
            }
        }
    }
    mark_checked(stamp_file, now);
    if summary.repaired > 0 || summary.failed > 0 {
        log(&format!(
            "flat-file repair: {} repaired, {} skipped, {} failed across {} games",
            summary.repaired, summary.skipped, summary.failed, summary.scanned_games
        ));
    }
    summary
}

/// Repairs flat backslash filenames on non-Windows hosts.
pub fn repair_flat_files(
    steam_path: &Path,
    libs: &[PathBuf],
    stamp_file: &Path,
    now: f64,
    pause: Option<Duration>,
    log: &dyn Fn(&str),
) -> FlatRepairSummary {
    repair_flat_files_with_platform(
        steam_path,
        libs,
        stamp_file,
        now,
        pause,
        !cfg!(windows),
        log,
    )
}
