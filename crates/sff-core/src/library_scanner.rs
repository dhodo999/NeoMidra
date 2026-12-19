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

//! Game library scanner.
//!
//! Port of `sff/library_scanner.py`: scans Steam libraries for installed
//! `appmanifest_*.acf` rows, detects missing install dirs, Lua backups and
//! update flags, turns synthetic AppList ids into orphaned entries and renders
//! the text/JSON reports. Differences: libraries keep their configured order
//! (deduplicated) instead of `list(set(...))`, ACF files are scanned in sorted
//! name order, and Windows on-disk library discovery is passed in via
//! `extra_libraries` (the disk probing lives in the platform tier).

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::acf::Acf;

/// One scanned game row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameInfo {
    /// App id.
    pub app_id: u64,
    /// Game name.
    pub name: String,
    /// `installdir` from the ACF.
    pub install_dir: String,
    /// Library containing the ACF (empty for orphaned ids).
    pub library_path: PathBuf,
    /// True when the ACF flags an update requirement.
    pub needs_manifest: bool,
    /// True when `<lua_backup_path>/<app_id>.lua` exists.
    pub has_lua_backup: bool,
    /// True when the id is listed in the injection AppList.
    pub in_applist: bool,
    /// True when an ACF backed the row.
    pub has_acf: bool,
}

/// Report output format for [`LibraryScanner::export_report`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportFormat {
    /// Pretty JSON.
    Json,
    /// Human-readable text.
    Text,
}

/// Scanner over the configured Steam libraries.
pub struct LibraryScanner<'a> {
    /// Steam root.
    pub steam_path: &'a Path,
    /// Folder holding saved `<app_id>.lua` backups.
    pub lua_backup_path: &'a Path,
    /// Extra libraries (from disk discovery) used when scanning all drives.
    pub extra_libraries: &'a [PathBuf],
}

