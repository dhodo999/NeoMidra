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

//! GitHub release downloader for DLC unlocker DLLs.
//!
//! Port of `sff/dlc_unlockers/downloader.py`: local bundled resources win,
//! then cached version directories, then the latest GitHub release ZIP is
//! fetched, extracted and searched for the expected DLLs. The HTTP call goes
//! through [`HttpClient`] so tests stay offline; retry delay is a parameter so
//! tests can pass zero.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::archive::safe_extract_zip;
use crate::dlc_unlockers::UnlockerType;
use crate::http::{HttpClient, HttpRequest};

/// GitHub API URL for the latest release of `unlocker`, if it has one.
pub fn release_url(unlocker: UnlockerType) -> Option<&'static str> {
    match unlocker {
        UnlockerType::SmokeApi => {
            Some("https://api.github.com/repos/acidicoala/SmokeAPI/releases/latest")
        }
        UnlockerType::CreamApi => {
            Some("https://api.github.com/repos/acidicoala/CreamAPI/releases/latest")
        }
        UnlockerType::UplayR1 => {
            Some("https://api.github.com/repos/acidicoala/UplayR1Unlocker/releases/latest")
        }
        UnlockerType::UplayR2 => {
            Some("https://api.github.com/repos/acidicoala/UplayR2Unlocker/releases/latest")
        }
        UnlockerType::GreenLuma => None,
    }
}

fn expected_dlls(unlocker: UnlockerType) -> &'static [&'static str] {
    match unlocker {
        UnlockerType::SmokeApi => &["smoke_api32.dll", "smoke_api64.dll"],
        UnlockerType::CreamApi => &["steam_api.dll", "steam_api64.dll"],
        UnlockerType::UplayR1 => &[
            "UplayR1Unlocker.dll",
            "UplayR1Unlocker32.dll",
            "UplayR1Unlocker64.dll",
        ],
        UnlockerType::UplayR2 => &[
            "UplayR2Unlocker.dll",
            "UplayR2Unlocker32.dll",
            "UplayR2Unlocker64.dll",
        ],
        UnlockerType::GreenLuma => &[],
    }
}

fn resource_name(unlocker: UnlockerType) -> Option<&'static str> {
    match unlocker {
        UnlockerType::SmokeApi => Some("SmokeAPI"),
        UnlockerType::CreamApi => Some("CreamAPI"),
        UnlockerType::UplayR1 => Some("UplayR1"),
        UnlockerType::UplayR2 => Some("UplayR2"),
        UnlockerType::GreenLuma => None,
    }
}

fn dll_names(unlocker: UnlockerType, architecture: &str) -> &'static [&'static str] {
    match (unlocker, architecture) {
        (UnlockerType::SmokeApi, "32") => &["steam_api.dll", "smoke_api32.dll"],
        (UnlockerType::SmokeApi, "64") => &["steam_api64.dll", "smoke_api64.dll"],
        (UnlockerType::CreamApi, "32") => &["steam_api.dll"],
        (UnlockerType::CreamApi, "64") => &["steam_api64.dll"],
        (UnlockerType::UplayR1, "32") => &["uplay_r1_loader.dll"],
        (UnlockerType::UplayR1, "64") => &["uplay_r1_loader64.dll"],
        (UnlockerType::UplayR2, "32") => &["upc_r2_loader.dll"],
        (UnlockerType::UplayR2, "64") => &["upc_r2_loader64.dll"],
        _ => &[],
    }
}

fn sorted_subdirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

