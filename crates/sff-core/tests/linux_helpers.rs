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

//! Tests for the small Linux helper modules
//! (`permissions.py`, `slscheevo.py`, `flat_file_repair.py`, `steamless.py`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use common::TempDir;
use sff_core::flat_file_repair::{CHECK_INTERVAL_S, game_dirs, mark_checked, needs_check};
use sff_core::permissions::{
    ELF_MAGIC, LINUX_EXTS, find_executable_files, set_executable_permissions,
};
use sff_core::slscheevo::{
    SUCCESS_CODES, build_command, generate, get_save_dir, is_available, slscheevo_script_path,
};
use sff_core::steamless::{
    MIN_EXE_SIZE, SteamlessCommand, SteamlessContext, SteamlessOutcome, find_game_executables,
    process_game, skip_pattern_matches, steamless_dir,
};

fn touch(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn permissions_detects_extensions_and_elf_files() {
    assert_eq!(ELF_MAGIC, b"\x7fELF");
    assert!(LINUX_EXTS.contains(&".sh"));
    assert!(LINUX_EXTS.contains(&".x86_64"));

    let dir = TempDir::new("perms");
    touch(&dir.path().join("run.sh"), b"#!/bin/sh");
    touch(&dir.path().join("game.x86_64"), b"bin");
    touch(&dir.path().join("plain"), vec![0u8; 2048].as_slice());
    let mut elf = vec![0u8; 2048];
    elf[..4].copy_from_slice(ELF_MAGIC);
    touch(&dir.path().join("binary"), &elf);
    touch(&dir.path().join("small_elf"), ELF_MAGIC);
    touch(&dir.path().join("readme.txt"), b"hello");
    let found = find_executable_files(dir.path());
    let names: Vec<String> = found
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    assert_eq!(names, vec!["binary", "game.x86_64", "run.sh"]);
}

#[test]
fn permissions_sets_executable_bits_and_logs() {
    let dir = TempDir::new("perms_exec");
    touch(&dir.path().join("run.sh"), b"#!/bin/sh");
    let elf_path = dir.path().join("game");
    let mut elf = vec![0u8; 2048];
    elf[..4].copy_from_slice(ELF_MAGIC);
    touch(&elf_path, &elf);
    touch(&dir.path().join("data.bin"), b"data");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let count = set_executable_permissions(dir.path(), &log);
    assert_eq!(count, 3);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("chmod +x: run.sh"))
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Set executable on 3 file(s)."))
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.path().join("run.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_ne!(mode & 0o111, 0);
        let count2 = set_executable_permissions(dir.path(), &log);
        assert_eq!(count2, 0);
    }
}

#[test]
fn slscheevo_availability_save_dir_and_command() {
    let dir = TempDir::new("slscheevo");
    let root = dir.path();
    assert!(!is_available(root));
    let script = slscheevo_script_path(root);
    assert!(script.ends_with("third_party/linux/slscheevo/SLScheevo.py"));
    touch(&script, b"# script");
    assert!(is_available(root));
    let template = script
        .parent()
        .unwrap()
        .join("data")
        .join("UserGameStats_TEMPLATE.bin");
    touch(&template, b"template-bytes");

    let home = dir.path().join("home");
    let save = get_save_dir(root, &home);
    assert_eq!(
        save,
        home.join(".local")
            .join("share")
            .join("SteaMidra")
            .join("SLScheevo")
    );
    assert!(
        save.join("data")
            .join("UserGameStats_TEMPLATE.bin")
            .exists()
    );
    fs::write(
        save.join("data").join("UserGameStats_TEMPLATE.bin"),
        b"kept",
    )
    .unwrap();
    get_save_dir(root, &home);
    assert_eq!(
        fs::read(save.join("data").join("UserGameStats_TEMPLATE.bin")).unwrap(),
        b"kept"
    );

    assert_eq!(SUCCESS_CODES, [0, 10]);
    let venv = script
        .parent()
        .unwrap()
        .join(".venv")
        .join("bin")
        .join("python");
    let cmd = build_command("python3", &script, &save, &[10, 20], &home);
    assert_eq!(cmd[0], "python3");
    assert!(cmd.contains(&"--noclear".to_string()));
    assert!(cmd.contains(&"101".to_string()));
    assert!(
        cmd.windows(2)
            .any(|pair| pair[0] == "--appid" && pair[1] == "10,20")
    );
    touch(&venv, b"");
    let cmd_venv = build_command("python3", &script, &save, &[10], &home);
    assert_eq!(cmd_venv[0], venv.to_string_lossy());
}

