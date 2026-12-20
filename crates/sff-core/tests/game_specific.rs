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

//! Tests for the game-specific helper port (`sff/game/game_specific.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use common::TempDir;
use serde_json::json;
use sff_core::game_specific::{
    GameChoice, GameDispatchContext, GenEmuContext, GenEmuMode, GenEmuRunner,
    build_gen_emu_command, classify_steamless_failure, commit_unpacked, copy_stats_bins,
    copy_steam_settings, copy_user_stats, crack_dll_core, dispatch_game_choice, find_steam_dlls,
    gen_emu_env, resolve_game_name, run_gen_emu_with, scan_games, steamless_backup_path,
    steamless_command, user_stats_dst_path, validate_steamless_exe, windows_launch_execs,
};

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn gen_emu_mode_command_and_env() {
    assert_eq!(
        GenEmuMode::parse("steam_settings"),
        Some(GenEmuMode::SteamSettings)
    );
    assert_eq!(GenEmuMode::UserGameStats.as_str(), "user_game_stats");
    assert_eq!(GenEmuMode::All.as_str(), "all");
    assert_eq!(GenEmuMode::parse("nope"), None);
    assert_eq!(
        GenEmuMode::UserGameStats.extra_args(),
        vec!["-skip_con", "-skip_inv"]
    );
    assert!(GenEmuMode::SteamSettings.extra_args().is_empty());

    let exe = Path::new("/tools/generate_emu_config.exe");
    assert_eq!(
        build_gen_emu_command(exe, GenEmuMode::UserGameStats, "730"),
        vec![
            "/tools/generate_emu_config.exe".to_string(),
            "-clean".to_string(),
            "-skip_con".to_string(),
            "-skip_inv".to_string(),
            "730".to_string()
        ]
    );
    assert_eq!(
        build_gen_emu_command(exe, GenEmuMode::All, "730"),
        vec![
            "/tools/generate_emu_config.exe".to_string(),
            "-clean".to_string(),
            "730".to_string()
        ]
    );

    let inherited = vec![
        ("PYTHONHOME".to_string(), "bad".to_string()),
        ("PYTHONPATH".to_string(), "bad".to_string()),
        ("PATH".to_string(), "/usr/bin".to_string()),
    ];
    let env = gen_emu_env(&inherited, "bob", "secret");
    assert!(env.iter().any(|(k, v)| k == "PATH" && v == "/usr/bin"));
    assert!(
        !env.iter()
            .any(|(k, _)| k == "PYTHONHOME" || k == "PYTHONPATH")
    );
    assert!(
        env.iter()
            .any(|(k, v)| k == "GSE_CFG_USERNAME" && v == "bob")
    );
    assert!(
        env.iter()
            .any(|(k, v)| k == "GSE_CFG_PASSWORD" && v == "secret")
    );
}

