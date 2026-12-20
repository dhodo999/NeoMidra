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

//! Integration tests for the Linux ACF writer (`sff/linux/acf_writer.py`)
//! and the ACF downgrade helpers from `download_bridge.py`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use common::TempDir;
use sff_core::vdf::Vdf;
use sff_core::writer::{
    AcfDepotInfo, LinuxAcfInput, create_acf, find_app_manifest_acf, sanitize_linux_name,
    sync_acf_downgrade,
};

fn manifests(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    items
        .iter()
        .map(|(depot, manifest)| (depot.to_string(), manifest.to_string()))
        .collect()
}

fn depots(items: &[(&str, Option<&str>, Option<&str>)]) -> BTreeMap<String, AcfDepotInfo> {
    items
        .iter()
        .map(|(depot, size, dlc)| {
            (
                depot.to_string(),
                AcfDepotInfo {
                    size: size.map(str::to_string),
                    dlcappid: dlc.map(str::to_string),
                },
            )
        })
        .collect()
}

#[test]
fn sanitize_linux_name_replaces_forbidden_characters() {
    assert_eq!(
        sanitize_linux_name("A:B/C\\D|E?F*G\"H<I>J"),
        "A_B_C_D_E_F_G_H_I_J"
    );
    assert_eq!(sanitize_linux_name("  Game Name  "), "Game Name");
    assert_eq!(sanitize_linux_name("??"), "__");
    assert_eq!(sanitize_linux_name("   "), "");
}

#[test]
fn create_acf_writes_depots_with_sizes_and_dlcappids() {
    let tmp = TempDir::new("acf-writer");
    let manifest_map = manifests(&[("731", "111"), ("732", "222")]);
    let depot_map = depots(&[
        ("731", Some("1234"), None),
        ("732", Some("bad"), Some("900")),
        ("733", Some("10"), None),
    ]);
    let selected = vec!["731".to_string(), "732".to_string(), "733".to_string()];
    let input = LinuxAcfInput {
        app_id: "730",
        game_name: "Test Game",
        installdir: Some("TestGame"),
        buildid: "5555",
        manifests: &manifest_map,
        depots: &depot_map,
        selected_depots: &selected,
        size_on_disk: 4096,
        last_owner: "76561198000000000",
        now_secs: 1_700_000_000,
    };
    let written = create_acf(tmp.path(), &input).unwrap().unwrap();
    assert_eq!(
        written,
        tmp.path().join("steamapps").join("appmanifest_730.acf")
    );
    let doc = Vdf::parse(&fs::read_to_string(&written).unwrap()).unwrap();
    assert_eq!(doc.enter_str(&["AppState", "appid"]), Some("730"));
    assert_eq!(doc.enter_str(&["AppState", "Universe"]), Some("1"));
    assert_eq!(doc.enter_str(&["AppState", "name"]), Some("Test Game"));
    assert_eq!(doc.enter_str(&["AppState", "installdir"]), Some("TestGame"));
    assert_eq!(
        doc.enter_str(&["AppState", "LastUpdated"]),
        Some("1700000000")
    );
    assert_eq!(doc.enter_str(&["AppState", "SizeOnDisk"]), Some("4096"));
    assert_eq!(
        doc.enter_str(&["AppState", "LastOwner"]),
        Some("76561198000000000")
    );
    assert_eq!(doc.enter_str(&["AppState", "buildid"]), Some("5555"));
    assert_eq!(doc.enter_str(&["AppState", "TargetBuildID"]), Some("5555"));
    assert_eq!(
        doc.enter_str(&["AppState", "UserConfig", "language"]),
        Some("english")
    );
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "731", "manifest"]),
        Some("111")
    );
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "731", "size"]),
        Some("1234")
    );
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "731", "dlcappid"]),
        None
    );
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "732", "size"]),
        Some("0")
    );
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "732", "dlcappid"]),
        Some("900")
    );
    assert!(
        doc.get_block("AppState")
            .unwrap()
            .get_block("InstalledDepots")
            .unwrap()
            .get_block("733")
            .is_none()
    );
}