#[test]
fn slscheevo_generate_handles_success_failure_and_missing() {
    let dir = TempDir::new("slscheevo_run");
    let root = dir.path();
    let home = dir.path().join("home");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let run_ok = |_cmd: &[String], _cwd: &Path| -> Result<(i32, Vec<String>), String> {
        Ok((
            10,
            vec![
                "line one".to_string(),
                "".to_string(),
                "line two".to_string(),
            ],
        ))
    };
    let result = generate(root, &home, "python3", &[123], &run_ok, &log);
    assert!(!result);
    assert!(logs.borrow()[0].contains("SLScheevo not found"));

    let script = slscheevo_script_path(root);
    touch(&script, b"# script");
    logs.borrow_mut().clear();
    let result = generate(root, &home, "python3", &[123], &run_ok, &log);
    assert!(result);
    assert!(logs.borrow().iter().any(|line| line == "line one"));
    assert!(logs.borrow().iter().any(|line| line == "line two"));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Achievement generation complete."))
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Running SLScheevo"))
    );

    logs.borrow_mut().clear();
    let run_fail =
        |_cmd: &[String], _cwd: &Path| -> Result<(i32, Vec<String>), String> { Ok((2, vec![])) };
    let result = generate(root, &home, "python3", &[123], &run_fail, &log);
    assert!(!result);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("SLScheevo exited with code 2"))
    );

    logs.borrow_mut().clear();
    let run_err = |_cmd: &[String], _cwd: &Path| -> Result<(i32, Vec<String>), String> {
        Err("spawn failed".to_string())
    };
    let result = generate(root, &home, "python3", &[123], &run_err, &log);
    assert!(!result);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("SLScheevo error: spawn failed"))
    );
}

#[test]
fn flat_repair_stamp_and_game_dirs() {
    let dir = TempDir::new("flat_stamp");
    let stamp = dir.path().join("data").join("flat_stamp");
    assert!(needs_check(&stamp, 1000.0));
    mark_checked(&stamp, 5000.0);
    assert!(stamp.exists());
    assert!(!needs_check(
        &stamp,
        5000.0 + (CHECK_INTERVAL_S as f64) - 1.0
    ));
    assert!(needs_check(&stamp, 5000.0 + (CHECK_INTERVAL_S as f64)));
    fs::write(&stamp, "not-a-number").unwrap();
    assert!(needs_check(&stamp, 6000.0));

    let steam = dir.path().join("steam");
    let lib = dir.path().join("lib2");
    let game1 = steam.join("steamapps").join("common").join("GameOne");
    let game2 = lib.join("steamapps").join("common").join("GameTwo");
    touch(&game1.join("file.bin"), b"x");
    touch(&game2.join("file.bin"), b"x");
    let dirs = game_dirs(&steam, &[steam.clone(), lib.clone(), lib.clone()]);
    let names: Vec<String> = dirs
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    assert_eq!(names, vec!["GameOne", "GameTwo"]);
}

#[cfg(unix)]
#[test]
fn flat_repair_moves_flat_backslash_files_and_skips() {
    use sff_core::flat_file_repair::{FlatRepairSummary, repair_flat_files_with_platform};
    use std::time::Duration;
    let dir = TempDir::new("flat_repair");
    let steam = dir.path().join("steam");
    let game = steam.join("steamapps").join("common").join("Game");
    touch(&game.join("Sub\\Dir\\file.txt"), b"moved");
    touch(&game.join("Sub\\exists.txt"), b"flat-skip");
    touch(&game.join("Sub").join("exists.txt"), b"existing");
    touch(&game.join("..\\escape.txt"), b"escape");
    touch(&game.join("normal.txt"), b"normal");
    let stamp = dir.path().join("stamp");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let summary = repair_flat_files_with_platform(
        &steam,
        std::slice::from_ref(&steam),
        &stamp,
        1000.0,
        None,
        true,
        &log,
    );
    assert_eq!(
        summary,
        FlatRepairSummary {
            scanned_games: 1,
            repaired: 1,
            failed: 1,
            skipped: 1,
        }
    );
    assert_eq!(
        fs::read(game.join("Sub").join("Dir").join("file.txt")).unwrap(),
        b"moved"
    );
    assert!(!game.join("Sub\\Dir\\file.txt").exists());
    assert_eq!(fs::read(game.join("..\\escape.txt")).unwrap(), b"escape");
    // Skipped when the destination exists: parity with the Python repair
    // leaves the flat duplicate untouched rather than deleting it.
    assert!(game.join("Sub\\exists.txt").exists());
    assert!(stamp.exists());
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("flat-file repair: 1 repaired"))
    );

    fs::write(&stamp, "1000").unwrap();
    let summary2 = repair_flat_files_with_platform(
        &steam,
        std::slice::from_ref(&steam),
        &stamp,
        1000.0 + 10.0,
        Some(Duration::ZERO),
        true,
        &log,
    );
    assert_eq!(summary2.scanned_games, 0);

    let summary3 = repair_flat_files_with_platform(
        &steam,
        std::slice::from_ref(&steam),
        &stamp,
        1000.0,
        Some(Duration::ZERO),
        false,
        &log,
    );
    assert_eq!(summary3.scanned_games, 0);
}