#[test]
fn scan_games_from_libraries_and_fallback() {
    let tmp = TempDir::new("gs-scan");
    let root = tmp.path().join("steam");
    let lib1 = tmp.path().join("lib1");
    let lib2 = tmp.path().join("lib2");
    fs::create_dir_all(root.join("steamapps")).unwrap();
    fs::create_dir_all(lib1.join("steamapps/common/GameA")).unwrap();
    fs::create_dir_all(lib2.join("steamapps/common/GameB")).unwrap();
    write_file(
        &root.join("config/libraryfolders.vdf"),
        format!(
            "\"libraryfolders\"\n{{\n \"0\" {{ \"path\" \"{}\" }}\n \"1\" {{ \"path\" \"{}\" }}\n}}\n",
            lib1.display(),
            lib2.display()
        )
        .as_bytes(),
    );
    write_file(
        &lib1.join("steamapps/appmanifest_10.acf"),
        b"\"AppState\"\n{\n \"appid\" \"10\"\n \"name\" \"Game A\"\n \"installdir\" \"GameA\"\n}\n",
    );
    write_file(
        &lib1.join("steamapps/appmanifest_11.acf"),
        b"\"AppState\"\n{\n \"appid\" \"11\"\n \"name\" \"No Dir\"\n}\n",
    );
    write_file(
        &lib1.join("steamapps/appmanifest_12.acf"),
        b"\"AppState\"\n{\n \"appid\" \"12\"\n \"name\" \"Missing\"\n \"installdir\" \"Missing\"\n}\n",
    );
    write_file(&lib1.join("steamapps/appmanifest_bad.acf"), b"garbage");
    write_file(
        &lib2.join("steamapps/appmanifest_10.acf"),
        b"\"AppState\"\n{\n \"appid\" \"10\"\n \"name\" \"Game A Dup\"\n \"installdir\" \"GameA\"\n}\n",
    );
    write_file(
        &lib2.join("steamapps/appmanifest_20.acf"),
        b"\"AppState\"\n{\n \"appid\" \"20\"\n \"name\" \"Game B\"\n \"installdir\" \"GameB\"\n}\n",
    );
    let games = scan_games(&root, &root.join("steamapps"));
    assert_eq!(games.len(), 2);
    assert_eq!(games[0].app_id, "10");
    assert_eq!(games[0].name.as_deref(), Some("Game A"));
    assert_eq!(games[0].path, lib1.join("steamapps/common/GameA"));
    assert_eq!(games[1].app_id, "20");
    assert_eq!(games[1].path, lib2.join("steamapps/common/GameB"));

    // No libraryfolders.vdf -> fallback to the single steamapps folder, no
    // installdir existence check, no dedup.
    let root2 = tmp.path().join("steam2");
    let apps = root2.join("steamapps");
    write_file(
        &apps.join("appmanifest_30.acf"),
        b"\"AppState\"\n{\n \"appid\" \"30\"\n \"name\" \"Fallback\"\n \"installdir\" \"NotThere\"\n}\n",
    );
    let games = scan_games(&root2, &apps);
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].app_id, "30");
    assert_eq!(games[0].path, apps.join("common/NotThere"));
}

#[test]
fn resolve_game_name_paths() {
    let tmp = TempDir::new("gs-name");
    let game = tmp.path().join("steamapps/common/GameDir");
    fs::create_dir_all(&game).unwrap();
    let none = |_: i64| None;
    assert_eq!(
        resolve_game_name("  Explicit  ", "730", &game, &none),
        "Explicit"
    );
    assert_eq!(resolve_game_name("", "0", &game, &none), "GameDir");
    assert_eq!(resolve_game_name("", "730", &game, &none), "Unknown");
    let store = |app: i64| (app == 730).then(|| "  Store Name  ".to_string());
    assert_eq!(resolve_game_name("", "730", &game, &store), "Store Name");

    write_file(
        &tmp.path().join("steamapps/appmanifest_730.acf"),
        b"\"AppState\"\n{\n \"name\" \"ACF Name\"\n}\n",
    );
    assert_eq!(resolve_game_name("", "730", &game, &store), "ACF Name");
    write_file(
        &tmp.path().join("steamapps/appmanifest_730.acf"),
        b"\"AppState\"\n{\n \"name\" \"\"\n}\n",
    );
    assert_eq!(resolve_game_name("", "730", &game, &store), "Store Name");
}

#[test]
fn pics_helpers_extract_windows_execs_and_dlc_ids() {
    let info = json!({
        "apps": {"730": {
            "config": {"launch": {
                "0": {"executable": "g.exe", "config": {"oslist": "windows"}},
                "1": {"executable": "l.sh", "config": {"oslist": "linux"}},
                "2": {"executable": "w2.exe", "config": {"oslist": "Windows"}},
                "3": {"executable": "none.exe"}
            }},
            "extended": {"listofdlc": "100, 200, abc, ,300"}
        }}
    });
    assert_eq!(windows_launch_execs(&info, 730), vec!["g.exe".to_string()]);
    assert!(windows_launch_execs(&json!({}), 730).is_empty());
    assert_eq!(
        sff_core::game_specific::pics_dlc_ids(&info, 730),
        vec![100, 200, 300]
    );
    assert!(sff_core::game_specific::pics_dlc_ids(&json!({}), 730).is_empty());
}

