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

//! Integration tests for the library scanner (port of
//! `sff/library_scanner.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use common::TempDir;
use sff_core::library_scanner::{LibraryScanner, ReportFormat};

fn write_acf(lib: &Path, app_id: u64, name: &str, installdir: &str, state_flags: &str) {
    let steamapps = lib.join("steamapps");
    fs::create_dir_all(&steamapps).unwrap();
    let body = format!(
        "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"installdir\"\t\t\"{installdir}\"\n\t\"StateFlags\"\t\t\"{state_flags}\"\n}}\n"
    );
    fs::write(steamapps.join(format!("appmanifest_{app_id}.acf")), body).unwrap();
}

struct Fixture {
    tmp: TempDir,
    steam: PathBuf,
    extra: PathBuf,
    backups: PathBuf,
}

fn fixture() -> Fixture {
    let tmp = TempDir::new("scanner");
    let steam = tmp.path().join("steam");
    let extra = tmp.path().join("library");
    let backups = tmp.path().join("backups");
    fs::create_dir_all(steam.join("config")).unwrap();
    fs::create_dir_all(&backups).unwrap();
    fs::write(
        steam.join("config").join("libraryfolders.vdf"),
        format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
            steam.display().to_string().replace('\\', "\\\\"),
            extra.display().to_string().replace('\\', "\\\\")
        ),
    )
    .unwrap();

    // Installed game in the main library.
    write_acf(&steam, 730, "CS2", "Counter-Strike Global Offensive", "4");
    fs::create_dir_all(
        steam
            .join("steamapps")
            .join("common")
            .join("Counter-Strike Global Offensive"),
    )
    .unwrap();
    fs::write(backups.join("730.lua"), "-- lua").unwrap();

    // Games in the extra library: one needing an update, one missing dir, one nameless.
    write_acf(&extra, 731, "Game Two", "GameTwo", "2");
    fs::create_dir_all(extra.join("steamapps").join("common").join("GameTwo")).unwrap();
    write_acf(&extra, 732, "Missing Dir", "Nope", "4");
    write_acf(&extra, 733, "", "Nameless", "4");
    fs::create_dir_all(extra.join("steamapps").join("common").join("Nameless")).unwrap();

    // Duplicate app id already seen in the main library.
    write_acf(
        &extra,
        730,
        "CS2 Duplicate",
        "Counter-Strike Global Offensive",
        "4",
    );
    fs::create_dir_all(
        extra
            .join("steamapps")
            .join("common")
            .join("Counter-Strike Global Offensive"),
    )
    .unwrap();

    Fixture {
        tmp,
        steam,
        extra,
        backups,
    }
}

#[test]
fn scan_finds_games_across_libraries_with_flags() {
    let fx = fixture();
    let scanner = LibraryScanner {
        steam_path: &fx.steam,
        lua_backup_path: &fx.backups,
        extra_libraries: &[],
    };
    let games = scanner.scan(&BTreeSet::new(), false);
    assert_eq!(games.len(), 2);
    assert_eq!(games[0].app_id, 730);
    assert_eq!(games[0].name, "CS2");
    assert_eq!(games[0].install_dir, "Counter-Strike Global Offensive");
    assert_eq!(games[0].library_path, fx.steam);
    assert!(!games[0].needs_manifest);
    assert!(games[0].has_lua_backup);
    assert!(!games[0].in_applist);
    assert!(games[0].has_acf);

    assert_eq!(games[1].app_id, 731);
    assert_eq!(games[1].library_path, fx.extra);
    assert!(games[1].needs_manifest);
    assert!(!games[1].has_lua_backup);
}

#[test]
fn scan_uses_extra_libraries_when_requested() {
    let fx = fixture();
    let extra_lib = fx.tmp.path().join("extra_disk_lib");
    write_acf(&extra_lib, 740, "Disk Game", "DiskGame", "4");
    fs::create_dir_all(extra_lib.join("steamapps").join("common").join("DiskGame")).unwrap();
    let extra_libs = vec![extra_lib.clone()];
    let scanner = LibraryScanner {
        steam_path: &fx.steam,
        lua_backup_path: &fx.backups,
        extra_libraries: &extra_libs,
    };
    let games = scanner.scan(&BTreeSet::new(), true);
    assert_eq!(games.len(), 3);
    assert!(
        games
            .iter()
            .any(|game| game.app_id == 740 && game.library_path == extra_lib)
    );

    // Without scanning extra libraries the disk-discovered library is ignored.
    let games = scanner.scan(&BTreeSet::new(), false);
    assert_eq!(games.len(), 2);
}