/// Finds the directory holding the expected DLLs, checking `root_dir`, its
/// subdirectories and their subdirectories.
pub fn find_dll_directory(root_dir: &Path, unlocker: UnlockerType) -> Option<PathBuf> {
    let expected = expected_dlls(unlocker);
    if expected.is_empty() {
        return None;
    }
    let has_dll = |dir: &Path| expected.iter().any(|name| dir.join(name).exists());
    if root_dir.is_dir() && has_dll(root_dir) {
        return Some(root_dir.to_path_buf());
    }
    let level_one = sorted_subdirs(root_dir);
    for dir in &level_one {
        if has_dll(dir) {
            return Some(dir.clone());
        }
    }
    for dir in &level_one {
        for subdir in sorted_subdirs(dir) {
            if has_dll(&subdir) {
                return Some(subdir);
            }
        }
    }
    None
}

/// Newest cached version directory for `unlocker`, or `None` when empty.
pub fn cached_dll_dir(cache_dir: &Path, unlocker: UnlockerType) -> Option<PathBuf> {
    let unlocker_dir = cache_dir.join(unlocker.as_str());
    if !unlocker_dir.exists() {
        return None;
    }
    let mut versions = sorted_subdirs(&unlocker_dir);
    if versions.is_empty() {
        return None;
    }
    versions.sort_by_key(|path| {
        std::fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .ok()
    });
    let latest = versions.pop()?;
    Some(find_dll_directory(&latest, unlocker).unwrap_or(latest))
}

/// Bundled resource directory shipped with the app, if present.
pub fn local_resource_dir(local_root: &Path, unlocker: UnlockerType) -> Option<PathBuf> {
    let name = resource_name(unlocker)?;
    let dir = local_root
        .join("sff")
        .join("dlc_unlockers")
        .join("resources")
        .join(name);
    dir.is_dir().then_some(dir)
}

/// Finds the architecture DLL for `unlocker`, preferring the cache over
/// bundled resources.
pub fn get_dll(
    cache_dir: &Path,
    local_root: &Path,
    unlocker: UnlockerType,
    architecture: &str,
) -> Option<PathBuf> {
    let dir =
        cached_dll_dir(cache_dir, unlocker).or_else(|| local_resource_dir(local_root, unlocker))?;
    dll_names(unlocker, architecture)
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.exists())
}

/// Resolves the unlocker DLL directory: bundled resource, then cache, then the
/// latest GitHub release archive. `retry_delay` is waited between the three
/// release-info attempts.
pub fn download_latest(
    http: &dyn HttpClient,
    cache_dir: &Path,
    local_root: &Path,
    unlocker: UnlockerType,
    retry_delay: Duration,
) -> Option<PathBuf> {
    if let Some(local) = local_resource_dir(local_root, unlocker) {
        return Some(local);
    }
    if let Some(cached) = cached_dll_dir(cache_dir, unlocker) {
        return Some(cached);
    }
    let url = release_url(unlocker)?;
    let request = HttpRequest::get(url).timeout_ms(30_000);
    let mut release = None;
    for attempt in 0..3 {
        if let Ok(response) = http.send(&request)
            && let Some(json) = response.json()
        {
            release = Some(json);
            break;
        }
        if attempt < 2 && !retry_delay.is_zero() {
            std::thread::sleep(retry_delay);
        }
    }
    let release = release?;
    let assets = release.get("assets")?.as_array()?;
    let zip_asset = assets.iter().find(|asset| {
        asset
            .get("name")
            .and_then(|name| name.as_str())
            .is_some_and(|name| name.ends_with(".zip"))
    })?;
    let download_url = zip_asset.get("browser_download_url")?.as_str()?;
    let version = release
        .get("tag_name")
        .and_then(|tag| tag.as_str())
        .unwrap_or("latest");
    let cache_subdir = cache_dir.join(unlocker.as_str()).join(version);
    if std::fs::create_dir_all(&cache_subdir).is_err() {
        return None;
    }
    let response = http.send(&HttpRequest::get(download_url)).ok()?;
    if !response.is_success() {
        return None;
    }
    safe_extract_zip(&response.body, &cache_subdir).ok()?;
    Some(find_dll_directory(&cache_subdir, unlocker).unwrap_or(cache_subdir))
}