#[test]
fn create_acf_derives_installdir_from_name_or_app_id() {
    let tmp = TempDir::new("acf-writer-name");
    let empty = BTreeMap::new();
    let depot_map = BTreeMap::new();
    let selected: Vec<String> = Vec::new();
    let input = LinuxAcfInput {
        app_id: "730",
        game_name: "A:B/C",
        installdir: None,
        buildid: "0",
        manifests: &empty,
        depots: &depot_map,
        selected_depots: &selected,
        size_on_disk: 0,
        last_owner: "0",
        now_secs: 1,
    };
    let written = create_acf(tmp.path(), &input).unwrap().unwrap();
    let doc = Vdf::parse(&fs::read_to_string(&written).unwrap()).unwrap();
    assert_eq!(doc.enter_str(&["AppState", "installdir"]), Some("A_B_C"));
    assert_eq!(doc.enter_str(&["AppState", "name"]), Some("A:B/C"));

    let input = LinuxAcfInput {
        game_name: "   ",
        ..input
    };
    let written = create_acf(tmp.path(), &input).unwrap().unwrap();
    let doc = Vdf::parse(&fs::read_to_string(&written).unwrap()).unwrap();
    assert_eq!(doc.enter_str(&["AppState", "installdir"]), Some("App_730"));

    let input = LinuxAcfInput {
        game_name: "",
        ..input
    };
    let written = create_acf(tmp.path(), &input).unwrap().unwrap();
    let doc = Vdf::parse(&fs::read_to_string(&written).unwrap()).unwrap();
    assert_eq!(doc.enter_str(&["AppState", "name"]), Some("App 730"));
}

#[test]
fn create_acf_fails_when_no_selected_depot_has_a_manifest() {
    let tmp = TempDir::new("acf-writer-fail");
    let empty = BTreeMap::new();
    let depot_map = BTreeMap::new();
    let selected = vec!["731".to_string()];
    let input = LinuxAcfInput {
        app_id: "730",
        game_name: "Test",
        installdir: None,
        buildid: "0",
        manifests: &empty,
        depots: &depot_map,
        selected_depots: &selected,
        size_on_disk: 0,
        last_owner: "0",
        now_secs: 1,
    };
    assert!(create_acf(tmp.path(), &input).unwrap().is_none());
    assert!(
        !tmp.path()
            .join("steamapps")
            .join("appmanifest_730.acf")
            .exists()
    );
}

#[test]
fn sync_acf_downgrade_updates_build_and_existing_depot_pins_only() {
    let tmp = TempDir::new("acf-downgrade");
    let acf = tmp.path().join("appmanifest_730.acf");
    fs::write(
        &acf,
        "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"buildid\"\t\t\"old\"\n\t\"TargetBuildID\"\t\t\"old\"\n\t\"InstalledDepots\"\n\t{\n\t\t\"731\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"old1\"\n\t\t\t\"size\"\t\t\"4096\"\n\t\t}\n\t\t\"732\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"old2\"\n\t\t\t\"size\"\t\t\"10\"\n\t\t}\n\t}\n}\n",
    )
    .unwrap();
    let pins = manifests(&[("731", "new1"), ("733", "new3")]);
    assert!(sync_acf_downgrade(&acf, "5555", &pins).unwrap());
    let doc = Vdf::parse(&fs::read_to_string(&acf).unwrap()).unwrap();
    assert_eq!(doc.enter_str(&["AppState", "buildid"]), Some("5555"));
    assert_eq!(doc.enter_str(&["AppState", "TargetBuildID"]), Some("5555"));
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "731", "manifest"]),
        Some("new1")
    );
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "731", "size"]),
        Some("4096")
    );
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "732", "manifest"]),
        Some("old2")
    );
    assert!(
        doc.get_block("AppState")
            .unwrap()
            .get_block("InstalledDepots")
            .unwrap()
            .get_block("733")
            .is_none()
    );

    assert!(!sync_acf_downgrade(&tmp.path().join("missing.acf"), "1", &pins).unwrap());
    let broken = tmp.path().join("broken.acf");
    fs::write(&broken, "not a vdf {{{").unwrap();
    assert!(!sync_acf_downgrade(&broken, "1", &pins).unwrap());
}

#[test]
fn find_app_manifest_acf_searches_libraries_then_steam_path() {
    let tmp = TempDir::new("acf-find");
    let steam = tmp.path().join("steam");
    let extra = tmp.path().join("library");
    fs::create_dir_all(steam.join("steamapps")).unwrap();
    fs::create_dir_all(steam.join("config")).unwrap();
    fs::create_dir_all(extra.join("steamapps")).unwrap();
    fs::write(
        steam.join("config").join("libraryfolders.vdf"),
        format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
            extra.display().to_string().replace('\\', "\\\\")
        ),
    )
    .unwrap();
    fs::write(extra.join("steamapps").join("appmanifest_731.acf"), "x").unwrap();
    fs::write(steam.join("steamapps").join("appmanifest_730.acf"), "x").unwrap();
    assert_eq!(
        find_app_manifest_acf(&steam, "731"),
        Some(extra.join("steamapps").join("appmanifest_731.acf"))
    );
    assert_eq!(
        find_app_manifest_acf(&steam, "730"),
        Some(steam.join("steamapps").join("appmanifest_730.acf"))
    );
    assert_eq!(find_app_manifest_acf(&steam, "999"), None);
    let _unused: Vec<PathBuf> = Vec::new();
}