impl LibraryScanner<'_> {
    /// Scans the libraries and appends synthetic rows for `applist_ids`
    /// without an ACF. When `scan_all` is true `extra_libraries` are appended
    /// after the configured ones.
    pub fn scan(&self, applist_ids: &BTreeSet<u64>, scan_all: bool) -> Vec<GameInfo> {
        let mut libraries = crate::library::steam_libs(self.steam_path).unwrap_or_default();
        if scan_all {
            for library in self.extra_libraries {
                if !libraries.contains(library) {
                    libraries.push(library.clone());
                }
            }
        }
        let mut seen_libraries: Vec<PathBuf> = Vec::new();
        let mut seen_app_ids: BTreeSet<u64> = BTreeSet::new();
        let mut games = Vec::new();
        for library in libraries {
            if seen_libraries.contains(&library) {
                continue;
            }
            seen_libraries.push(library.clone());
            games.extend(self.scan_library(&library, applist_ids, &mut seen_app_ids));
        }
        for app_id in applist_ids {
            if seen_app_ids.contains(app_id) {
                continue;
            }
            let has_lua_backup = self.lua_backup_path.join(format!("{app_id}.lua")).exists();
            games.push(GameInfo {
                app_id: *app_id,
                name: format!("App ID {app_id} (No ACF)"),
                install_dir: String::new(),
                library_path: PathBuf::new(),
                needs_manifest: true,
                has_lua_backup,
                in_applist: true,
                has_acf: false,
            });
        }
        games
    }

    /// Games that still need manifest files.
    pub fn filter_needs_manifest(games: &[GameInfo]) -> Vec<&GameInfo> {
        games.iter().filter(|game| game.needs_manifest).collect()
    }

    /// Games with an ACF and a non-empty install dir.
    pub fn filter_downloaded_only(games: &[GameInfo]) -> Vec<&GameInfo> {
        games
            .iter()
            .filter(|game| game.has_acf && !game.install_dir.is_empty())
            .collect()
    }

    /// Human-readable report.
    pub fn report_text(&self, games: &[GameInfo]) -> String {
        let needs_manifest = Self::filter_needs_manifest(games);
        let downloaded_only = Self::filter_downloaded_only(games);
        let mut report: Vec<String> = Vec::new();
        let bar = "=".repeat(80);
        report.push(bar.clone());
        report.push("SteaMidra Comprehensive Library Scan Report".to_string());
        report.push(bar.clone());
        report.push(format!("\nTotal games found: {}", games.len()));
        report.push(format!(
            "Downloaded games (with files): {}",
            downloaded_only.len()
        ));
        report.push(format!(
            "Games in Injection: {}",
            games.iter().filter(|game| game.in_applist).count()
        ));
        report.push(format!("Games needing manifests: {}", needs_manifest.len()));
        report.push(format!(
            "Games with lua backups: {}",
            games.iter().filter(|game| game.has_lua_backup).count()
        ));
        report.push(format!(
            "Orphaned Injection IDs (no ACF): {}",
            games.iter().filter(|game| !game.has_acf).count()
        ));
        if !downloaded_only.is_empty() {
            report.push(format!("\n{bar}"));
            report.push("Downloaded Games:".to_string());
            report.push(bar.clone());
            let mut sorted: Vec<&GameInfo> = downloaded_only;
            sorted.sort_by_key(|game| game.name.to_lowercase());
            for game in sorted {
                report.push(format!("\n[{}] {}", game.app_id, game.name));
                report.push(format!("  Library: {}", game.library_path.display()));
                report.push(format!("  In Injection: {}", yes_no(game.in_applist)));
                report.push(format!("  Has Lua Backup: {}", yes_no(game.has_lua_backup)));
                report.push(format!("  Needs Manifest: {}", yes_no(game.needs_manifest)));
            }
        }
        if !needs_manifest.is_empty() {
            report.push(format!("\n{bar}"));
            report.push("Games Needing Manifest Updates:".to_string());
            report.push(bar);
            for game in needs_manifest {
                report.push(format!("\n[{}] {}", game.app_id, game.name));
                if game.has_acf {
                    report.push(format!("  Library: {}", game.library_path.display()));
                }
                report.push(format!("  In Injection: {}", yes_no(game.in_applist)));
                report.push(format!("  Has Lua Backup: {}", yes_no(game.has_lua_backup)));
            }
        }
        report.join("\n")
    }

    /// JSON report matching the predecessor's keys.
    pub fn report_json(&self, games: &[GameInfo]) -> Value {
        let needs_manifest = Self::filter_needs_manifest(games);
        let downloaded_only = Self::filter_downloaded_only(games);
        let downloaded_json: Vec<Value> = downloaded_only
            .iter()
            .map(|game| {
                json!({
                    "app_id": game.app_id,
                    "name": game.name,
                    "library_path": game.library_path.display().to_string(),
                    "in_applist": game.in_applist,
                })
            })
            .collect();
        let needs_json: Vec<Value> = needs_manifest
            .iter()
            .map(|game| {
                json!({
                    "app_id": game.app_id,
                    "name": game.name,
                    "has_lua_backup": game.has_lua_backup,
                    "in_applist": game.in_applist,
                })
            })
            .collect();
        let games_json: Vec<Value> = games
            .iter()
            .map(|game| {
                json!({
                    "app_id": game.app_id,
                    "name": game.name,
                    "install_dir": game.install_dir,
                    "library_path": game.library_path.display().to_string(),
                    "needs_manifest": game.needs_manifest,
                    "has_lua_backup": game.has_lua_backup,
                    "in_applist": game.in_applist,
                    "has_acf": game.has_acf,
                })
            })
            .collect();
        json!({
            "total_games": games.len(),
            "downloaded_games_count": downloaded_only.len(),
            "in_applist_count": games.iter().filter(|game| game.in_applist).count(),
            "needs_manifest_count": needs_manifest.len(),
            "has_backup_count": games.iter().filter(|game| game.has_lua_backup).count(),
            "orphaned_ids_count": games.iter().filter(|game| !game.has_acf).count(),
            "games": games_json,
            "downloaded_games": downloaded_json,
            "needs_manifest": needs_json,
        })
    }

    /// Writes the report to `output_path`.
    pub fn export_report(
        &self,
        games: &[GameInfo],
        output_path: &Path,
        format: ReportFormat,
    ) -> io::Result<()> {
        match format {
            ReportFormat::Json => {
                let text = serde_json::to_string_pretty(&self.report_json(games))
                    .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
                std::fs::write(output_path, text)
            }
            ReportFormat::Text => std::fs::write(output_path, self.report_text(games)),
        }
    }

    fn scan_library(
        &self,
        library_path: &Path,
        applist_ids: &BTreeSet<u64>,
        seen_app_ids: &mut BTreeSet<u64>,
    ) -> Vec<GameInfo> {
        let steamapps = library_path.join("steamapps");
        if !steamapps.exists() {
            return Vec::new();
        }
        let Ok(entries) = std::fs::read_dir(&steamapps) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
            .filter(|name| name.starts_with("appmanifest_") && name.ends_with(".acf"))
            .collect();
        names.sort();
        let mut games = Vec::new();
        for name in names {
            let Ok(text) = std::fs::read_to_string(steamapps.join(&name)) else {
                continue;
            };
            let Ok(acf) = Acf::parse(&text) else {
                continue;
            };
            let Some(app_id) = acf.app_id() else {
                continue;
            };
            let Some(app_name) = acf.name().filter(|value| !value.is_empty()) else {
                continue;
            };
            if !seen_app_ids.insert(app_id) {
                continue;
            }
            let install_dir = acf.install_dir().to_string();
            let game_path = steamapps.join("common").join(&install_dir);
            if !game_path.exists() {
                continue;
            }
            let has_lua_backup = self.lua_backup_path.join(format!("{app_id}.lua")).exists();
            games.push(GameInfo {
                app_id,
                name: app_name.to_string(),
                install_dir,
                library_path: library_path.to_path_buf(),
                needs_manifest: acf.needs_update(),
                has_lua_backup,
                in_applist: applist_ids.contains(&app_id),
                has_acf: true,
            });
        }
        games
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "Yes" } else { "No" }
}
