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

//! Tests for `sff/cloud/cloud_save_paths.py`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::Path;

use sff_core::cloud_save_paths::{
    ManifestIndex, get_install_dir_candidates, get_save_paths, matches_when, parse_game_block,
    resolve_placeholder,
};

const SAMPLE: &str = r#"WW---
"Game One":
  files:
    "<home>/.local/share/Game/save.dat":
      tags:
        - save
      when:
        - os: linux
          store: steam
    "<home>/.config/Game":
      tags:
        - config
        - extra
    "<winDocuments>/Game":
      tags: [save]
      when:
        os: windows
        store: steam
    "<base>/local.sav":
      tags:
        - save
  installDir:
    "Game One": {}
    GameOneAlt: {}
  steam:
    id: 100
"Game Two":
  files:
    "<xdgConfig>/Two":
      tags:
        - save
      when:
        - os: linux
          store: steam
  steam:
    id: 200
"Game \"Three\"":
  steam:
    id:
      300
"#;

#[test]
fn index_and_game_block_lookup() {
    let index = ManifestIndex::from_text(SAMPLE);
    let block = index.game_block(100).unwrap();
    assert!(block.contains("\"Game One\""));
    assert!(index.game_block(200).unwrap().contains("\"Game Two\""));
    assert!(index.game_block(999).is_none());
    let block2 = index.game_block(200).unwrap();
    assert!(!block2.contains("Game One"));

    let parsed200 = parse_game_block(&block2);
    assert_eq!(parsed200.install_dirs, Vec::<String>::new());
    assert_eq!(parsed200.files.len(), 1);
    assert_eq!(parsed200.files[0].path_template, "<xdgConfig>/Two");
}

#[test]
fn parses_files_tags_when_and_install_dirs() {
    let index = ManifestIndex::from_text(SAMPLE);
    let block = index.game_block(100).unwrap();
    let parsed = parse_game_block(&block);
    assert_eq!(parsed.files.len(), 4);
    assert_eq!(
        parsed.files[0].path_template,
        "<home>/.local/share/Game/save.dat"
    );
    assert_eq!(parsed.files[0].tags, vec!["save".to_string()]);
    assert_eq!(parsed.files[0].when.len(), 1);
    assert_eq!(
        parsed.files[0].when[0].get("os").map(String::as_str),
        Some("linux")
    );
    assert_eq!(
        parsed.files[0].when[0].get("store").map(String::as_str),
        Some("steam")
    );
    assert_eq!(
        parsed.files[1].tags,
        vec!["config".to_string(), "extra".to_string()]
    );
    assert!(parsed.files[1].when.is_empty());
    assert_eq!(parsed.files[2].tags, vec!["save".to_string()]);
    assert_eq!(
        parsed.files[2].when[0].get("os").map(String::as_str),
        Some("windows")
    );
    assert_eq!(
        parsed.files[2].when[0].get("store").map(String::as_str),
        Some("steam")
    );
    assert_eq!(parsed.files[3].path_template, "<base>/local.sav");
    assert!(parsed.files[3].when.is_empty());
    assert_eq!(
        parsed.install_dirs,
        vec!["Game One".to_string(), "GameOneAlt".to_string()]
    );
}

#[test]
fn matches_when_follows_predecessor_rules() {
    let map = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect::<BTreeMap<String, String>>()
    };
    assert!(matches_when(&[], false));
    assert!(matches_when(&[], true));
    assert!(matches_when(&[map(&[("os", "windows")])], true));
    assert!(!matches_when(&[map(&[("os", "windows")])], false));
    assert!(!matches_when(&[map(&[("os", "linux")])], true));
    assert!(matches_when(&[map(&[("os", "Linux")])], false));
    assert!(matches_when(&[map(&[("store", "steam")])], true));
    assert!(!matches_when(&[map(&[("store", "gog")])], true));
    assert!(!matches_when(
        &[
            map(&[("os", "windows"), ("store", "steam")]),
            map(&[("os", "linux"), ("store", "steam")]),
        ],
        false
    ));
    assert!(matches_when(
        &[map(&[("os", "linux"), ("store", "steam")])],
        false
    ));
}

#[test]
fn placeholder_resolution_and_save_path_filtering() {
    let env = |name: &str| -> Option<String> {
        match name {
            "APPDATA" => Some("/appdata".to_string()),
            "LOCALAPPDATA" => Some("/localappdata".to_string()),
            "PROGRAMDATA" => Some("/programdata".to_string()),
            "USERNAME" => Some("tester".to_string()),
            "USER" => Some("unixuser".to_string()),
            _ => None,
        }
    };
    let glob = |pattern: &str| -> Vec<String> {
        if pattern.contains('*') {
            vec![pattern.replace('*', "12345")]
        } else {
            Vec::new()
        }
    };
    let resolved = resolve_placeholder(
        "<base>/<root>/<home>/<xdgData>/<xdgConfig>/<storeUserId>/<storeGameId>/<osUserName>",
        "/games/MyGame",
        "/games",
        "/home/u",
        false,
        &env,
        &glob,
    );
    assert_eq!(
        resolved,
        vec![
            "/games/MyGame//games//home/u//home/u/.local/share//home/u/.config/12345/12345/tester"
                .to_string()
        ]
    );

    let windows = resolve_placeholder(
        "<winDocuments>|<winAppData>|<winLocalAppData>|<winLocalAppDataLow>|<winProgramData>",
        "C:/Games/MyGame",
        "C:/Games",
        "C:/Users/u",
        true,
        &env,
        &glob,
    );
    assert_eq!(
        windows,
        vec![
            "C:/Users/u/Documents|/appdata|/localappdata|/localappdata/../LocalLow|/programdata"
                .to_string()
        ]
    );

    let wildcard = resolve_placeholder(
        "<home>/saves/*/slot.dat",
        "/b",
        "/r",
        "/home/u",
        false,
        &env,
        &glob,
    );
    assert_eq!(wildcard, vec!["/home/u/saves/12345/slot.dat".to_string()]);
    let wildcard_miss = resolve_placeholder(
        "<home>/saves/*/slot.dat",
        "/b",
        "/r",
        "/home/u",
        false,
        &env,
        &|_| Vec::new(),
    );
    assert_eq!(wildcard_miss, vec!["/home/u/saves/*/slot.dat".to_string()]);

    let index = ManifestIndex::from_text(SAMPLE);
    let block100 = index.game_block(100).unwrap();
    let parsed100 = parse_game_block(&block100);
    let paths = get_save_paths(&parsed100, "/games/Game One", true, "/home/u", &env, &glob);
    assert_eq!(
        paths,
        vec![
            "/home/u/Documents/Game".to_string(),
            "/games/Game One/local.sav".to_string()
        ]
    );
    let paths_linux = get_save_paths(&parsed100, "/games/Game One", false, "/home/u", &env, &glob);
    assert_eq!(
        paths_linux,
        vec![
            "/home/u/.local/share/Game/save.dat".to_string(),
            "/games/Game One/local.sav".to_string()
        ]
    );
    assert_eq!(
        get_install_dir_candidates(&parsed100),
        vec!["Game One".to_string(), "GameOneAlt".to_string()]
    );
    let _ = Path::new("/tmp");
}
