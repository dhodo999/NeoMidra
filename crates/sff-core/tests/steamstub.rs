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

//! Tests for SteamStub unpacker helpers (port of
//! `sff/game/fix_game/steamstub_unpacker.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use common::TempDir;
use sff_core::process_runner::ProcessOutput;
use sff_core::steamstub::{
    STEAMLESS_DLL, STEAMLESS_EXE, SteamStubRunContext, SteamStubRunRequest, SteamStubUnpacker,
    SteamlessOutcome, backup_path_for, classify_output, eligible_executables, find_steamless_with,
    is_dll, should_skip, unpack_args, unpacked_path_for,
};

fn touch(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn steamless_lookup_order_linux_and_windows() {
    let tmp = TempDir::new("steamless-lookup");
    let root = tmp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    assert_eq!(find_steamless_with(&root, false, None), None);
    assert_eq!(find_steamless_with(&root, true, None), None);

    // Windows exe next to root third_party.
    let exe = root.join("third_party").join(STEAMLESS_EXE);
    touch(&exe, b"exe");
    assert_eq!(find_steamless_with(&root, true, None), Some(exe.clone()));
    assert_eq!(find_steamless_with(&root, false, None), Some(exe.clone()));

    // Linux prefers the .dll even when the exe exists.
    let dll = root
        .join("third_party")
        .join("linux")
        .join("deps")
        .join("Steamless")
        .join(STEAMLESS_DLL);
    touch(&dll, b"dll");
    assert_eq!(find_steamless_with(&root, false, None), Some(dll.clone()));
    assert_eq!(find_steamless_with(&root, true, None), Some(exe));

    // APPDATA fallback is Windows-only and only used when root has no exe.
    let empty_root = tmp.path().join("empty-root");
    fs::create_dir_all(&empty_root).unwrap();
    let appdata = tmp.path().join("appdata");
    let appdata_tool = appdata.join("SteaMidra").join("tools").join(STEAMLESS_EXE);
    touch(&appdata_tool, b"exe");
    assert_eq!(
        find_steamless_with(&empty_root, true, Some(&appdata)),
        Some(appdata_tool)
    );
    assert_eq!(
        find_steamless_with(&empty_root, false, Some(&appdata)),
        None
    );

    // Nested DLL discovery under third_party; non-CLI Steamless.exe last.
    let nested_dll = empty_root
        .join("third_party")
        .join("nested")
        .join(STEAMLESS_DLL);
    touch(&nested_dll, b"dll");
    assert_eq!(
        find_steamless_with(&empty_root, false, None),
        Some(nested_dll)
    );
    assert_eq!(find_steamless_with(&empty_root, true, None), None);
    let plain = empty_root
        .join("third_party")
        .join("old")
        .join("Steamless.exe");
    touch(&plain, b"plain");
    assert_eq!(find_steamless_with(&empty_root, true, None), Some(plain));
}

#[test]
fn should_skip_filters_backup_dirs_and_names() {
    let skip = |path: &str| should_skip(Path::new(path));
    assert!(skip(".steamidra_exe_backups/game.exe"));
    assert!(skip("game/sub/Game.unpacked.exe"));
    assert!(skip("game/game.exe.steamstub.bak"));
    assert!(skip("game/setup.exe"));
    assert!(skip("game/UnityCrashHandler64.exe"));
    assert!(skip("game/my_update_tool.exe"));
    assert!(skip("game/saved_lua/tool.exe"));
    assert!(skip("game/manifests/tool.exe"));
    assert!(skip("game/.steamlocked.bak/tool.exe"));
    assert!(!skip("game/Game.exe"));
    assert!(!skip("game/Binaries/Win64/Game-Win64-Shipping.exe"));
}

#[test]
fn eligible_executables_filters_and_sorts_by_size_desc() {
    let tmp = TempDir::new("steamless-eligible");
    let game = tmp.path().join("game");
    touch(&game.join("game.exe"), b"tiny-root");
    touch(&game.join("setup.exe"), b"skip");
    touch(
        &game.join("sub").join("medium.exe"),
        &vec![0u8; 2 * 1024 * 1024 + 1],
    );
    touch(&game.join("sub").join("deep").join("tiny.exe"), b"tiny");
    touch(
        &game.join("sub").join("deep").join("large.exe"),
        &vec![0u8; 2 * 1024 * 1024 + 10],
    );
    touch(
        &game.join("Engine").join("Binaries").join("engine.exe"),
        &vec![0u8; 2 * 1024 * 1024 + 5],
    );
    touch(
        &game.join("ThirdParty").join("helper.exe"),
        &vec![0u8; 2 * 1024 * 1024 + 5],
    );
    touch(
        &game.join("Plugins").join("plugin.exe"),
        &vec![0u8; 2 * 1024 * 1024 + 5],
    );
    touch(&game.join(".steamidra_exe_backups").join("old.exe"), b"x");

    let eligible = eligible_executables(&game);
    let relative: Vec<String> = eligible
        .iter()
        .map(|path| {
            path.strip_prefix(&game)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert_eq!(
        relative,
        vec!["sub/deep/large.exe", "sub/medium.exe", "game.exe",]
    );
}

#[test]
fn unpack_args_paths_and_dll_detection() {
    assert_eq!(
        unpack_args(true),
        vec!["--exp", "--realign", "--recalcchecksum"]
    );
    assert_eq!(unpack_args(false), vec!["--realign", "--recalcchecksum"]);
    assert_eq!(
        backup_path_for(Path::new("C:/g/game.exe")),
        Path::new("C:/g/game.exe.steamstub.bak")
    );
    assert_eq!(
        unpacked_path_for(Path::new("C:/g/game.exe")),
        Path::new("C:/g/game.unpacked.exe")
    );
    assert!(is_dll(Path::new("C:/t/Steamless.CLI.DLL")));
    assert!(!is_dll(Path::new("C:/t/Steamless.CLI.exe")));
}

#[test]
fn classify_output_marks_real_failures_and_unprotected_files() {
    assert_eq!(
        classify_output("All unpackers failed to unpack file"),
        SteamlessOutcome::Failure
    );
    assert_eq!(
        classify_output("ERROR: decryption failed"),
        SteamlessOutcome::Failure
    );
    assert_eq!(
        classify_output("File is not packed with SteamStub"),
        SteamlessOutcome::Unprotected
    );
    assert_eq!(
        classify_output("no .bind section found"),
        SteamlessOutcome::Unprotected
    );
    // Unprotected markers win over generic failure wording.
    assert_eq!(
        classify_output("failed to unpack: file not packed"),
        SteamlessOutcome::Unprotected
    );
    assert_eq!(classify_output(""), SteamlessOutcome::Unprotected);
}

#[test]
fn restore_file_and_directory_roundtrip() {
    let tmp = TempDir::new("steamless-restore");
    let game = tmp.path().join("game");
    touch(&game.join("a.exe"), b"new-a");
    touch(&game.join("a.exe.steamstub.bak"), b"orig-a");
    touch(&game.join("sub").join("b.exe"), b"new-b");
    touch(&game.join("sub").join("b.exe.steamstub.bak"), b"orig-b");
    touch(
        &game
            .join(".steamidra_exe_backups")
            .join("c.exe.steamstub.bak"),
        b"skip",
    );
    touch(&game.join("manifests").join("d.exe.steamstub.bak"), b"skip");

    let messages: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| messages.borrow_mut().push(line.to_string());
    let restored = SteamStubUnpacker::restore_directory_in(&game, &log);
    assert_eq!(restored, 2);
    assert_eq!(fs::read(game.join("a.exe")).unwrap(), b"orig-a");
    assert_eq!(fs::read(game.join("sub").join("b.exe")).unwrap(), b"orig-b");
    assert!(!game.join("a.exe.steamstub.bak").exists());
    assert!(
        game.join(".steamidra_exe_backups")
            .join("c.exe.steamstub.bak")
            .exists()
    );
    let logged = messages.borrow();
    assert_eq!(logged[0], "Restored a.exe");
    assert_eq!(logged[1], "Restored b.exe");
    assert_eq!(logged[2], "Restored 2 SteamStub backup(s)");

    assert!(!SteamStubUnpacker::restore_file(&game.join("a.exe")));
    touch(&game.join("x.exe"), b"new-x");
    touch(&game.join("x.exe.steamstub.bak"), b"orig-x");
    assert!(SteamStubUnpacker::restore_file(&game.join("x.exe")));
    assert_eq!(fs::read(game.join("x.exe")).unwrap(), b"orig-x");
    assert!(!game.join("x.exe.steamstub.bak").exists());
    assert!(!SteamStubUnpacker::restore_file(&game.join("x.exe")));
}

#[test]
fn availability_depends_on_platform_and_runtimes() {
    let tmp = TempDir::new("steamless-avail");
    let exe = tmp.path().join(STEAMLESS_EXE);
    let dll = tmp.path().join(STEAMLESS_DLL);
    let missing = tmp.path().join("missing.exe");
    touch(&exe, b"exe");
    touch(&dll, b"dll");

    let none = SteamStubUnpacker::new(None);
    assert!(!none.is_available_with(true, true, true));
    let absent = SteamStubUnpacker::new(Some(missing));
    assert!(!absent.is_available_with(true, true, true));

    let exe_pack = SteamStubUnpacker::new(Some(exe.clone()));
    assert!(exe_pack.is_available_with(true, false, false));
    assert!(!exe_pack.is_available_with(false, true, false));
    assert!(exe_pack.is_available_with(false, false, true));

    let dll_pack = SteamStubUnpacker::new(Some(dll));
    assert!(dll_pack.is_available_with(true, false, false));
    assert!(dll_pack.is_available_with(false, true, false));
    assert!(!dll_pack.is_available_with(false, false, true));
}

#[test]
fn unpack_file_with_uses_windows_dotnet_and_wine_command_shapes() {
    let tmp = TempDir::new("steamstub-unpack-shapes");
    let tool_dir = tmp.path().join("tool");
    let steamless_exe = tool_dir.join(STEAMLESS_EXE);
    let steamless_dll = tool_dir.join(STEAMLESS_DLL);
    let dotnet = tmp.path().join("dotnet").join("dotnet");
    touch(&steamless_exe, b"exe");
    touch(&steamless_dll, b"dll");
    touch(&dotnet, b"dotnet");

    struct SeenRequest {
        program: std::path::PathBuf,
        args: Vec<String>,
        cwd: std::path::PathBuf,
        dotnet_root: Option<std::path::PathBuf>,
    }
    let requests: RefCell<Vec<SeenRequest>> = RefCell::new(Vec::new());
    let runner = |request: &SteamStubRunRequest<'_>| -> Result<ProcessOutput, String> {
        let exe = Path::new(request.args.last().unwrap());
        let unpacked = unpacked_path_for(exe);
        fs::write(&unpacked, b"unpacked-binary").unwrap();
        requests.borrow_mut().push(SeenRequest {
            program: request.program.to_path_buf(),
            args: request.args.clone(),
            cwd: request.cwd.clone(),
            dotnet_root: request.dotnet_root.clone(),
        });
        Ok(ProcessOutput {
            exit_code: Some(0),
            stdout: "Unpacked!".to_string(),
            stderr: String::new(),
            timed_out: false,
        })
    };

    // Windows: invoke Steamless.CLI.exe directly.
    let win_game = tmp.path().join("win");
    let win_exe = win_game.join("game.exe");
    touch(&win_exe, b"original-win");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let win_ctx = SteamStubRunContext {
        is_windows: true,
        dotnet_path: None,
        wine_program: None,
        runner: &runner,
        log: &log,
    };
    let win_unpacker = SteamStubUnpacker::new(Some(steamless_exe.clone()));
    assert!(win_unpacker.unpack_file_with(&win_exe, true, &win_ctx));
    assert_eq!(fs::read(&win_exe).unwrap(), b"unpacked-binary");
    assert_eq!(
        fs::read(backup_path_for(&win_exe)).unwrap(),
        b"original-win"
    );
    assert!(!unpacked_path_for(&win_exe).exists());
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "✓ Unpacked SteamStub from game.exe")
    );
    let reqs = requests.borrow();
    assert_eq!(reqs[0].program, steamless_exe);
    assert_eq!(
        reqs[0].args,
        vec![
            "--exp".to_string(),
            "--realign".to_string(),
            "--recalcchecksum".to_string(),
            win_exe.display().to_string(),
        ]
    );
    assert_eq!(reqs[0].cwd, tool_dir);
    assert_eq!(reqs[0].dotnet_root, None);
    drop(reqs);

    // Linux DLL: dotnet Steamless.CLI.dll with DOTNET_ROOT.
    let linux_dll_game = tmp.path().join("linux-dll");
    let linux_dll_exe = linux_dll_game.join("game.exe");
    touch(&linux_dll_exe, b"original-dll");
    let dll_ctx = SteamStubRunContext {
        is_windows: false,
        dotnet_path: Some(&dotnet),
        wine_program: None,
        runner: &runner,
        log: &log,
    };
    let dll_unpacker = SteamStubUnpacker::new(Some(steamless_dll.clone()));
    assert!(dll_unpacker.unpack_file_with(&linux_dll_exe, false, &dll_ctx));
    let reqs = requests.borrow();
    assert_eq!(reqs[1].program, dotnet);
    assert_eq!(reqs[1].args[0], steamless_dll.display().to_string());
    assert_eq!(
        &reqs[1].args[1..],
        &[
            "--realign".to_string(),
            "--recalcchecksum".to_string(),
            linux_dll_exe.display().to_string(),
        ]
    );
    assert_eq!(reqs[1].dotnet_root, dotnet.parent().map(Path::to_path_buf));
    drop(reqs);

    // Linux EXE fallback: wine Steamless.CLI.exe.
    let wine = tmp.path().join("wine");
    let linux_wine_game = tmp.path().join("linux-wine");
    let linux_wine_exe = linux_wine_game.join("game.exe");
    touch(&linux_wine_exe, b"original-wine");
    let wine_ctx = SteamStubRunContext {
        is_windows: false,
        dotnet_path: None,
        wine_program: Some(&wine),
        runner: &runner,
        log: &log,
    };
    let wine_unpacker = SteamStubUnpacker::new(Some(steamless_exe.clone()));
    assert!(wine_unpacker.unpack_file_with(&linux_wine_exe, false, &wine_ctx));
    let reqs = requests.borrow();
    assert_eq!(reqs[2].program, wine);
    assert_eq!(reqs[2].args[0], steamless_exe.display().to_string());
    assert_eq!(reqs[2].dotnet_root, None);
}

