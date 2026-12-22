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

//! Safe drive enumeration and on-disk Steam library discovery.
//!
//! Port of `sff/disk_utils.py`: classifies drive letters into ok / missing /
//! unreadable / BitLocker-locked / unsupported filesystem, using `sysinfo`
//! for filesystem types instead of psutil and `manage-bde` for the BitLocker
//! probe. Non-Windows targets have no drive letters, so enumeration is empty.

use std::path::{Path, PathBuf};

const CANDIDATE_SUBDIRS: [&str; 5] = [
    "SteamLibrary",
    "Steam",
    "Games/Steam",
    "Program Files (x86)/Steam",
    "Program Files/Steam",
];

/// Disk usage totals for the volume containing a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskUsage {
    /// Total volume capacity in bytes.
    pub total: u64,
    /// Used space in bytes.
    pub used: u64,
    /// Available space in bytes.
    pub free: u64,
}

/// Returns disk usage for the filesystem hosting `path`.
pub fn disk_usage(path: &Path) -> Option<DiskUsage> {
    use sysinfo::Disks;

    let disks = Disks::new_with_refreshed_list().ok()?;
    let target = path.to_string_lossy().replace('/', "\\");
    let target_lower = target.to_lowercase();
    let mut best: Option<(usize, &sysinfo::Disk)> = None;
    for disk in &disks {
        let point = disk.mount_point().to_string_lossy().replace('/', "\\");
        let point_lower = point.to_lowercase();
        if target_lower.starts_with(&point_lower)
            && best.is_none_or(|(len, _)| point_lower.len() > len)
        {
            best = Some((point_lower.len(), disk));
        }
    }
    let (_, disk) = best?;
    let total = disk.total_space();
    let free = disk.available_space();
    if total == 0 {
        return None;
    }
    Some(DiskUsage {
        total,
        used: total.saturating_sub(free),
        free,
    })
}

/// Classification of one drive letter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveStatus {
    /// Readable with a supported filesystem.
    Ok,
    /// The drive letter is not present.
    Missing,
    /// Access denied or permission error.
    Unreadable,
    /// Volume appears BitLocker-locked.
    BitlockerLocked,
    /// Mounted with a filesystem Windows cannot read natively.
    UnsupportedFs,
    /// Optical/SD reader without media.
    NoMedia,
}

impl DriveStatus {
    /// Predecessor constant string.
    pub fn as_str(self) -> &'static str {
        match self {
            DriveStatus::Ok => "ok",
            DriveStatus::Missing => "missing",
            DriveStatus::Unreadable => "unreadable",
            DriveStatus::BitlockerLocked => "bitlocker_locked",
            DriveStatus::UnsupportedFs => "unsupported_fs",
            DriveStatus::NoMedia => "no_media",
        }
    }
}

/// True for `None` or a filesystem Windows can mount natively.
pub fn is_readable_filesystem(fstype: Option<&str>) -> bool {
    match fstype {
        None => true,
        Some(name) => matches!(name, "NTFS" | "FAT32" | "FAT" | "exFAT" | "ReFS"),
    }
}

/// Decision table for one drive from its probed facts.
pub fn classify_from_parts(
    exists: Result<bool, ()>,
    readable: bool,
    bitlocker_locked: bool,
    fstype: Option<&str>,
) -> (DriveStatus, String) {
    match exists {
        Err(()) => (
            DriveStatus::Unreadable,
            "PermissionError / inaccessible drive".to_string(),
        ),
        Ok(false) => (DriveStatus::Missing, "Drive letter not present".to_string()),
        Ok(true) => {
            if !readable {
                if bitlocker_locked {
                    return (DriveStatus::BitlockerLocked, "BitLocker locked".to_string());
                }
                return (
                    DriveStatus::Unreadable,
                    "Access denied (permissions / locked volume)".to_string(),
                );
            }
            if let Some(name) = fstype
                && !is_readable_filesystem(Some(name))
            {
                let label = if name.is_empty() { "unknown" } else { name };
                return (
                    DriveStatus::UnsupportedFs,
                    format!("Unsupported filesystem ({label})"),
                );
            }
            let message = match fstype {
                Some(name) if !name.is_empty() => name.to_string(),
                _ => "ok".to_string(),
            };
            (DriveStatus::Ok, message)
        }
    }
}

/// Classifies a real drive letter (`'C'`, `'D'`, ...).
pub fn classify_drive(letter: char) -> (DriveStatus, String) {
    let root = PathBuf::from(format!("{letter}:/"));
    let exists = match root.try_exists() {
        Ok(value) => Ok(value),
        Err(_) => Err(()),
    };
    match exists {
        Err(()) => classify_from_parts(Err(()), false, false, None),
        Ok(false) => classify_from_parts(Ok(false), false, false, None),
        Ok(true) => {
            if std::fs::read_dir(&root).is_err() {
                let locked = bitlocker_locked(letter);
                return classify_from_parts(Ok(true), false, locked, None);
            }
            let fstype = filesystem_type(&root);
            classify_from_parts(Ok(true), true, false, fstype.as_deref())
        }
    }
}

fn filesystem_type(mount: &Path) -> Option<String> {
    use sysinfo::Disks;

    let Ok(disks) = Disks::new_with_refreshed_list() else {
        return None;
    };
    let target = mount
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_uppercase();
    for disk in disks.iter() {
        let point = disk.mount_point().to_string_lossy();
        let normalized = point.trim_end_matches(['\\', '/']).to_uppercase();
        if normalized == target {
            return Some(disk.file_system().to_string_lossy().into_owned());
        }
    }
    None
}

/// Best-effort BitLocker lock check via `manage-bde -status <letter>:`.
#[cfg(windows)]
pub fn bitlocker_locked(letter: char) -> bool {
    let mut command = std::process::Command::new("manage-bde");
    command.args(["-status", &format!("{}:", letter.to_ascii_uppercase())]);
    crate::process_runner::hide_console_window(&mut command);
    let output = command.output();
    match output {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            text.contains("Lock Status") && text.contains("Locked")
        }
        Err(_) => false,
    }
}

/// Best-effort BitLocker lock check via `manage-bde -status <letter>:`.
#[cfg(not(windows))]
pub fn bitlocker_locked(_letter: char) -> bool {
    false
}

/// Readable drive roots with supported filesystems (Windows only).
#[cfg(windows)]
pub fn iter_accessible_drives() -> Vec<PathBuf> {
    let mut drives = Vec::new();
    for letter in 'A'..='Z' {
        let (status, _) = classify_drive(letter);
        if status == DriveStatus::Ok {
            drives.push(PathBuf::from(format!("{letter}:/")));
        }
    }
    drives
}

/// Readable drive roots with supported filesystems (Windows only).
#[cfg(not(windows))]
pub fn iter_accessible_drives() -> Vec<PathBuf> {
    Vec::new()
}

/// Scans the given drive roots for Steam library folders containing
/// `steamapps`.
pub fn find_steam_libraries_in_drives(drives: &[PathBuf]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for drive in drives {
        for subdir in CANDIDATE_SUBDIRS {
            let candidate = drive.join(subdir);
            if candidate.join("steamapps").exists() && !found.contains(&candidate) {
                found.push(candidate);
            }
        }
    }
    found
}

/// Walks every accessible drive for Steam libraries.
pub fn find_steam_libraries_on_disk() -> Vec<PathBuf> {
    find_steam_libraries_in_drives(&iter_accessible_drives())
}
