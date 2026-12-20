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

//! Tests for the Linux tooling helpers (`sff/linux/permissions.py`,
//! `slscheevo.py`, `flat_file_repair.py`, `sff/quick_tools/steam_updates.py`,
//! `sff/downloads/dotnet_utils.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;

use common::TempDir;
use sff_core::linux_tools::{
    RepairSummary, block_updates, build_slscheevo_command, find_dotnet_with, is_elf_magic,
    needs_executable, probe_has_dotnet9, repair_flat_files, set_executable_permissions,
    slscheevo_save_dir, slscheevo_script, steam_cfg_state, unblock_updates, user_dotnet_path,
};

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn executable_detection_rules() {
    let tmp = TempDir::new("lt-perm");
    let game = tmp.path().join("game");
    write_file(&game.join("run.sh"), b"#!/bin/sh");
    write_file(&game.join("Game.X86_64"), b"x");
    write_file(&game.join("tool.bin"), b"x");
    write_file(&game.join("elf_noext"), &{
        let mut bytes = vec![0u8; 2048];
        bytes[..4].copy_from_slice(b"\x7fELF");
        bytes
    });
    write_file(&game.join("small_elf"), b"\x7fELF");
    write_file(&game.join("data.dat"), &{
        let mut bytes = vec![0u8; 2048];
        bytes[..4].copy_from_slice(b"\x7fELF");
        bytes
    });
    write_file(&game.join("readme"), b"plain text long enough");
    assert!(needs_executable(&game.join("run.sh")));
    assert!(needs_executable(&game.join("Game.X86_64")));
    assert!(needs_executable(&game.join("tool.bin")));
    assert!(needs_executable(&game.join("elf_noext")));
    assert!(!needs_executable(&game.join("small_elf")));
    assert!(!needs_executable(&game.join("data.dat")));
    assert!(!needs_executable(&game.join("readme")));
    assert!(is_elf_magic(b"\x7fELFrest"));
    assert!(!is_elf_magic(b"\x7fEL"));

    // On non-Unix hosts chmod is a no-op; on Unix the count is returned.
    let count = set_executable_permissions(&game, &|_| {});
    #[cfg(unix)]
    assert_eq!(count, 4);
    #[cfg(not(unix))]
    assert_eq!(count, 0);
}

#[test]
fn slscheevo_paths_and_command() {
    let tmp = TempDir::new("lt-sls");
    let root = tmp.path().join("root");
    assert_eq!(
        slscheevo_script(&root),
        root.join("third_party/linux/slscheevo/SLScheevo.py")
    );
    write_file(&sfs_scheevo_template(&root), b"template-bytes");
    let home = tmp.path().join("home");
    let save_dir = slscheevo_save_dir(&home, &root);
    assert_eq!(save_dir, home.join(".local/share/SteaMidra/SLScheevo"));
    assert_eq!(
        fs::read(save_dir.join("data/UserGameStats_TEMPLATE.bin")).unwrap(),
        b"template-bytes"
    );
    let cmd = build_slscheevo_command(
        "/py/python",
        Path::new("/root/SLScheevo.py"),
        &save_dir,
        &[730, 440],
    );
    assert_eq!(
        cmd,
        vec![
            "/py/python".to_string(),
            "/root/SLScheevo.py".to_string(),
            "--noclear".to_string(),
            "--save-dir".to_string(),
            save_dir.display().to_string(),
            "--silent".to_string(),
            "--max-tries".to_string(),
            "101".to_string(),
            "--appid".to_string(),
            "730,440".to_string(),
        ]
    );
    assert!(sff_core::linux_tools::slscheevo_success(0));
    assert!(sff_core::linux_tools::slscheevo_success(10));
    assert!(!sff_core::linux_tools::slscheevo_success(1));
}

fn sfs_scheevo_template(root: &Path) -> std::path::PathBuf {
    root.join("third_party/linux/slscheevo/data/UserGameStats_TEMPLATE.bin")
}

