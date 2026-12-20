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

//! Integration tests for ACF/config.vdf writing (port of `sff/lua/writer.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use common::TempDir;
use sff_core::acf::Acf;
use sff_core::vdf::Vdf;
use sff_core::writer::{
    AcfWriteOptions, add_decryption_keys, ids_in_config, installdir_for, normalise_manifest_map,
    patch_acf_depot_manifests, patch_acf_error_state, patch_workshop_acf, remove_decryption_keys,
    write_acf, write_acf_direct,
};

fn unlock_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o644));
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn manifests(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    items
        .iter()
        .map(|(depot, manifest)| (depot.to_string(), manifest.to_string()))
        .collect()
}

fn options<'a>(
    app_id: &'a str,
    app_name: &'a str,
    map: &'a BTreeMap<String, String>,
) -> AcfWriteOptions<'a> {
    AcfWriteOptions {
        app_id,
        app_name,
        manifest_map: map,
        buildid: "16000000",
        size_on_disk: 4096,
        now_secs: 1_700_000_000,
    }
}

fn read_text(path: &std::path::Path) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn direct_write_builds_a_complete_steam_manifest() {
    let tmp = TempDir::new("acf-direct");
    let map = manifests(&[("731", "111"), ("732", "222")]);
    let opts = options("730", "Counter-Strike 2", &map);
    let path = write_acf_direct(tmp.path(), &opts, false).unwrap();

    assert_eq!(
        path,
        tmp.path().join("steamapps").join("appmanifest_730.acf")
    );
    let text = read_text(&path);
    assert!(text.contains("\"AppState\"\n{\n"));
    assert!(text.contains("\t\"appid\"\t\t\"730\"\n"));
    assert!(text.contains("\t\"Universe\"\t\t\"1\"\n"));
    assert!(text.contains("\t\"name\"\t\t\"Counter-Strike 2\"\n"));
    assert!(text.contains("\t\"StateFlags\"\t\t\"4\"\n"));
    assert!(text.contains("\t\"installdir\"\t\t\"Counter-Strike 2\"\n"));
    assert!(text.contains("\t\"LastUpdated\"\t\t\"1700000000\"\n"));
    assert!(text.contains("\t\"SizeOnDisk\"\t\t\"4096\"\n"));
    assert!(text.contains("\t\"buildid\"\t\t\"16000000\"\n"));
    assert!(text.contains("\t\"TargetBuildID\"\t\t\"16000000\"\n"));
    assert!(text.contains("\t\"DownloadType\"\t\t\"1\"\n"));
    assert!(text.contains("\t\"UserConfig\"\n\t{\n\t\t\"language\"\t\t\"english\"\n\t}\n"));
    assert!(text.contains("\t\"MountedConfig\"\n\t{\n\t\t\"language\"\t\t\"english\"\n\t}\n"));

    let acf = Acf::parse(&text).unwrap();
    assert_eq!(acf.app_id(), Some(730));
    assert_eq!(acf.name(), Some("Counter-Strike 2"));
    assert_eq!(acf.install_dir(), "Counter-Strike 2");
    assert_eq!(text.matches("\"731\"").count(), 1);
    assert!(text.contains("\t\t\t\"manifest\"\t\t\"111\"\n"));
    assert!(text.contains("\t\t\t\"size\"\t\t\"4096\"\n"));
    assert!(text.contains("\t\t\t\"manifest\"\t\t\"222\"\n"));
    assert!(text.contains("\t\t\t\"size\"\t\t\"0\"\n"));
}

#[test]
fn direct_write_honours_empty_depots_and_missing_manifests() {
    let tmp = TempDir::new("acf-empty-depots");
    let map = manifests(&[("731", "111")]);
    let opts = options("730", "Game", &map);
    let path = write_acf_direct(tmp.path(), &opts, true).unwrap();
    let doc = Vdf::parse(&read_text(&path)).unwrap();
    let installed = doc
        .get_block("AppState")
        .unwrap()
        .get_block("InstalledDepots")
        .unwrap();
    assert!(installed.entries().is_empty());

    let empty: BTreeMap<String, String> = BTreeMap::new();
    let opts = options("731", "Game", &empty);
    let path = write_acf_direct(tmp.path(), &opts, false).unwrap();
    let doc = Vdf::parse(&read_text(&path)).unwrap();
    assert!(doc.enter_str(&["AppState", "InstalledDepots"]).is_none());
    assert!(
        doc.get_block("AppState")
            .unwrap()
            .get_block("InstalledDepots")
            .is_some()
    );
}

