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

//! Tests for drive classification and Steam library discovery on disk (port
//! of `sff/disk_utils.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use sff_core::disk_utils::{
    DriveStatus, classify_from_parts, find_steam_libraries_in_drives, is_readable_filesystem,
};

#[test]
fn readable_filesystems_match_the_predecessor_set() {
    assert!(is_readable_filesystem(None));
    for name in ["NTFS", "FAT32", "FAT", "exFAT", "ReFS"] {
        assert!(is_readable_filesystem(Some(name)), "{name}");
    }
    assert!(!is_readable_filesystem(Some("ext4")));
    assert!(!is_readable_filesystem(Some("btrfs")));
    assert!(!is_readable_filesystem(Some("ntfs")));
    assert!(!is_readable_filesystem(Some("")));
}

#[test]
fn classify_from_parts_covers_every_branch() {
    assert_eq!(
        classify_from_parts(Err(()), false, false, None),
        (
            DriveStatus::Unreadable,
            "PermissionError / inaccessible drive".to_string()
        )
    );
    assert_eq!(
        classify_from_parts(Ok(false), false, false, None),
        (DriveStatus::Missing, "Drive letter not present".to_string())
    );
    assert_eq!(
        classify_from_parts(Ok(true), false, true, None),
        (DriveStatus::BitlockerLocked, "BitLocker locked".to_string())
    );
    assert_eq!(
        classify_from_parts(Ok(true), false, false, None),
        (
            DriveStatus::Unreadable,
            "Access denied (permissions / locked volume)".to_string()
        )
    );
    assert_eq!(
        classify_from_parts(Ok(true), true, false, Some("ext4")),
        (
            DriveStatus::UnsupportedFs,
            "Unsupported filesystem (ext4)".to_string()
        )
    );
    assert_eq!(
        classify_from_parts(Ok(true), true, false, Some("")),
        (
            DriveStatus::UnsupportedFs,
            "Unsupported filesystem (unknown)".to_string()
        )
    );
    assert_eq!(
        classify_from_parts(Ok(true), true, false, Some("NTFS")),
        (DriveStatus::Ok, "NTFS".to_string())
    );
    assert_eq!(
        classify_from_parts(Ok(true), true, false, None),
        (DriveStatus::Ok, "ok".to_string())
    );
}

#[test]
fn find_steam_libraries_in_drives_discovers_in_candidate_order() {
    let tmp = TempDir::new("disk-libs");
    let drive = tmp.path().join("drive");
    fs::create_dir_all(drive.join("SteamLibrary").join("steamapps")).unwrap();
    fs::create_dir_all(drive.join("Steam")).unwrap();
    fs::create_dir_all(drive.join("Games").join("Steam").join("steamapps")).unwrap();
    let drives = vec![drive.clone()];
    let found = find_steam_libraries_in_drives(&drives);
    assert_eq!(
        found,
        vec![
            drive.join("SteamLibrary"),
            drive.join("Games").join("Steam")
        ]
    );

    // Repeating the drive does not duplicate entries.
    let twice = vec![drive.clone(), drive.clone()];
    assert_eq!(find_steam_libraries_in_drives(&twice), found);
    assert!(find_steam_libraries_in_drives(&[tmp.path().join("nothing")]).is_empty());
}

#[cfg(windows)]
#[test]
fn system_drive_classifies_as_ok() {
    let (status, message) = sff_core::disk_utils::classify_drive('C');
    assert_eq!(status, DriveStatus::Ok, "C: classified as {message}");
    assert!(!message.is_empty());
    let _ = sff_core::disk_utils::iter_accessible_drives();
}

#[cfg(not(windows))]
#[test]
fn non_windows_drives_are_empty() {
    assert!(sff_core::disk_utils::iter_accessible_drives().is_empty());
    assert!(sff_core::disk_utils::find_steam_libraries_on_disk().is_empty());
}

#[test]
fn disk_usage_reports_volume_totals_for_a_temp_path() {
    let tmp = TempDir::new("disk-usage");
    let usage = sff_core::disk_utils::disk_usage(tmp.path()).expect("usage for temp path");
    assert!(usage.total > 0);
    assert!(usage.free <= usage.total);
    assert_eq!(usage.used, usage.total.saturating_sub(usage.free));
}
