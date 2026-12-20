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

//! Tests for `app_injector/lumacore.py`, `fzf.py`, `keyboard_shortcuts.py`
//! and the Lua backup helper.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use common::TempDir;
use sff_core::app_injector::{luma_add_ids, luma_get_local_ids, luma_stplug_in};
use sff_core::fzf::{FzfOs, build_choices_text, resolve_fzf_binary, run_fzf_with};
use sff_core::keyboard_shortcuts::{
    check_keypress_byte, format_menu_with_shortcuts, get_number_from_key, is_number_key,
    wait_key_byte,
};
use sff_core::lua_manager::backup_lua_file;

fn touch(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn lumacore_manager_lists_and_adds_lua_stubs() {
    let dir = TempDir::new("luma_mgr");
    let steam = dir.path();
    assert_eq!(
        luma_stplug_in(steam),
        steam.join("config").join("stplug-in")
    );
    assert_eq!(luma_get_local_ids(steam), BTreeSet::new());

    assert_eq!(luma_add_ids(steam, &[730, 440]), 2);
    let folder = luma_stplug_in(steam);
    assert_eq!(
        fs::read_to_string(folder.join("730.lua")).unwrap(),
        "addappid(730)\n"
    );
    assert_eq!(
        fs::read_to_string(folder.join("440.lua")).unwrap(),
        "addappid(440)\n"
    );
    assert_eq!(luma_add_ids(steam, &[730, 100]), 1);
    assert_eq!(
        luma_get_local_ids(steam),
        [440, 730, 100].into_iter().collect()
    );

    touch(&folder.join("notes.txt"), b"x");
    touch(&folder.join("abc.lua"), b"x");
    touch(&folder.join("730").join("nested.lua"), b"x");
    assert_eq!(
        luma_get_local_ids(steam),
        [440, 730, 100].into_iter().collect()
    );
}

#[test]
fn fzf_choices_and_binary_resolution() {
    assert_eq!(
        build_choices_text(&["one".to_string(), "two".to_string()]),
        "one\ntwo"
    );
    let dir = TempDir::new("fzf");
    let root = dir.path();
    assert_eq!(
        resolve_fzf_binary(FzfOs::Linux, root, &|name| {
            (name == "fzf").then(|| "/usr/bin/fzf".to_string())
        }),
        Some(vec!["/usr/bin/fzf".to_string()])
    );
    assert_eq!(resolve_fzf_binary(FzfOs::Linux, root, &|_| None), None);
    assert_eq!(resolve_fzf_binary(FzfOs::Windows, root, &|_| None), None);
    let bundled = root.join("third_party").join("fzf").join("fzf.exe");
    touch(&bundled, b"exe");
    assert_eq!(
        resolve_fzf_binary(FzfOs::Windows, root, &|_| None),
        Some(vec![bundled.display().to_string()])
    );
    assert_eq!(resolve_fzf_binary(FzfOs::Other, root, &|_| None), None);

    let choices = vec!["A".to_string(), "B".to_string()];
    let received = RefCell::new(String::new());
    let run = |argv: &[String], stdin: &str| -> Result<String, String> {
        assert_eq!(argv, vec!["fzf".to_string()]);
        *received.borrow_mut() = stdin.to_string();
        Ok("B\n\n".to_string())
    };
    assert_eq!(
        run_fzf_with(
            &choices,
            FzfOs::Linux,
            root,
            &|_| Some("fzf".to_string()),
            &run
        ),
        Some("B".to_string())
    );
    assert_eq!(*received.borrow(), "A\nB");
    let fail_run =
        |_: &[String], _: &str| -> Result<String, String> { Err("spawn fail".to_string()) };
    assert_eq!(
        run_fzf_with(&choices, FzfOs::Other, root, &|_| None, &fail_run),
        None
    );
}

#[test]
fn keyboard_shortcuts_format_and_key_mapping() {
    assert_eq!(
        format_menu_with_shortcuts(&["alpha", "beta"], 1),
        "[1] alpha\n[2] beta"
    );
    assert_eq!(
        format_menu_with_shortcuts(&["a", "b", "c"], 8),
        "[8] a\n[9] b\n    c"
    );
    assert!(is_number_key("9"));
    assert!(!is_number_key("0"));
    assert!(!is_number_key("ESC"));
    assert_eq!(get_number_from_key("4"), Some(4));
    assert_eq!(get_number_from_key("x"), None);
    assert_eq!(check_keypress_byte(0x1b), Some("ESC".to_string()));
    assert_eq!(check_keypress_byte(0x03), Some("CTRL_C".to_string()));
    assert_eq!(check_keypress_byte(b'7'), Some("7".to_string()));
    assert_eq!(check_keypress_byte(b'\r'), Some("\r".to_string()));
    assert_eq!(wait_key_byte(0x1b), "ESC");
    assert_eq!(wait_key_byte(0x03), "CTRL_C");
    assert_eq!(wait_key_byte(b'\r'), "ENTER");
    assert_eq!(wait_key_byte(b'q'), "q");
}

#[test]
fn lua_backup_copies_or_writes_zip_contents() {
    let dir = TempDir::new("lua_backup");
    let saved = dir.path().join("saved_lua");
    let zip_path = dir.path().join("download.zip");
    touch(&zip_path, b"PK");
    assert!(backup_lua_file(&saved, "730", &zip_path, "addappid(730)\n"));
    assert_eq!(
        fs::read_to_string(saved.join("730.lua")).unwrap(),
        "addappid(730)\n"
    );

    let lua_path = dir.path().join("440.lua");
    touch(&lua_path, b"addappid(440)\n");
    assert!(backup_lua_file(&saved, "440", &lua_path, "ignored"));
    assert_eq!(
        fs::read_to_string(saved.join("440.lua")).unwrap(),
        "addappid(440)\n"
    );
    assert!(backup_lua_file(
        &saved,
        "440",
        &saved.join("440.lua"),
        "ignored"
    ));
    assert!(!backup_lua_file(
        &saved,
        "999",
        &dir.path().join("missing.lua"),
        "ignored"
    ));
}
