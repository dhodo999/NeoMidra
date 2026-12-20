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

//! Tests for SLSsteam install guards (`sff/linux/install_guard.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;

use common::TempDir;
use sff_core::install_guard::{
    candidate_manifest_paths, filter_manifest_map_to_downloaded, manifest_is_downloaded,
    pin_manifest_ids, scan_broken_installs, warn_if_outdated,
};
use sff_core::yaml_config::{add_manifest_id, get_manifest_ids};

fn acf_empty_depots(appid: &str, installdir: &str, size: &str) -> String {
    format!(
        "\"AppState\"\n{{\n\t\"appid\"\t\"{appid}\"\n\t\"installdir\"\t\"{installdir}\"\n\t\"SizeOnDisk\"\t\"{size}\"\n\t\"InstalledDepots\"\n\t{{\n\t}}\n}}\n"
    )
}

fn acf_with_depots(appid: &str, depots: &[(&str, Option<&str>)]) -> String {
    let mut entries = String::new();
    for (depot, manifest) in depots {
        entries.push_str(&format!("\t\t\"{depot}\"\n\t\t{{\n"));
        if let Some(manifest) = manifest {
            entries.push_str(&format!("\t\t\t\"manifest\"\t\t\"{manifest}\"\n"));
        }
        entries.push_str("\t\t}\n");
    }
    format!(
        "\"AppState\"\n{{\n\t\"appid\"\t\"{appid}\"\n\t\"installdir\"\t\"Game\"\n\t\"InstalledDepots\"\n\t{{\n{entries}\t}}\n}}\n"
    )
}

#[test]
fn manifest_paths_and_download_detection() {
    let tmp = TempDir::new("ig-paths");
    let root = tmp.path();
    assert_eq!(
        candidate_manifest_paths(root, "100", "500"),
        vec![
            root.join("depotcache").join("100_500.manifest"),
            root.join("config")
                .join("depotcache")
                .join("100_500.manifest"),
        ]
    );
    assert!(!manifest_is_downloaded(root, "100", "500"));
    assert!(!manifest_is_downloaded(root, "100", ""));
    assert!(!manifest_is_downloaded(root, "100", "  "));
    assert!(!manifest_is_downloaded(root, "abc", "500"));
    fs::create_dir_all(root.join("config").join("depotcache")).unwrap();
    fs::write(
        root.join("config")
            .join("depotcache")
            .join("100_500.manifest"),
        b"m",
    )
    .unwrap();
    assert!(manifest_is_downloaded(root, " 100 ", " 500 "));
    fs::create_dir_all(root.join("depotcache")).unwrap();
    fs::write(root.join("depotcache").join("200_600.manifest"), b"m").unwrap();
    assert!(manifest_is_downloaded(root, "200", "600"));

    let map = BTreeMap::from([
        ("100".to_string(), "500".to_string()),
        ("200".to_string(), "600".to_string()),
        ("300".to_string(), "700".to_string()),
    ]);
    let kept = filter_manifest_map_to_downloaded(&map, root);
    assert_eq!(
        kept,
        BTreeMap::from([
            ("100".to_string(), "500".to_string()),
            ("200".to_string(), "600".to_string()),
        ])
    );
}

#[test]
fn pin_manifest_ids_writes_into_yaml_config() {
    let tmp = TempDir::new("ig-pin");
    let config = tmp.path().join("config.yaml");
    fs::write(&config, "ManifestIds:\nFakeOffline:\n").unwrap();
    let map = BTreeMap::from([
        ("100".to_string(), "500".to_string()),
        ("200".to_string(), "600".to_string()),
    ]);
    assert_eq!(pin_manifest_ids(Some(&config), &map), 2);
    let ids = get_manifest_ids(&config);
    assert_eq!(ids.get("100").map(String::as_str), Some("500"));
    assert_eq!(ids.get("200").map(String::as_str), Some("600"));
    assert_eq!(pin_manifest_ids(Some(&config), &map), 0);
    assert_eq!(pin_manifest_ids(None, &map), 0);
    assert_eq!(pin_manifest_ids(Some(&config), &BTreeMap::new()), 0);
    // A non-existent config cannot be pinned.
    assert!(!add_manifest_id(&tmp.path().join("missing.yaml"), "1", "2"));
    assert_eq!(
        pin_manifest_ids(Some(&tmp.path().join("missing.yaml")), &map),
        0
    );
}