#[test]
fn crack_dll_core_swaps_backs_up_and_marks_save_dir() {
    let tmp = TempDir::new("gs-crack");
    let game = tmp.path().join("game");
    let dll = game.join("steam_api.dll");
    write_file(&dll, b"orig-dll");
    let gbe = tmp.path().join("gbe_fork");
    write_file(&gbe.join("steam_api.dll"), b"gbe-dll");
    let saves = tmp.path().join("GSE Saves");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    assert!(crack_dll_core("730", &dll, &gbe, &saves, &log));
    assert_eq!(
        fs::read(game.join("OG_steam_api.dll")).unwrap(),
        b"orig-dll"
    );
    assert_eq!(fs::read(&dll).unwrap(), b"gbe-dll");
    assert_eq!(fs::read(game.join("steam_appid.txt")).unwrap(), b"730");
    assert!(saves.join("730").is_dir());
    let logged = logs.borrow().clone();
    assert!(logged.iter().any(|line| line == "DLL has not been cracked"));
    assert!(
        logged
            .iter()
            .any(|line| *line == format!("Save data: {}", saves.join("730").display()))
    );

    // Replacing an existing OG_ backup.
    write_file(&game.join("OG_steam_api.dll"), b"older");
    assert!(!crack_dll_core("730", &dll, &gbe, &saves, &log));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "DLL already cracked.")
    );

    // Missing Goldberg DLL.
    write_file(&dll, b"other");
    let missing_gbe = tmp.path().join("no-gbe");
    fs::create_dir_all(&missing_gbe).unwrap();
    logs.borrow_mut().clear();
    assert!(!crack_dll_core("730", &dll, &missing_gbe, &saves, &log));
    assert_eq!(fs::read(&dll).unwrap(), b"other");
    assert!(logs.borrow()[0].starts_with("Goldberg DLL not found:"));
}

#[test]
fn steamless_validation_command_and_failure_messages() {
    let tmp = TempDir::new("gs-steamless");
    let missing = tmp.path().join("missing.exe");
    assert_eq!(
        validate_steamless_exe(&missing),
        Err(format!("Steamless: file not found — {}", missing.display()))
    );
    let txt = tmp.path().join("game.txt");
    write_file(&txt, b"hi");
    assert_eq!(
        validate_steamless_exe(&txt),
        Err(
            "Steamless: 'game.txt' is not a .exe file. Pick the game's main executable (the one Steam launches)."
                .to_string()
        )
    );
    let not_pe = tmp.path().join("fake.exe");
    write_file(&not_pe, b"ZZnotpe");
    assert_eq!(
        validate_steamless_exe(&not_pe),
        Err(
            "Steamless: 'fake.exe' is not a Windows PE binary (no MZ header). The file is corrupted or not actually an exe."
                .to_string()
        )
    );
    let pe = tmp.path().join("real.exe");
    write_file(&pe, b"MZrest");
    assert_eq!(validate_steamless_exe(&pe), Ok(()));

    let cmd = steamless_command(
        &["dotnet".to_string()],
        Path::new("/tools/Steamless.CLI.dll"),
        &pe,
    );
    assert_eq!(cmd[0], "dotnet");
    assert_eq!(cmd[1], "/tools/Steamless.CLI.dll");
    assert_eq!(&cmd[2..5], &["--exp", "--realign", "--recalcchecksum"]);
    assert!(cmd[5].ends_with("real.exe"));
    assert_eq!(
        steamless_backup_path(&pe)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap(),
        "real.exe.steamlocked.bak"
    );
    assert_eq!(
        classify_steamless_failure(
            "Invalid input file given",
            "",
            "game.exe",
            "game.exe.unpacked.exe"
        ),
        "Steamless rejected 'game.exe' as an invalid input file. This usually means the exe is not a Steam-DRM-wrapped binary, or it has been packed by something other than SteamStub. Pick the game's main launcher exe and try again."
    );
    assert!(
        classify_steamless_failure(
            "",
            "All unpackers failed",
            "game.exe",
            "game.exe.unpacked.exe"
        )
        .contains("none of the bundled unpackers can handle this wrapper variant")
    );
    assert_eq!(
        classify_steamless_failure("nothing", "", "game.exe", "game.exe.unpacked.exe"),
        "Steamless did not produce game.exe.unpacked.exe. The exe is either not Steam-DRM-wrapped, or it uses a wrapper variant Steamless cannot unpack yet."
    );
}