#[test]
fn orphaned_applist_ids_become_entries() {
    let fx = fixture();
    let scanner = LibraryScanner {
        steam_path: &fx.steam,
        lua_backup_path: &fx.backups,
        extra_libraries: &[],
    };
    let applist = BTreeSet::from([730u64, 999]);
    let games = scanner.scan(&applist, false);
    assert_eq!(games.len(), 3);
    let listed = games.iter().find(|game| game.app_id == 730).unwrap();
    assert!(listed.in_applist);
    let orphan = games.iter().find(|game| game.app_id == 999).unwrap();
    assert_eq!(orphan.name, "App ID 999 (No ACF)");
    assert_eq!(orphan.install_dir, "");
    assert_eq!(orphan.library_path, Path::new(""));
    assert!(orphan.needs_manifest);
    assert!(!orphan.has_acf);
    assert!(orphan.in_applist);
}

#[test]
fn report_json_counts_and_sections() {
    let fx = fixture();
    let scanner = LibraryScanner {
        steam_path: &fx.steam,
        lua_backup_path: &fx.backups,
        extra_libraries: &[],
    };
    let games = scanner.scan(&BTreeSet::from([999u64]), false);
    let report = scanner.report_json(&games);
    assert_eq!(report["total_games"], 3);
    assert_eq!(report["downloaded_games_count"], 2);
    assert_eq!(report["in_applist_count"], 1);
    assert_eq!(report["needs_manifest_count"], 2);
    assert_eq!(report["has_backup_count"], 1);
    assert_eq!(report["orphaned_ids_count"], 1);
    assert_eq!(report["games"].as_array().unwrap().len(), 3);
    assert_eq!(report["downloaded_games"].as_array().unwrap().len(), 2);
    assert_eq!(report["needs_manifest"].as_array().unwrap().len(), 2);
    assert_eq!(report["games"][0]["app_id"], 730);
    assert!(
        report["games"][0]["library_path"]
            .as_str()
            .unwrap()
            .contains("steam")
    );
}

#[test]
fn report_text_contains_expected_sections_and_sorting() {
    let fx = fixture();
    let scanner = LibraryScanner {
        steam_path: &fx.steam,
        lua_backup_path: &fx.backups,
        extra_libraries: &[],
    };
    let games = scanner.scan(&BTreeSet::new(), false);
    let text = scanner.report_text(&games);
    assert!(text.contains("SteaMidra Comprehensive Library Scan Report"));
    assert!(text.contains("Total games found: 2"));
    assert!(text.contains("Downloaded games (with files): 2"));
    assert!(text.contains("Games needing manifests: 1"));
    assert!(text.contains("Games with lua backups: 1"));
    assert!(text.contains("Downloaded Games:"));
    assert!(text.contains("[730] CS2"));
    assert!(text.contains("  Needs Manifest: No"));
    assert!(text.contains("Games Needing Manifest Updates:"));
    assert!(text.contains("[731] Game Two"));
    // Downloaded games are sorted by lower-cased name: CS2 before Game Two.
    let cs2_at = text.find("[730] CS2").unwrap();
    let two_at = text.find("[731] Game Two").unwrap();
    assert!(cs2_at < two_at);
}

#[test]
fn export_report_writes_json_and_text() {
    let fx = fixture();
    let scanner = LibraryScanner {
        steam_path: &fx.steam,
        lua_backup_path: &fx.backups,
        extra_libraries: &[],
    };
    let games = scanner.scan(&BTreeSet::new(), false);
    let json_path = fx.tmp.path().join("report.json");
    scanner
        .export_report(&games, &json_path, ReportFormat::Json)
        .unwrap();
    let parsed: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&json_path).unwrap()).unwrap();
    assert_eq!(parsed["total_games"], 2);

    let text_path = fx.tmp.path().join("report.txt");
    scanner
        .export_report(&games, &text_path, ReportFormat::Text)
        .unwrap();
    assert!(
        fs::read_to_string(&text_path)
            .unwrap()
            .contains("SteaMidra Comprehensive Library Scan Report")
    );
}