#[test]
fn plain_write_omits_user_config_and_counts_downloaded_bytes() {
    let tmp = TempDir::new("acf-plain");
    let map = manifests(&[("731", "111")]);
    let opts = options("730", "Game", &map);
    let path = write_acf(tmp.path(), &opts).unwrap();
    let text = read_text(&path);
    assert!(!text.contains("UserConfig"));
    assert!(text.contains("\t\"BytesToDownload\"\t\t\"4096\"\n"));
    assert!(text.contains("\t\"BytesDownloaded\"\t\t\"4096\"\n"));
    assert!(text.contains("\t\"StateFlags\"\t\t\"4\"\n"));
}

#[test]
fn installdir_sanitizes_names_and_falls_back_to_the_app_id() {
    assert_eq!(
        installdir_for("Counter-Strike 2", "730"),
        "Counter-Strike 2"
    );
    assert_eq!(
        installdir_for("Game: Name/Midrag's", "730"),
        "Game NameMidrags"
    );
    assert_eq!(installdir_for("///", "730"), "730");
    assert_eq!(installdir_for("", "730"), "730");
}

#[test]
fn normalise_manifest_map_keeps_only_numeric_pairs() {
    let dirty = manifests(&[(" 731 ", " 111 "), ("abc", "222"), ("732", "x")]);
    let clean = normalise_manifest_map(&dirty);
    assert_eq!(clean, manifests(&[("731", "111")]));
}

#[test]
fn patch_error_state_clears_stale_flags_once() {
    let tmp = TempDir::new("acf-patch-error");
    let map = manifests(&[]);
    let opts = options("730", "Game", &map);
    let path = write_acf_direct(tmp.path(), &opts, false).unwrap();

    let mut doc = Vdf::parse(&read_text(&path)).unwrap();
    let app_state = doc.ensure_block("AppState");
    app_state.set_str("StateFlags", "20");
    app_state.set_str("UpdateResult", "5");
    app_state.set_str("BytesToDownload", "99");
    unlock_file(&path);
    fs::write(&path, doc.dump()).unwrap();

    assert!(patch_acf_error_state(&path).unwrap());
    let patched = Vdf::parse(&read_text(&path)).unwrap();
    assert_eq!(patched.enter_str(&["AppState", "StateFlags"]), Some("4"));
    assert_eq!(patched.enter_str(&["AppState", "UpdateResult"]), Some("0"));
    assert_eq!(
        patched.enter_str(&["AppState", "FullValidateAfterNextUpdate"]),
        Some("0")
    );
    assert_eq!(
        patched.enter_str(&["AppState", "BytesToDownload"]),
        Some("0")
    );

    let before = fs::read(&path).unwrap();
    assert!(!patch_acf_error_state(&path).unwrap());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn patch_error_state_ignores_non_numeric_state_flags_but_fills_missing_keys() {
    let tmp = TempDir::new("acf-patch-nonnum");
    let path = tmp.path().join("appmanifest_730.acf");
    fs::write(
        &path,
        "\"AppState\"\n{\n\t\"StateFlags\"\t\t\"nope\"\n\t\"UpdateResult\"\t\t\"0\"\n}\n",
    )
    .unwrap();
    assert!(patch_acf_error_state(&path).unwrap());
    let doc = Vdf::parse(&read_text(&path)).unwrap();
    assert_eq!(doc.enter_str(&["AppState", "StateFlags"]), Some("nope"));
    assert_eq!(
        doc.enter_str(&["AppState", "FullValidateAfterNextUpdate"]),
        Some("0")
    );
    assert!(!patch_acf_error_state(&path).unwrap());
}

#[test]
fn patch_workshop_acf_only_clears_when_nothing_is_installed() {
    let tmp = TempDir::new("acf-workshop");
    let workshop = tmp.path().join("steamapps").join("workshop");
    fs::create_dir_all(&workshop).unwrap();
    let acf = workshop.join("appworkshop_730.acf");

    assert!(!patch_workshop_acf(tmp.path(), "730").unwrap());

    fs::write(
        &acf,
        "\"AppWorkshop\"\n{\n\t\"NeedsDownload\"\t\t\"1\"\n\t\"NeedsUpdate\"\t\t\"1\"\n\t\"SizeOnDisk\"\t\t\"0\"\n\t\"WorkshopItemDetails\"\n\t{\n\t\t\"a\"\n\t\t{\n\t\t\t\"x\"\t\t\"y\"\n\t\t}\n\t}\n}\n",
    )
    .unwrap();
    assert!(patch_workshop_acf(tmp.path(), "730").unwrap());
    let doc = Vdf::parse(&read_text(&acf)).unwrap();
    assert_eq!(doc.enter_str(&["AppWorkshop", "NeedsDownload"]), Some("0"));
    assert_eq!(doc.enter_str(&["AppWorkshop", "NeedsUpdate"]), Some("0"));
    assert!(
        doc.get_block("AppWorkshop")
            .unwrap()
            .get_block("WorkshopItemDetails")
            .unwrap()
            .entries()
            .is_empty()
    );

    // Non-zero SizeOnDisk means content is installed: leave it alone.
    unlock_file(&acf);
    fs::write(
        &acf,
        "\"AppWorkshop\"\n{\n\t\"NeedsDownload\"\t\t\"1\"\n\t\"SizeOnDisk\"\t\t\"100\"\n}\n",
    )
    .unwrap();
    assert!(!patch_workshop_acf(tmp.path(), "730").unwrap());
    assert!(read_text(&acf).contains("\"NeedsDownload\"\t\t\"1\""));
}

#[test]
fn patch_depot_manifests_updates_existing_and_adds_new_depots() {
    let tmp = TempDir::new("acf-patch-depots");
    let path = tmp.path().join("appmanifest_730.acf");
    fs::write(
        &path,
        "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"StateFlags\"\t\t\"4\"\n\t\"UpdateResult\"\t\t\"2\"\n\t\"FullValidateAfterNextUpdate\"\t\t\"1\"\n\t\"InstalledDepots\"\n\t{\n\t\t\"731\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"old\"\n\t\t\t\"size\"\t\t\"4096\"\n\t\t}\n\t}\n}\n",
    )
    .unwrap();

    let empty: BTreeMap<String, String> = BTreeMap::new();
    assert!(!patch_acf_depot_manifests(&path, &empty).unwrap());

    let map = manifests(&[("731", "new"), ("732", "222")]);
    assert!(patch_acf_depot_manifests(&path, &map).unwrap());
    let doc = Vdf::parse(&read_text(&path)).unwrap();
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "731", "manifest"]),
        Some("new")
    );
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "731", "size"]),
        Some("4096")
    );
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "732", "manifest"]),
        Some("222")
    );
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "732", "size"]),
        Some("0")
    );
    assert_eq!(doc.enter_str(&["AppState", "UpdateResult"]), Some("0"));
    assert_eq!(
        doc.enter_str(&["AppState", "FullValidateAfterNextUpdate"]),
        Some("0")
    );
    assert_eq!(doc.enter_str(&["AppState", "StateFlags"]), Some("4"));
}