#[test]
fn commit_unpacked_swaps_and_cleans_backup() {
    let tmp = TempDir::new("gs-commit");
    let game = tmp.path().join("game");
    write_file(&game.join("game.exe"), b"wrapped");
    write_file(&game.join("game.exe.unpacked.exe"), b"unpacked");
    let result = commit_unpacked(&game.join("game.exe"), "Successfully unpacked file!");
    assert_eq!(
        result,
        Ok("Steamless: unpacked game.exe. Original saved as game.exe.steamlocked.bak.".to_string())
    );
    assert_eq!(fs::read(game.join("game.exe")).unwrap(), b"unpacked");
    assert_eq!(
        fs::read(game.join("game.exe.steamlocked.bak")).unwrap(),
        b"wrapped"
    );
    assert!(!game.join("game.exe.unpacked.exe").exists());

    // No success marker -> no swap.
    write_file(&game.join("game.exe"), b"wrapped2");
    write_file(&game.join("game.exe.unpacked.exe"), b"unpacked2");
    assert_eq!(
        commit_unpacked(&game.join("game.exe"), "nothing happened"),
        Err(
            "Steamless did not produce game.exe.unpacked.exe. The exe is either not Steam-DRM-wrapped, or it uses a wrapper variant Steamless cannot unpack yet."
                .to_string()
        )
    );
    assert_eq!(fs::read(game.join("game.exe")).unwrap(), b"wrapped2");
}

#[test]
fn gen_emu_postprocess_copy_helpers() {
    let tmp = TempDir::new("gs-copy");
    let backup = tmp.path().join("backup/730");
    write_file(&backup.join("stats.bin"), b"one");
    write_file(&backup.join("achievements.bin"), b"two");
    write_file(&backup.join("ignore.txt"), b"x");
    let stats = tmp.path().join("appcache/stats");
    fs::create_dir_all(&stats).unwrap();
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    assert_eq!(copy_stats_bins(&backup, &stats, &log), 2);
    assert_eq!(fs::read(stats.join("stats.bin")).unwrap(), b"one");
    assert_eq!(fs::read(stats.join("achievements.bin")).unwrap(), b"two");
    assert!(!stats.join("ignore.txt").exists());
    assert_eq!(
        copy_stats_bins(&tmp.path().join("missing"), &stats, &log),
        0
    );

    let src = tmp.path().join("UserGameStats_template.bin");
    write_file(&src, b"template");
    let dst = user_stats_dst_path(&stats, "12345", "730");
    assert_eq!(dst, stats.join("UserGameStats_12345_730.bin"));
    logs.borrow_mut().clear();
    assert!(copy_user_stats(&src, &dst, &log));
    assert_eq!(fs::read(&dst).unwrap(), b"template");
    let logged = logs.borrow().clone();
    assert!(
        logged
            .iter()
            .any(|line| line == &format!("{} copied to {}", src.display(), dst.display()))
    );
    write_file(&dst, b"existing");
    logs.borrow_mut().clear();
    assert!(!copy_user_stats(&src, &dst, &log));
    assert_eq!(fs::read(&dst).unwrap(), b"existing");
    assert_eq!(
        logs.borrow().as_slice(),
        &["UserGameStats_12345_730.bin already exists. Skipping this step.".to_string()]
    );

    let settings_src = tmp.path().join("out/steam_settings");
    write_file(&settings_src.join("configs.app.ini"), b"new");
    write_file(&settings_src.join("sub/languages.txt"), b"english");
    let settings_dst = tmp.path().join("game/steam_settings");
    write_file(&settings_dst.join("keep.txt"), b"keep");
    write_file(&settings_dst.join("configs.app.ini"), b"old");
    copy_steam_settings(&settings_src, &settings_dst, &log);
    assert_eq!(
        fs::read(settings_dst.join("configs.app.ini")).unwrap(),
        b"new"
    );
    assert_eq!(
        fs::read(settings_dst.join("sub/languages.txt")).unwrap(),
        b"english"
    );
    assert_eq!(fs::read(settings_dst.join("keep.txt")).unwrap(), b"keep");
    assert!(logs.borrow().iter().any(|line| line
        == &format!(
            "{} copied to {}",
            settings_src.display(),
            settings_dst.display()
        )));
}