#[test]
fn outdated_build_warning_matches_message() {
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    assert!(warn_if_outdated("100", "200", &print_fn));
    assert_eq!(
        prints.borrow().as_slice(),
        [
            "Downloaded build is older than the current Steam build (100 < 200). Steam will offer an Update — decline it and re-download through SteaMidra instead, or Steam will delete the game files."
        ]
    );
    prints.borrow_mut().clear();
    assert!(!warn_if_outdated("200", "100", &print_fn));
    assert!(!warn_if_outdated("200", "200", &print_fn));
    assert!(!warn_if_outdated("", "200", &print_fn));
    assert!(!warn_if_outdated("100", "", &print_fn));
    assert!(!warn_if_outdated("  ", "200", &print_fn));
    assert!(!warn_if_outdated("abc", "200", &print_fn));
    assert!(!warn_if_outdated("100", "xyz", &print_fn));
    assert!(!warn_if_outdated("0", "200", &print_fn));
    assert!(!warn_if_outdated("100", "0", &print_fn));
    assert!(prints.borrow().is_empty());
    assert!(warn_if_outdated(" 10 ", " 20 ", &print_fn));
    assert_eq!(prints.borrow().len(), 1);
}

#[test]
fn scan_broken_installs_flags_missing_manifests_and_empty_depots() {
    let tmp = TempDir::new("ig-scan");
    let root = tmp.path().join("steam");
    let steamapps = root.join("steamapps");
    fs::create_dir_all(steamapps.join("common").join("CS2")).unwrap();
    fs::write(steamapps.join("common").join("CS2").join("game.exe"), b"x").unwrap();

    // Empty depots but game files exist -> broken.
    fs::write(
        steamapps.join("appmanifest_730.acf"),
        acf_empty_depots("730", "CS2", "0"),
    )
    .unwrap();
    // Empty depots, no folder, but SizeOnDisk > 0 -> broken.
    fs::write(
        steamapps.join("appmanifest_740.acf"),
        acf_empty_depots("740", "Missing", "123"),
    )
    .unwrap();
    // Empty depots, no folder, SizeOnDisk 0 or non-numeric -> clean.
    fs::write(
        steamapps.join("appmanifest_750.acf"),
        acf_empty_depots("750", "Missing", "0"),
    )
    .unwrap();
    fs::write(
        steamapps.join("appmanifest_751.acf"),
        acf_empty_depots("751", "Missing", "abc"),
    )
    .unwrap();
    // Depots with manifests on disk -> clean.
    fs::create_dir_all(root.join("depotcache")).unwrap();
    fs::write(root.join("depotcache").join("100_500.manifest"), b"m").unwrap();
    fs::write(
        steamapps.join("appmanifest_760.acf"),
        acf_with_depots("760", &[("100", Some("500"))]),
    )
    .unwrap();
    // Missing manifest and missing manifest key -> both broken.
    fs::write(
        steamapps.join("appmanifest_770.acf"),
        acf_with_depots("770", &[("101", Some("600")), ("102", None)]),
    )
    .unwrap();
    // Malformed ACF is skipped; unrelated files ignored.
    fs::write(steamapps.join("appmanifest_780.acf"), "not vdf").unwrap();
    fs::write(steamapps.join("random.txt"), "x").unwrap();

    let broken = scan_broken_installs(&root);
    let summary: Vec<(String, Vec<String>)> = broken
        .iter()
        .map(|entry| (entry.appid.clone(), entry.problems.clone()))
        .collect();
    assert_eq!(
        summary,
        vec![
            (
                "730".to_string(),
                vec!["ACF lists no depots but game files exist".to_string()]
            ),
            (
                "740".to_string(),
                vec!["ACF lists no depots but game files exist".to_string()]
            ),
            (
                "770".to_string(),
                vec![
                    "depot 101 manifest 600 missing".to_string(),
                    "depot 102 manifest ? missing".to_string(),
                ]
            ),
        ]
    );

    // A second library folder is scanned too.
    let second = tmp.path().join("second");
    let second_steamapps = second.join("steamapps");
    fs::create_dir_all(&second_steamapps).unwrap();
    fs::write(
        second_steamapps.join("appmanifest_800.acf"),
        acf_empty_depots("800", "Missing", "50"),
    )
    .unwrap();
    let libraries = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
        root.to_string_lossy().replace('\\', "/"),
        second.to_string_lossy().replace('\\', "/"),
    );
    fs::create_dir_all(root.join("config")).unwrap();
    fs::write(root.join("config").join("libraryfolders.vdf"), libraries).unwrap();
    let broken = scan_broken_installs(&root);
    let ids: Vec<&str> = broken.iter().map(|entry| entry.appid.as_str()).collect();
    assert_eq!(ids, vec!["730", "740", "770", "800"]);

    // Missing/None steam path returns empty.
    assert!(scan_broken_installs(&tmp.path().join("missing")).is_empty());
}