#[test]
fn unpack_file_with_logs_failures_timeouts_and_spawn_errors() {
    let tmp = TempDir::new("steamstub-unpack-fail");
    let steamless = tmp.path().join(STEAMLESS_EXE);
    touch(&steamless, b"exe");
    let game = tmp.path().join("game");
    let exe = game.join("game.exe");
    touch(&exe, b"original");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    let failure_runner = |_request: &SteamStubRunRequest<'_>| {
        Ok(ProcessOutput {
            exit_code: Some(1),
            stdout: "All unpackers failed\nheader detail".to_string(),
            stderr: "stderr detail".to_string(),
            timed_out: false,
        })
    };
    let unpacker = SteamStubUnpacker::new(Some(steamless.clone()));
    let ctx = SteamStubRunContext {
        is_windows: true,
        dotnet_path: None,
        wine_program: None,
        runner: &failure_runner,
        log: &log,
    };
    assert!(!unpacker.unpack_file_with(&exe, false, &ctx));
    let joined = logs.borrow().join("\n");
    assert!(joined.contains("× SteamStub unpack failed on game.exe"));
    assert!(joined.contains("All unpackers failed"));
    assert!(joined.contains("stderr detail"));
    assert!(!backup_path_for(&exe).exists());

    logs.borrow_mut().clear();
    let timeout_runner = |_request: &SteamStubRunRequest<'_>| {
        Ok(ProcessOutput {
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: true,
        })
    };
    let ctx = SteamStubRunContext {
        is_windows: true,
        dotnet_path: None,
        wine_program: None,
        runner: &timeout_runner,
        log: &log,
    };
    assert!(!unpacker.unpack_file_with(&exe, false, &ctx));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Steamless timed out on game.exe")
    );

    logs.borrow_mut().clear();
    let error_runner = |_request: &SteamStubRunRequest<'_>| -> Result<ProcessOutput, String> {
        Err("spawn failed".to_string())
    };
    let ctx = SteamStubRunContext {
        is_windows: true,
        dotnet_path: None,
        wine_program: None,
        runner: &error_runner,
        log: &log,
    };
    assert!(!unpacker.unpack_file_with(&exe, false, &ctx));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Failed to unpack game.exe: spawn failed")
    );

    logs.borrow_mut().clear();
    let unprotected_runner = |_request: &SteamStubRunRequest<'_>| {
        Ok(ProcessOutput {
            exit_code: Some(1),
            stdout: "File is not packed with SteamStub".to_string(),
            stderr: String::new(),
            timed_out: false,
        })
    };
    let ctx = SteamStubRunContext {
        is_windows: true,
        dotnet_path: None,
        wine_program: None,
        runner: &unprotected_runner,
        log: &log,
    };
    assert!(!unpacker.unpack_file_with(&exe, false, &ctx));
    assert!(logs.borrow().is_empty());

    let dll = tmp.path().join(STEAMLESS_DLL);
    touch(&dll, b"dll");
    logs.borrow_mut().clear();
    let dll_unpacker = SteamStubUnpacker::new(Some(dll));
    let ctx = SteamStubRunContext {
        is_windows: false,
        dotnet_path: None,
        wine_program: None,
        runner: &unprotected_runner,
        log: &log,
    };
    assert!(!dll_unpacker.unpack_file_with(&exe, false, &ctx));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains(".NET 9 not found"))
    );
}