#[test]
fn find_steam_dlls_recursively() {
    let tmp = TempDir::new("gs-dlls");
    let game = tmp.path().join("game");
    write_file(&game.join("steam_api.dll"), b"x");
    write_file(&game.join("steam_api64.dll"), b"x");
    write_file(&game.join("sub/steam_api_o.dll"), b"x");
    write_file(&game.join("sub/other.dll"), b"x");
    write_file(&game.join("deep/bin/steam_api.dll"), b"x");
    assert_eq!(
        find_steam_dlls(&game),
        vec![
            game.join("deep/bin/steam_api.dll"),
            game.join("steam_api.dll"),
            game.join("steam_api64.dll"),
            game.join("sub/steam_api_o.dll"),
        ]
    );
}

#[test]
fn run_gen_emu_copies_stats_and_settings_and_passes_env() {
    let tmp = TempDir::new("gen-emu");
    let root = tmp.path().join("app");
    let steam = tmp.path().join("steam");
    let dst_settings = tmp.path().join("game").join("steam_settings");
    let tools = root
        .join("third_party")
        .join("gbe_fork_tools")
        .join("generate_emu_config");
    write_file(&tools.join("backup").join("730").join("stats.bin"), b"bin");
    write_file(
        &tools
            .join("output")
            .join("730")
            .join("steam_settings")
            .join("configs.main.ini"),
        b"cfg",
    );
    write_file(
        &root.join("static").join("UserGameStats_steamid_appid.bin"),
        b"userstats",
    );
    let calls = RefCell::new(Vec::new());
    let run = |argv: &[String], cwd: &Path, env: &[(String, String)]| -> Result<i32, String> {
        calls
            .borrow_mut()
            .push((argv.to_vec(), cwd.to_path_buf(), env.to_vec()));
        Ok(0)
    };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let ctx = GenEmuContext {
        root: &root,
        steam_root: &steam,
        app_id: "730",
        mode: GenEmuMode::All,
        dst_steam_settings_folder: Some(&dst_settings),
        username: "bob",
        password: "secret",
        steam32_id: "12345",
        inherited_env: &[("PATH".to_string(), "/usr/bin".to_string())],
        run: &run,
        log: &log,
    };
    run_gen_emu_with(&ctx).unwrap();
    let calls = calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].0,
        vec![
            tools.join("generate_emu_config.exe").display().to_string(),
            "-clean".to_string(),
            "730".to_string()
        ]
    );
    assert_eq!(calls[0].1, tools);
    assert!(
        calls[0]
            .2
            .iter()
            .any(|(k, v)| k == "GSE_CFG_USERNAME" && v == "bob")
    );
    assert!(
        calls[0]
            .2
            .iter()
            .any(|(k, v)| k == "GSE_CFG_PASSWORD" && v == "secret")
    );
    assert!(
        steam
            .join("appcache")
            .join("stats")
            .join("stats.bin")
            .exists()
    );
    assert!(
        steam
            .join("appcache")
            .join("stats")
            .join("UserGameStats_12345_730.bin")
            .exists()
    );
    assert_eq!(
        fs::read(dst_settings.join("configs.main.ini")).unwrap(),
        b"cfg"
    );
    drop(calls);

    let err_ctx = GenEmuContext {
        dst_steam_settings_folder: None,
        mode: GenEmuMode::SteamSettings,
        ..ctx_with_none(&root, &steam, &run, &log)
    };
    let err = run_gen_emu_with(&err_ctx).unwrap_err();
    assert!(err.contains("dst_steam_settings_folder"), "{err}");
}

fn ctx_with_none<'a>(
    root: &'a Path,
    steam: &'a Path,
    run: GenEmuRunner<'a>,
    log: &'a dyn Fn(&str),
) -> GenEmuContext<'a> {
    GenEmuContext {
        root,
        steam_root: steam,
        app_id: "730",
        mode: GenEmuMode::SteamSettings,
        dst_steam_settings_folder: None,
        username: "bob",
        password: "secret",
        steam32_id: "12345",
        inherited_env: &[],
        run,
        log,
    }
}

