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

//! Guards against Steam wiping SLSsteam-installed games, ported from
//! `sff/linux/install_guard.py`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::linux_steam_process::BrokenInstall;
use crate::vdf::{Value, Vdf};
use crate::yaml_config::add_manifest_id;

/// Candidate manifest paths under a Steam root.
pub fn candidate_manifest_paths(
    steam_path: &Path,
    depot_id: &str,
    manifest_gid: &str,
) -> Vec<PathBuf> {
    let filename = format!("{depot_id}_{manifest_gid}.manifest");
    vec![
        steam_path.join("depotcache").join(&filename),
        steam_path.join("config").join("depotcache").join(&filename),
    ]
}

/// True when the manifest file for a depot is present in depotcache.
pub fn manifest_is_downloaded(steam_path: &Path, depot_id: &str, manifest_gid: &str) -> bool {
    let gid = manifest_gid.trim();
    let depot = depot_id.trim();
    if gid.is_empty() || depot.is_empty() || !depot.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    candidate_manifest_paths(steam_path, depot, gid)
        .iter()
        .any(|path| path.exists())
}

/// Keeps only depots whose manifest files are actually on disk.
pub fn filter_manifest_map_to_downloaded(
    manifest_map: &BTreeMap<String, String>,
    steam_path: &Path,
) -> BTreeMap<String, String> {
    let mut kept = BTreeMap::new();
    for (depot_id, manifest_gid) in manifest_map {
        if manifest_is_downloaded(steam_path, depot_id, manifest_gid) {
            kept.insert(depot_id.clone(), manifest_gid.clone());
        }
    }
    kept
}

/// Pins downloaded manifest GIDs into the SLSsteam `ManifestIds` section.
pub fn pin_manifest_ids(
    sls_config_path: Option<&Path>,
    manifest_map: &BTreeMap<String, String>,
) -> usize {
    let Some(config_path) = sls_config_path else {
        return 0;
    };
    if manifest_map.is_empty() {
        return 0;
    }
    let mut pinned = 0usize;
    for (depot_id, manifest_gid) in manifest_map {
        if add_manifest_id(config_path, depot_id, manifest_gid) {
            pinned += 1;
        }
    }
    pinned
}

fn parse_buildid(value: &str) -> Option<i64> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Some(0);
    }
    trimmed.parse::<i64>().ok()
}

/// Warns when the downloaded build is older than the live branch build.
pub fn warn_if_outdated(
    installed_buildid: &str,
    live_buildid: &str,
    print_fn: &dyn Fn(&str),
) -> bool {
    let Some(installed) = parse_buildid(installed_buildid) else {
        return false;
    };
    let Some(live) = parse_buildid(live_buildid) else {
        return false;
    };
    if installed != 0 && live != 0 && installed < live {
        print_fn(&format!(
            "Downloaded build is older than the current Steam build ({installed} < {live}). Steam will offer an Update — decline it and re-download through SteaMidra instead, or Steam will delete the game files."
        ));
        return true;
    }
    false
}

fn size_is_positive(raw: &str) -> bool {
    let text = raw.trim();
    !text.is_empty()
        && text.bytes().all(|b| b.is_ascii_digit())
        && text.parse::<u128>().is_ok_and(|size| size > 0)
}

fn dir_has_any_file(dir: &Path) -> bool {
    dir.is_dir()
        && std::fs::read_dir(dir)
            .map(|mut entries| entries.next().is_some())
            .unwrap_or(false)
}

fn scan_acf(root: &Path, acf_path: &Path, broken: &mut Vec<BrokenInstall>) {
    let Some(stem) = acf_path.file_stem().and_then(|stem| stem.to_str()) else {
        return;
    };
    let Some((_, appid)) = stem.split_once('_') else {
        return;
    };
    let Ok(text) = std::fs::read_to_string(acf_path) else {
        return;
    };
    let Ok(doc) = Vdf::parse(&text) else {
        return;
    };
    let Some(state) = doc.get_block("AppState") else {
        return;
    };
    let installed = state.get_block("InstalledDepots");
    let installed_entries: &[(String, Value)] =
        installed.map(|block| block.entries()).unwrap_or(&[]);
    let mut problems: Vec<String> = Vec::new();
    if installed_entries.is_empty() {
        let installdir = state.get_str("installdir").unwrap_or("");
        let has_files = if installdir.is_empty() {
            false
        } else {
            acf_path
                .parent()
                .map(|steamapps| dir_has_any_file(&steamapps.join("common").join(installdir)))
                .unwrap_or(false)
        };
        let raw_size = state.get_str("SizeOnDisk").unwrap_or("0");
        let size = if raw_size.is_empty() { "0" } else { raw_size };
        if has_files || size_is_positive(size) {
            problems.push("ACF lists no depots but game files exist".to_string());
        }
    } else {
        for (depot_id, entry) in installed_entries {
            let gid = match entry {
                Value::Block(block) => block.get_str("manifest").unwrap_or(""),
                Value::Str(_) => "",
            };
            if !manifest_is_downloaded(root, depot_id, gid) {
                let shown = if gid.is_empty() { "?" } else { gid };
                problems.push(format!("depot {depot_id} manifest {shown} missing"));
            }
        }
    }
    if !problems.is_empty() {
        broken.push(BrokenInstall {
            appid: appid.to_string(),
            problems,
        });
    }
}

/// Finds installs Steam would wipe on Update using local checks only.
pub fn scan_broken_installs(steam_path: &Path) -> Vec<BrokenInstall> {
    let mut broken = Vec::new();
    if !steam_path.exists() {
        return broken;
    }
    let libs =
        crate::library::steam_libs(steam_path).unwrap_or_else(|_| vec![steam_path.to_path_buf()]);
    let libraries = if libs.is_empty() {
        vec![steam_path.to_path_buf()]
    } else {
        libs
    };
    for library in libraries {
        let steamapps = library.join("steamapps");
        if !steamapps.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&steamapps) else {
            continue;
        };
        let mut acf_paths: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("appmanifest_") && name.ends_with(".acf"))
            })
            .collect();
        acf_paths.sort();
        for acf_path in acf_paths {
            scan_acf(steam_path, &acf_path, &mut broken);
        }
    }
    broken
}
