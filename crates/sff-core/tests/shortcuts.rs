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

//! Tests for Start Menu / desktop shortcut helpers (port of
//! `sff/game/start_menu.py` and the text half of
//! `sff/linux/desktop_shortcuts.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempDir;
use sff_core::shortcuts::{
    create_desktop_shortcut, create_start_menu_entry, desktop_entry_content, detect_linux_exec_cmd,
    safe_desktop_filename, safe_start_menu_filename, windows_shortcut_script,
};

#[test]
fn safe_filenames_match_the_predecessor_cases() {
    assert_eq!(
        safe_start_menu_filename("Katana ZERO: Day of the Dead //!!"),
        "Katana ZERO_ Day of the Dead __!!"
    );
    assert_eq!(safe_start_menu_filename("a\"b$c`d"), "a_b_c_d");
    assert_eq!(safe_start_menu_filename(""), "game");
    assert_eq!(safe_start_menu_filename("  "), "game");
    assert_eq!(safe_desktop_filename("a:b/c\\d"), "a_b_c_d");
    assert_eq!(safe_desktop_filename("a$b"), "a$b");
}

#[test]
fn linux_exec_command_chooses_flatpak_then_sls_then_steam() {
    let tmp = TempDir::new("shortcut-exec");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    assert_eq!(
        detect_linux_exec_cmd("730", &home),
        "steam steam://rungameid/730"
    );

    let sls = home.join(".local").join("share").join("SLSsteam");
    fs::create_dir_all(&sls).unwrap();
    fs::write(sls.join("SLSsteam.so"), b"x").unwrap();
    fs::write(sls.join("library-inject.so"), b"x").unwrap();
    let expected_audit = format!(
        "env LD_AUDIT=\"{}:{}\" steam steam://rungameid/730",
        sls.join("library-inject.so").display(),
        sls.join("SLSsteam.so").display()
    );
    assert_eq!(detect_linux_exec_cmd("730", &home), expected_audit);

    fs::create_dir_all(
        home.join(".var")
            .join("app")
            .join("com.valvesoftware.Steam"),
    )
    .unwrap();
    assert_eq!(
        detect_linux_exec_cmd("730", &home),
        "flatpak run com.valvesoftware.Steam steam://rungameid/730"
    );
}

#[test]
fn desktop_entry_content_and_creation() {
    let content = desktop_entry_content(
        "730",
        "Half-Life: 2",
        "steam steam://rungameid/730",
        "steam",
    );
    assert_eq!(
        content,
        "[Desktop Entry]\nName=Half-Life: 2\nComment=Play this game on Steam\n\
         Exec=steam steam://rungameid/730\nIcon=steam\nTerminal=false\n\
         Type=Application\nCategories=Game;\n"
    );

    let tmp = TempDir::new("shortcut-desktop");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let path = create_desktop_shortcut(&home, "730", "Half-Life: 2", "steam").unwrap();
    assert_eq!(
        path,
        home.join(".local")
            .join("share")
            .join("applications")
            .join("Half-Life_ 2.desktop")
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), content);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
    }
}

#[test]
fn windows_shortcut_script_layout() {
    let lnk = std::path::Path::new(r"C:\Start Menu\Games\Half-Life 2.lnk");
    let with_icon = windows_shortcut_script(lnk, "220", "Half-Life 2", r"C:\Steam\steam.exe,0");
    assert_eq!(
        with_icon,
        r#"$s=(New-Object -COM WScript.Shell).CreateShortcut("C:\Start Menu\Games\Half-Life 2.lnk");$s.TargetPath="explorer.exe";$s.Arguments="steam://rungameid/220";$s.Description="Launch Half-Life 2 through Steam";$s.IconLocation="C:\Steam\steam.exe,0";$s.Save()"#
    );
    let no_icon = windows_shortcut_script(lnk, "220", "Half-Life 2", "");
    assert!(!no_icon.contains("IconLocation"));
    assert!(no_icon.ends_with("$s.Save()"));
}

#[test]
fn create_start_menu_entry_rejects_invalid_app_id() {
    let err = create_start_menu_entry("abc", "Game", None).unwrap_err();
    assert_eq!(err, "Invalid app id: abc");
}