#[test]
fn game_choice_parses_labels_and_dispatch_covers_every_action() {
    assert_eq!(GameChoice::parse("CRACK_GAME"), Some(GameChoice::CrackGame));
    assert_eq!(GameChoice::parse("remove drm"), Some(GameChoice::RemoveDrm));
    assert_eq!(GameChoice::parse("DLC CHECK"), Some(GameChoice::DlcCheck));
    assert_eq!(
        GameChoice::parse("multiplayer_fix"),
        Some(GameChoice::MultiplayerFix)
    );
    assert_eq!(GameChoice::parse("crack-fix"), Some(GameChoice::CrackFix));
    assert_eq!(
        GameChoice::parse("manage_dlc_unlockers"),
        Some(GameChoice::ManageDlcUnlockers)
    );
    assert_eq!(GameChoice::parse("nope"), None);
    assert_eq!(GameChoice::all().len(), 6);

    let game = Path::new("/games/Test");
    let log = |_: &str| {};
    let record = RefCell::new(Vec::new());
    let find_dll = |_: &Path| vec![PathBuf::from("/games/Test/steam_api64.dll")];
    let choose_dll = |choices: &[PathBuf]| choices.first().cloned();
    let crack = |app: &str, dll: &Path| {
        record
            .borrow_mut()
            .push(format!("crack:{app}:{}", dll.display()));
        true
    };
    let remove_drm = |app: &str, _: &Path| {
        record.borrow_mut().push(format!("drm:{app}"));
        Ok((true, "Steamless done".to_string()))
    };
    let dlc_check = |app: &str| {
        record.borrow_mut().push(format!("dlc:{app}"));
        true
    };
    let multiplayer = |app: &str, _: &Path| {
        record.borrow_mut().push(format!("mp:{app}"));
        true
    };
    let crack_fix = |app: &str, _: &Path| {
        record.borrow_mut().push(format!("fix:{app}"));
        (true, "Crack applied".to_string())
    };
    let unlockers = |app: &str, _: &Path| {
        record.borrow_mut().push(format!("unlockers:{app}"));
        true
    };
    let ctx = GameDispatchContext {
        find_dll: &find_dll,
        choose_dll: &choose_dll,
        crack_game: &crack,
        remove_drm: &remove_drm,
        dlc_check: &dlc_check,
        multiplayer_fix: &multiplayer,
        crack_fix: &crack_fix,
        manage_dlc_unlockers: &unlockers,
        log: &log,
    };
    for choice in GameChoice::all() {
        let outcome = dispatch_game_choice("730", game, choice, &ctx);
        assert!(outcome.success, "{choice:?} should succeed");
        assert_eq!(outcome.choice, choice);
    }
    let recorded = record.borrow();
    assert!(
        recorded
            .iter()
            .any(|line| line == "crack:730:/games/Test/steam_api64.dll")
    );
    assert!(recorded.iter().any(|line| line == "drm:730"));
    assert!(recorded.iter().any(|line| line == "dlc:730"));
    assert!(recorded.iter().any(|line| line == "mp:730"));
    assert!(recorded.iter().any(|line| line == "fix:730"));
    assert!(recorded.iter().any(|line| line == "unlockers:730"));

    let no_dll = |_: &Path| Vec::new();
    let ctx_no_dll = GameDispatchContext {
        find_dll: &no_dll,
        ..ctx
    };
    let outcome = dispatch_game_choice("730", game, GameChoice::CrackGame, &ctx_no_dll);
    assert!(!outcome.success);
    assert!(
        outcome
            .message
            .unwrap_or_default()
            .contains("Could not find steam_api DLL")
    );

    let bad = dispatch_game_choice("", game, GameChoice::DlcCheck, &ctx);
    assert!(!bad.success);
    assert_eq!(
        bad.message.as_deref(),
        Some("Error: Game has no App ID. The ACF file may be corrupted.")
    );
}