#[test]
fn config_vdf_adds_queries_and_removes_decryption_keys() {
    let tmp = TempDir::new("config-vdf");
    let config_dir = tmp.path().join("config");
    fs::create_dir_all(&config_dir).unwrap();
    let config = config_dir.join("config.vdf");
    fs::write(
        &config,
        "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"depots\"\n\t\t\t\t{\n\t\t\t\t\t\"700\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"DecryptionKey\"\t\t\"old\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n",
    )
    .unwrap();

    let added = add_decryption_keys(
        tmp.path(),
        &[
            ("731".to_string(), "keyA".to_string()),
            ("732".to_string(), String::new()),
            ("700".to_string(), "newkey".to_string()),
        ],
    )
    .unwrap();
    assert_eq!(added, 1);
    assert!(config_dir.join("config.vdf.backup").exists());
    let doc = Vdf::parse(&read_text(&config)).unwrap();
    assert_eq!(
        doc.enter_str(&[
            "InstallConfigStore",
            "Software",
            "Valve",
            "Steam",
            "depots",
            "731",
            "DecryptionKey"
        ]),
        Some("keyA")
    );
    assert_eq!(
        doc.enter_str(&[
            "InstallConfigStore",
            "Software",
            "Valve",
            "Steam",
            "depots",
            "700",
            "DecryptionKey"
        ]),
        Some("old")
    );

    let present = ids_in_config(tmp.path(), &["700".into(), "731".into(), "999".into()]).unwrap();
    assert_eq!(present.get("700"), Some(&true));
    assert_eq!(present.get("731"), Some(&true));
    assert_eq!(present.get("999"), Some(&false));

    let removed =
        remove_decryption_keys(tmp.path(), &["731".to_string(), "999".to_string()]).unwrap();
    assert_eq!(removed, 1);
    let present = ids_in_config(tmp.path(), &["731".into()]).unwrap();
    assert_eq!(present.get("731"), Some(&false));
    assert!(read_text(&config).contains("\"700\""));
}