#[test]
fn flat_file_repair_moves_backslash_files_once_per_day() {
    let tmp = TempDir::new("lt-flat");
    let steam = tmp.path().join("steam");
    let game = steam.join("steamapps/common/MyGame");
    fs::create_dir_all(&game).unwrap();
    write_file(&game.join("Data/Levels/dup.bin"), b"existing");
    write_file(&game.join("normal.txt"), b"ok");
    let log = |_: &str| {};

    // Core move logic is exercised with explicit flat names so it can run on
    // Windows hosts too (Windows cannot create backslash file names).
    #[cfg(unix)]
    {
        write_file(&game.join("Data\\Levels\\map.bin"), b"map");
        assert_eq!(
            sff_core::linux_tools::move_flat_file(&game, "Data\\Levels\\map.bin"),
            sff_core::linux_tools::FlatOutcome::Repaired
        );
        assert_eq!(fs::read(game.join("Data/Levels/map.bin")).unwrap(), b"map");
        // Source was moved away; the destination now exists, so a second call
        // reports Skipped (same as the duplicate destination case below).
        assert_eq!(
            sff_core::linux_tools::move_flat_file(&game, "Data\\Levels\\map.bin"),
            sff_core::linux_tools::FlatOutcome::Skipped
        );
    }
    assert_eq!(
        sff_core::linux_tools::move_flat_file(&game, "Data\\Levels\\dup.bin"),
        sff_core::linux_tools::FlatOutcome::Skipped
    );
    assert_eq!(
        sff_core::linux_tools::move_flat_file(&game, "..\\escape.bin"),
        sff_core::linux_tools::FlatOutcome::Failed
    );
    assert_eq!(
        sff_core::linux_tools::move_flat_file(&game, "normal.txt"),
        sff_core::linux_tools::FlatOutcome::Ignored
    );

    let stamp = tmp.path().join("data/repair_stamp");
    #[cfg(unix)]
    {
        write_file(&game.join("Data\\Levels\\extra.bin"), b"extra");
        write_file(&game.join("Data\\Levels\\dup.bin"), b"flat-dup");
    }
    // Windows hosts skip everything and leave the stamp alone.
    let win = repair_flat_files(&steam, &stamp, 1000, true, &log);
    assert_eq!(win, RepairSummary::default());
    assert!(!stamp.exists());

    let first = repair_flat_files(&steam, &stamp, 1000, false, &log);
    assert_eq!(first.scanned_games, 1);
    assert_eq!(fs::read_to_string(&stamp).unwrap(), "1000");
    #[cfg(unix)]
    {
        assert_eq!(first.repaired, 1);
        assert_eq!(first.skipped, 1);
        assert_eq!(first.failed, 0);
    }
    // Within the 24h window nothing happens even for new flat files.
    #[cfg(unix)]
    write_file(&game.join("Late\\file.bin"), b"late");
    let second = repair_flat_files(&steam, &stamp, 1000 + 3600, false, &log);
    assert_eq!(second, RepairSummary::default());
    #[cfg(unix)]
    assert!(game.join("Late\\file.bin").exists());
    let third = repair_flat_files(&steam, &stamp, 1000 + 90_000, false, &log);
    #[cfg(unix)]
    {
        assert_eq!(third.repaired, 1);
        assert_eq!(fs::read(game.join("Late/file.bin")).unwrap(), b"late");
    }
    #[cfg(not(unix))]
    let _ = third;
    assert_eq!(fs::read_to_string(&stamp).unwrap(), "91000");

    assert_eq!(
        repair_flat_files(Path::new(""), &stamp, 1000, false, &log),
        RepairSummary::default()
    );
}

