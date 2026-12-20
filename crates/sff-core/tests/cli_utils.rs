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

//! Tests for the CLI helpers (`sff/fzf.py`, `sff/keyboard_shortcuts.py`,
//! `sff/single_instance.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

use common::TempDir;
use sff_core::cli_utils::{
    CONNECT_TIMEOUT_MS, FzfPlatform, InstanceMessage, SERVER_NAME, build_choices_text,
    format_menu_with_shortcuts, is_number_key, map_keypress, map_wait_key, number_from_key,
    read_choices_file, resolve_fzf_binary, route_message,
};

#[test]
fn fzf_choices_and_binary_resolution() {
    let choices = vec!["730 - CS2".to_string(), "440 - TF2".to_string()];
    assert_eq!(build_choices_text(&choices), "730 - CS2\n440 - TF2");
    let tmp = TempDir::new("cli-fzf");
    let list_file = tmp.path().join("choices.txt");
    fs::write(&list_file, "alpha\nbeta\n").unwrap();
    assert_eq!(
        read_choices_file(&list_file),
        Some("alpha\nbeta\n".to_string())
    );
    assert_eq!(read_choices_file(&tmp.path().join("missing.txt")), None);

    let root = tmp.path().join("root");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let no_which = |_: &str| None;
    assert_eq!(
        resolve_fzf_binary(FzfPlatform::Linux, &root, &no_which, &log),
        None
    );
    assert_eq!(
        logs.borrow().as_slice(),
        &["You don't have fzf installed. Please install it and try this again.".to_string()]
    );
    let which = |name: &str| (name == "fzf").then(|| PathBuf::from("/usr/bin/fzf"));
    assert_eq!(
        resolve_fzf_binary(FzfPlatform::Linux, &root, &which, &log),
        Some(vec!["/usr/bin/fzf".to_string()])
    );

    logs.borrow_mut().clear();
    assert_eq!(
        resolve_fzf_binary(FzfPlatform::Windows, &root, &no_which, &log),
        None
    );
    let bundled = root.join("third_party").join("fzf").join("fzf.exe");
    assert_eq!(
        logs.borrow().as_slice(),
        &[format!(
            "fzf.exe not found at {}.\nPlease re-extract the release zip to ensure third_party/fzf/ is present,\nor enter the App ID directly instead of using game search.",
            bundled.display()
        )]
    );
    fs::create_dir_all(bundled.parent().unwrap()).unwrap();
    fs::write(&bundled, b"exe").unwrap();
    assert_eq!(
        resolve_fzf_binary(FzfPlatform::Windows, &root, &no_which, &log),
        Some(vec![bundled.display().to_string()])
    );
}

#[test]
fn keyboard_key_mapping_and_menu_formatting() {
    assert_eq!(map_keypress(b"\x1b"), Some("ESC".to_string()));
    assert_eq!(map_keypress(b"\x03"), Some("CTRL_C".to_string()));
    assert_eq!(map_keypress(b"5"), Some("5".to_string()));
    assert_eq!(map_keypress(b"0"), Some("0".to_string()));
    assert_eq!(map_keypress(b"a"), Some("a".to_string()));
    assert_eq!(map_keypress(b"\xff"), Some(String::new()));
    assert_eq!(map_wait_key(b"\r"), Some("ENTER".to_string()));
    assert_eq!(map_wait_key(b"\x1b"), Some("ESC".to_string()));
    assert!(is_number_key("9"));
    assert!(!is_number_key("0"));
    assert!(!is_number_key("10"));
    assert_eq!(number_from_key("7"), Some(7));
    assert_eq!(number_from_key("x"), None);

    let items: Vec<String> = ["one", "two", "three"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        format_menu_with_shortcuts(&items, 1),
        "[1] one\n[2] two\n[3] three"
    );
    let many: Vec<String> = (1..=11).map(|i| i.to_string()).collect();
    let text = format_menu_with_shortcuts(&many, 1);
    assert_eq!(text.lines().next().unwrap(), "[1] 1");
    assert!(text.contains("\n[9] 9\n    10\n    11"));
    assert_eq!(
        format_menu_with_shortcuts(&items, 8),
        "[8] one\n[9] two\n    three"
    );
}

#[test]
fn single_instance_message_routing() {
    assert_eq!(SERVER_NAME, "SteaMidra-v1");
    assert_eq!(CONNECT_TIMEOUT_MS, 1000);
    assert_eq!(route_message("SHOW"), InstanceMessage::Show);
    assert_eq!(route_message("  SHOW \n"), InstanceMessage::Show);
    assert_eq!(
        route_message("FILE:C:/Games/My Game/game.exe"),
        InstanceMessage::File("C:/Games/My Game/game.exe".to_string())
    );
    assert_eq!(route_message("FILE:"), InstanceMessage::File(String::new()));
    assert_eq!(route_message("file:lower"), InstanceMessage::Show);
    assert_eq!(route_message("anything"), InstanceMessage::Show);
}