#[test]
fn unpack_directory_with_prioritizes_counts_and_handles_unavailable() {
    let tmp = TempDir::new("steamstub-unpack-dir");
    let steamless = tmp.path().join(STEAMLESS_EXE);
    touch(&steamless, b"exe");
    let game = tmp.path().join("game");
    touch(&game.join("game.exe"), b"root-small");
    touch(&game.join("setup.exe"), b"skip");
    let large = vec![0u8; 2 * 1024 * 1024 + 1];
    touch(&game.join("sub").join("large.exe"), &large);
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let invoked: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let runner = |request: &SteamStubRunRequest<'_>| -> Result<ProcessOutput, String> {
        let exe = Path::new(request.args.last().unwrap());
        invoked
            .borrow_mut()
            .push(exe.file_name().unwrap().to_string_lossy().into_owned());
        if exe.file_name().and_then(|n| n.to_str()) == Some("game.exe") {
            fs::write(unpacked_path_for(exe), b"patched").unwrap();
        }
        Ok(ProcessOutput {
            exit_code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
            timed_out: false,
        })
    };
    let unpacker = SteamStubUnpacker::new(Some(steamless));
    let ctx = SteamStubRunContext {
        is_windows: true,
        dotnet_path: None,
        wine_program: None,
        runner: &runner,
        log: &log,
    };
    assert_eq!(unpacker.unpack_directory_with(&game, true, &ctx), 1);
    assert_eq!(*invoked.borrow(), vec!["large.exe", "game.exe"]);
    assert_eq!(fs::read(game.join("game.exe")).unwrap(), b"patched");
    assert_eq!(
        fs::read(backup_path_for(&game.join("game.exe"))).unwrap(),
        b"root-small"
    );
    assert_eq!(fs::read(game.join("sub").join("large.exe")).unwrap(), large);
    let joined = logs.borrow().join("\n");
    assert!(joined.contains("Found 2 executable(s); 2 eligible for SteamStub scan"));
    assert!(joined.contains("Unpacked 1 SteamStub-protected file(s)"));

    logs.borrow_mut().clear();
    let unavailable = SteamStubUnpacker::new(None);
    let ctx = SteamStubRunContext {
        is_windows: true,
        dotnet_path: None,
        wine_program: None,
        runner: &runner,
        log: &log,
    };
    assert_eq!(unavailable.unpack_directory_with(&game, true, &ctx), 0);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Steamless not found"))
    );

    logs.borrow_mut().clear();
    let missing = tmp.path().join("missing-game");
    assert_eq!(unpacker.unpack_directory_with(&missing, true, &ctx), 0);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Directory not found"))
    );
}