#[test]
fn steam_cfg_state_and_block_unblock() {
    let tmp = TempDir::new("lt-cfg");
    let steam = tmp.path().join("steam");
    fs::create_dir_all(&steam).unwrap();
    assert_eq!(steam_cfg_state(&steam), "unknown");
    block_updates(&steam);
    assert_eq!(
        fs::read_to_string(steam.join("steam.cfg")).unwrap(),
        "BootStrapperInhibitAll=Enable\n"
    );
    assert_eq!(steam_cfg_state(&steam), "blocked");
    unblock_updates(&steam);
    assert_eq!(
        fs::read_to_string(steam.join("steam.cfg")).unwrap(),
        "BootStrapperInhibitAll=False\n"
    );
    assert_eq!(steam_cfg_state(&steam), "unblocked");

    fs::write(
        steam.join("steam.cfg"),
        "# comment\nBootStrapperInhibitAll = enabled\nOther=Keep\n",
    )
    .unwrap();
    assert_eq!(steam_cfg_state(&steam), "blocked");
    unblock_updates(&steam);
    assert_eq!(
        fs::read_to_string(steam.join("steam.cfg")).unwrap(),
        "# comment\nBootStrapperInhibitAll=False\nOther=Keep\n"
    );
    for (value, expected) in [
        ("0", "unblocked"),
        ("no", "unblocked"),
        ("disable", "unblocked"),
        ("disabled", "unblocked"),
        ("true", "blocked"),
        ("1", "blocked"),
        ("yes", "blocked"),
        ("enable", "blocked"),
        ("maybe", "unknown"),
    ] {
        fs::write(
            steam.join("steam.cfg"),
            format!("BOOTSTRAPPERINHIBITALL={value}\n"),
        )
        .unwrap();
        assert_eq!(steam_cfg_state(&steam), expected);
    }
    fs::write(steam.join("steam.cfg"), "NoEqualsLine\n#Auth=1\n").unwrap();
    assert_eq!(steam_cfg_state(&steam), "unknown");
    block_updates(&steam);
    assert_eq!(
        fs::read_to_string(steam.join("steam.cfg")).unwrap(),
        "NoEqualsLine\n#Auth=1\nBootStrapperInhibitAll=Enable\n"
    );
}

#[test]
fn dotnet_paths_probe_and_candidate_order() {
    let tmp = TempDir::new("lt-dotnet");
    assert_eq!(
        user_dotnet_path(
            true,
            Some("C:/Users/Bob/AppData/Local"),
            Path::new("C:/Users/Bob")
        ),
        Path::new("C:/Users/Bob/AppData/Local")
            .join("Microsoft")
            .join("dotnet")
            .join("dotnet.exe")
    );
    assert_eq!(
        user_dotnet_path(false, None, Path::new("/home/bob")),
        Path::new("/home/bob/.dotnet/dotnet")
    );
    assert!(probe_has_dotnet9(
        "Microsoft.AspNetCore.App 8.0.0\nMicrosoft.NETCore.App 9.0.1 [/home/bob/.dotnet]\n"
    ));
    assert!(!probe_has_dotnet9("Microsoft.NETCore.App 8.0.1\n"));

    let user = tmp.path().join("user/dotnet");
    let system = tmp.path().join("usr/bin/dotnet");
    fs::create_dir_all(user.parent().unwrap()).unwrap();
    fs::write(&user, b"x").unwrap();
    fs::create_dir_all(system.parent().unwrap()).unwrap();
    fs::write(&system, b"x").unwrap();
    // User dotnet probed first and wins when both work.
    let tried = std::cell::RefCell::new(Vec::new());
    let probe_ok = |path: &Path| {
        tried.borrow_mut().push(path.to_path_buf());
        true
    };
    let found = find_dotnet_with(&user, Some(&system), &probe_ok);
    assert_eq!(found, Some(user.clone()));
    assert_eq!(tried.borrow().len(), 1);

    // First probe fails, system candidate succeeds.
    let tried2 = std::cell::RefCell::new(Vec::new());
    let probe_second = |path: &Path| {
        tried2.borrow_mut().push(path.to_path_buf());
        path == system
    };
    let found = find_dotnet_with(&user, Some(&system), &probe_second);
    assert_eq!(found, Some(system.clone()));
    assert_eq!(tried2.borrow().len(), 2);

    // Duplicate candidates (same file) are probed once; missing user path skipped.
    let found = find_dotnet_with(&user, Some(&user), &|_| false);
    assert_eq!(found, None);
    let missing = tmp.path().join("missing/dotnet");
    let tried3 = std::cell::RefCell::new(0);
    let probe_never = |_: &Path| {
        *tried3.borrow_mut() += 1;
        true
    };
    let found = find_dotnet_with(&missing, Some(&system), &probe_never);
    assert_eq!(found, Some(system));
    assert_eq!(*tried3.borrow(), 1);
    assert_eq!(find_dotnet_with(&missing, None, &probe_never), None);
}