#[test]
fn steamless_skip_patterns_and_executable_priority() {
    assert!(skip_pattern_matches("unins000.exe"));
    assert!(skip_pattern_matches("vcredist_x64.exe"));
    assert!(skip_pattern_matches("Game.Crash.exe"));
    assert!(skip_pattern_matches("Game.original.exe"));
    assert!(!skip_pattern_matches("game.exe"));
    assert!(!skip_pattern_matches("game_launcher.exe"));

    let dir = TempDir::new("steamless");
    let game = dir.path().join("game");
    let big = vec![0u8; (MIN_EXE_SIZE as usize) + 10];
    touch(&game.join("My Game.exe"), &big);
    touch(&game.join("bin").join("other.exe"), &big);
    touch(&game.join("setup.exe"), &big);
    touch(&game.join("small.exe"), b"tiny");
    let found = find_game_executables(&game, "MyGame");
    let names: Vec<String> = found.iter().map(|item| item.name.clone()).collect();
    assert_eq!(names, vec!["My Game.exe", "other.exe"]);
    assert!(found[0].priority > found[1].priority);

    let missing = find_game_executables(&dir.path().join("nope"), "x");
    assert!(missing.is_empty());
    assert_eq!(
        steamless_dir(Path::new("/root")),
        PathBuf::from("/root")
            .join("third_party")
            .join("linux")
            .join("deps")
            .join("Steamless")
    );
}

#[test]
fn steamless_process_game_runs_candidates_and_reports() {
    let dir = TempDir::new("steamless_run");
    let root = dir.path();
    let game = dir.path().join("game");
    touch(
        &game.join("game.exe"),
        &vec![0u8; (MIN_EXE_SIZE as usize) + 1],
    );
    let dll = steamless_dir(root).join("Steamless.CLI.dll");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let dotnet = PathBuf::from("/dotnet/dotnet");
    let ensure_ok = |_log: &dyn Fn(&str)| true;
    let run_ok = |cmd: &SteamlessCommand<'_>| -> Result<SteamlessOutcome, String> {
        assert_eq!(
            cmd.args,
            vec!["-f", cmd.exe_path.to_str().unwrap(), "--quiet", "--realign"]
        );
        assert_eq!(cmd.cwd, steamless_dir(root));
        assert_eq!(cmd.dotnet_root, Path::new("/dotnet"));
        Ok(SteamlessOutcome::Code {
            code: 0,
            stdout: String::new(),
        })
    };
    let ctx = SteamlessContext {
        root,
        dotnet_path: Some(&dotnet),
        ensure_dotnet: &ensure_ok,
        run: &run_ok,
        log: &log,
    };
    assert!(!process_game(&game, "game", &ctx));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Steamless.CLI.dll not found"))
    );

    logs.borrow_mut().clear();
    touch(&dll, b"dll");
    assert!(process_game(&game, "game", &ctx));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("DRM removed: game.exe"))
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Running Steamless on: game.exe"))
    );

    logs.borrow_mut().clear();
    let run_bad = |_cmd: &SteamlessCommand<'_>| -> Result<SteamlessOutcome, String> {
        Ok(SteamlessOutcome::Code {
            code: 1,
            stdout: String::new(),
        })
    };
    let ctx_bad = SteamlessContext {
        run: &run_bad,
        ..ctx
    };
    assert!(!process_game(&game, "game", &ctx_bad));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("No DRM found: game.exe"))
    );

    logs.borrow_mut().clear();
    let run_err = |_cmd: &SteamlessCommand<'_>| -> Result<SteamlessOutcome, String> {
        Ok(SteamlessOutcome::Code {
            code: 2,
            stdout: "detail output".to_string(),
        })
    };
    let ctx_err = SteamlessContext {
        run: &run_err,
        ..ctx
    };
    assert!(!process_game(&game, "game", &ctx_err));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Steamless error (2): game.exe"))
    );
    assert!(logs.borrow().iter().any(|line| line == "detail output"));

    logs.borrow_mut().clear();
    let run_timeout = |_cmd: &SteamlessCommand<'_>| -> Result<SteamlessOutcome, String> {
        Ok(SteamlessOutcome::Timeout)
    };
    let ctx_timeout = SteamlessContext {
        run: &run_timeout,
        ..ctx
    };
    assert!(!process_game(&game, "game", &ctx_timeout));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Steamless timed out on game.exe"))
    );

    logs.borrow_mut().clear();
    let run_throw = |_cmd: &SteamlessCommand<'_>| -> Result<SteamlessOutcome, String> {
        Err("boom".to_string())
    };
    let ctx_throw = SteamlessContext {
        run: &run_throw,
        ..ctx
    };
    assert!(!process_game(&game, "game", &ctx_throw));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Steamless exception: boom"))
    );

    logs.borrow_mut().clear();
    let empty_game = dir.path().join("empty");
    fs::create_dir_all(&empty_game).unwrap();
    let ctx_no_dotnet = SteamlessContext {
        dotnet_path: None,
        ..ctx
    };
    assert!(!process_game(&empty_game, "x", &ctx_no_dotnet));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("No suitable .exe files found"))
    );

    logs.borrow_mut().clear();
    let ctx_missing_dotnet = SteamlessContext {
        dotnet_path: None,
        ..ctx
    };
    assert!(!process_game(&game, "x", &ctx_missing_dotnet));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains(".NET 9 not available."))
    );
}
