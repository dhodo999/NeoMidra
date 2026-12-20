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

//! Tests for the Goldberg DLL applier (port of
//! `sff/game/fix_game/goldberg_applier.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use common::TempDir;
use sff_core::goldberg_applier::{
    GoldbergApplier, coldclient_loader_ini, coldloader_ini, detect_game_bitness, detect_steam_api,
    detect_steam_api_linux, find_main_binary_linux_with, find_main_exe, generate_interfaces_file,
    is_exe_64bit, retry_copy, scan_interfaces,
};

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

fn pe_exe(machine: u16) -> Vec<u8> {
    let mut bytes = vec![0u8; 0x90];
    bytes[0..2].copy_from_slice(b"MZ");
    bytes[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    bytes[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
    bytes
}

#[test]
fn detect_steam_api_and_main_exe_filters() {
    let tmp = TempDir::new("gbe-detect");
    let game = tmp.path().join("game");
    write_file(&game.join("steam_api.dll"), b"api32");
    write_file(&game.join("bin/steam_api64.dll"), b"api64");
    write_file(&game.join("game.exe"), &pe_exe(0x8664));
    write_file(&game.join("steamclient_loader_x64.exe"), &vec![0u8; 4000]);
    write_file(&game.join("UnityCrashHandler64.exe"), &vec![0u8; 3000]);
    write_file(&game.join("helper.exe"), &vec![0u8; 2500]);
    write_file(&game.join("sub/game.unpacked.exe"), &vec![0u8; 5000]);
    write_file(
        &game.join(".steamidra_exe_backups/game.exe"),
        &vec![0u8; 6000],
    );

    let (has_32, has_64, paths) = detect_steam_api(&game);
    assert!(has_32 && has_64);
    assert_eq!(
        paths,
        vec![game.join("steam_api.dll"), game.join("bin/steam_api64.dll")]
    );
    assert_eq!(find_main_exe(&game), Some(game.join("game.exe")));
    assert_eq!(find_main_exe(&tmp.path().join("empty")), None);
}

#[test]
fn pe_header_and_bitness_signals() {
    let tmp = TempDir::new("gbe-bitness");
    let game = tmp.path().join("game");
    let exe64 = game.join("game64.exe");
    let exe32 = game.join("game32.exe");
    write_file(&exe64, &pe_exe(0x8664));
    write_file(&exe32, &pe_exe(0x014C));
    write_file(&game.join("arm.exe"), &pe_exe(0xAA64));
    write_file(&game.join("bad_mz.exe"), b"ZZ");
    let mut bad_sig = pe_exe(0x8664);
    bad_sig[0x80..0x84].copy_from_slice(b"PX\0\0");
    write_file(&game.join("bad_sig.exe"), &bad_sig);

    assert!(is_exe_64bit(&exe64));
    assert!(!is_exe_64bit(&exe32));
    assert!(is_exe_64bit(&game.join("arm.exe")));
    assert!(!is_exe_64bit(&game.join("bad_mz.exe")));
    assert!(!is_exe_64bit(&game.join("bad_sig.exe")));
    assert!(!is_exe_64bit(&game.join("missing.exe")));

    // DLL presence beats exe headers.
    write_file(&game.join("steam_api64.dll"), b"x");
    assert!(detect_game_bitness(&game, Some(&exe32)));
    let only32 = tmp.path().join("only32");
    write_file(&only32.join("sub/steam_api.dll"), b"x");
    assert!(!detect_game_bitness(&only32, Some(&exe64)));

    // Neither DLL: use the PE header, default to 64-bit without any exe.
    let no_dlls = tmp.path().join("nodlls");
    write_file(&no_dlls.join("game32.exe"), &pe_exe(0x014C));
    assert!(!detect_game_bitness(&no_dlls, Some(&exe32)));
    write_file(&no_dlls.join("game64.exe"), &pe_exe(0x8664));
    assert!(detect_game_bitness(&no_dlls, Some(&exe64)));
    assert!(detect_game_bitness(&tmp.path().join("missing"), None));
}

#[test]
fn scan_interfaces_and_generate_file() {
    let tmp = TempDir::new("gbe-ifaces");
    let dll = tmp.path().join("steam_api.dll");
    write_file(
        &dll,
        b"junkSteamUser021junk SteamFriends017 SteamUser02 SteamUser021 SteamUser021",
    );
    assert_eq!(
        scan_interfaces(&dll),
        vec!["SteamFriends017".to_string(), "SteamUser021".to_string()]
    );
    let settings = tmp.path().join("steam_settings");
    assert!(generate_interfaces_file(&dll, &settings));
    assert_eq!(
        fs::read_to_string(settings.join("steam_interfaces.txt")).unwrap(),
        "SteamFriends017\nSteamUser021\n"
    );
    let empty = tmp.path().join("plain.dll");
    write_file(&empty, b"nothing here");
    let settings2 = tmp.path().join("steam_settings2");
    assert!(!generate_interfaces_file(&empty, &settings2));
    assert!(!settings2.join("steam_interfaces.txt").exists());
    assert!(scan_interfaces(&tmp.path().join("missing.dll")).is_empty());
}

#[test]
fn apply_replaces_dlls_backs_up_and_scans_interfaces() {
    let tmp = TempDir::new("gbe-apply");
    let game = tmp.path().join("game");
    let cache = tmp.path().join("cache");
    write_file(&game.join("steam_api.dll"), b"orig32-SteamUser021-more");
    write_file(
        &game.join("bin/steam_api64.dll"),
        b"orig64-SteamUser022-more",
    );
    write_file(&cache.join("steam_api.dll"), b"goldberg32");
    write_file(&cache.join("steam_api64.dll"), b"goldberg64");
    let applier = GoldbergApplier::new(&cache, &tmp.path().join("third_party"));
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let (ok, message) = applier.apply(&game, &log);
    assert!(ok);
    assert_eq!(message, "Applied Goldberg to 2 DLL(s)");
    assert_eq!(fs::read(game.join("steam_api.dll")).unwrap(), b"goldberg32");
    assert_eq!(
        fs::read(game.join("bin/steam_api64.dll")).unwrap(),
        b"goldberg64"
    );
    assert_eq!(
        fs::read(game.join("steam_api.dll.bak")).unwrap(),
        b"orig32-SteamUser021-more"
    );
    assert_eq!(
        fs::read(game.join("bin/steam_api64.dll.bak")).unwrap(),
        b"orig64-SteamUser022-more"
    );
    // Each DLL scan overwrites the file, so the last processed DLL wins.
    assert_eq!(
        fs::read_to_string(game.join("steam_settings/steam_interfaces.txt")).unwrap(),
        "SteamUser022\n"
    );
    // Second run keeps the original backup rather than overwriting it.
    let (ok, _) = applier.apply(&game, &log);
    assert!(ok);
    assert_eq!(
        fs::read(game.join("steam_api.dll.bak")).unwrap(),
        b"orig32-SteamUser021-more"
    );
    {
        let logged = logs.borrow();
        assert!(
            logged
                .iter()
                .any(|line| line == "Backed up steam_api.dll → steam_api.dll.bak")
        );
        assert!(
            logged
                .iter()
                .any(|line| line == "✓ Replaced steam_api.dll with Goldberg")
        );
    }

    // Missing cached DLL and no steam_api at all.
    let partial_cache = tmp.path().join("cache32");
    write_file(&partial_cache.join("steam_api.dll"), b"only32");
    let partial = GoldbergApplier::new(&partial_cache, &tmp.path().join("third_party"));
    let game2 = tmp.path().join("game2");
    write_file(&game2.join("steam_api64.dll"), b"orig");
    let (ok, message) = partial.apply(&game2, &log);
    assert!(!ok);
    assert_eq!(message, "No DLLs were replaced");
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Cached steam_api64.dll not found — run Goldberg update first")
    );
    let (ok, message) = partial.apply(&tmp.path().join("nodlls-game"), &log);
    assert!(!ok);
    assert_eq!(message, "No steam_api DLLs found in game directory");
}

#[test]
fn apply_linux_replaces_so_files_and_reports_errors() {
    let tmp = TempDir::new("gbe-apply-linux");
    let game = tmp.path().join("game");
    let cache = tmp.path().join("cache");
    write_file(&game.join("libsteam_api.so"), b"orig-SteamClient020");
    write_file(&cache.join("libsteam_api.so"), b"goldberg-so");
    let applier = GoldbergApplier::new(&cache, &tmp.path().join("third_party"));
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    assert!(detect_steam_api_linux(&game).len() == 1);
    let (ok, message) = applier.apply_linux(&game, &log);
    assert!(ok);
    assert_eq!(message, "Applied Goldberg (.so) to 1 file(s)");
    assert_eq!(
        fs::read(game.join("libsteam_api.so")).unwrap(),
        b"goldberg-so"
    );
    assert_eq!(
        fs::read(game.join("libsteam_api.so.bak")).unwrap(),
        b"orig-SteamClient020"
    );
    assert_eq!(
        fs::read_to_string(game.join("steam_settings/steam_interfaces.txt")).unwrap(),
        "SteamClient020\n"
    );

    let (ok, message) = applier.apply_linux(&tmp.path().join("empty"), &log);
    assert!(!ok);
    assert_eq!(message, "No libsteam_api.so found in game directory");
    let no_cache = GoldbergApplier::new(
        &tmp.path().join("no-cache"),
        &tmp.path().join("third_party"),
    );
    let (ok, message) = no_cache.apply_linux(&game, &log);
    assert!(!ok);
    assert_eq!(
        message,
        "Cached libsteam_api.so not found — run Goldberg update first"
    );
}

#[test]
fn find_main_binary_linux_uses_elf_magic_and_exec_bit() {
    let tmp = TempDir::new("gbe-linux-exe");
    let game = tmp.path().join("game");
    let elf = |size: usize| {
        let mut bytes = vec![0u8; size];
        bytes[0..4].copy_from_slice(b"\x7fELF");
        bytes
    };
    write_file(&game.join("sub/game"), &elf(500));
    write_file(&game.join("bigger_but_not_exec"), &elf(900));
    write_file(&game.join("helper"), &elf(800));
    write_file(&game.join("helper2"), &elf(700));
    write_file(&game.join("not_elf"), b"plain text file here");
    write_file(&game.join("script.sh"), &elf(600));
    write_file(&game.join("libsteam_api.so"), &elf(550));

    let exec = |path: &Path| path.file_name().unwrap() != "bigger_but_not_exec";
    let found = find_main_binary_linux_with(&game, &exec);
    assert_eq!(found, Some(game.join("sub/game")));
    assert_eq!(
        find_main_binary_linux_with(&tmp.path().join("empty"), &exec),
        None
    );
}

#[test]
fn coldclient_loader_ini_and_deploy_flow() {
    let tmp = TempDir::new("gbe-coldclient");
    let game = tmp.path().join("game");
    let cache = tmp.path().join("cache");
    let third_party = tmp.path().join("third_party");
    write_file(&game.join("game.exe"), &pe_exe(0x8664));
    write_file(&game.join("steam_api.dll"), b"goldberg32");
    write_file(&game.join("steam_api.dll.bak"), b"orig32");
    write_file(&game.join("steam_api64.dll"), b"orig64-SteamUser022");
    write_file(&cache.join("steamclient.dll"), b"sc32");
    write_file(&cache.join("steamclient64.dll"), b"sc64");
    write_file(&cache.join("steamclient_loader_x64.exe"), b"loader64");
    write_file(&cache.join("steamclient_extra_x64.dll"), b"extra64");
    write_file(&third_party.join("steamstub_x64.dll"), b"stub64");
    write_file(&third_party.join("GameOverlayRenderer64.dll"), b"gor64");
    let applier = GoldbergApplier::new(&cache, &third_party);
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    let (ok, message) = applier.deploy_coldclient_loader(&game, "730", &log);
    assert!(ok);
    assert_eq!(
        message,
        "ColdClient loader deployed — run steamclient_loader_x64.exe to start the game"
    );
    // Previous regular install restored before ColdClient deployment.
    assert_eq!(fs::read(game.join("steam_api.dll")).unwrap(), b"orig32");
    assert!(!game.join("steam_api.dll.bak").exists());
    assert_eq!(fs::read(game.join("steamclient.dll")).unwrap(), b"sc32");
    assert_eq!(fs::read(game.join("steamclient64.dll")).unwrap(), b"sc64");
    assert_eq!(
        fs::read(game.join("steamclient_loader_x64.exe")).unwrap(),
        b"loader64"
    );
    assert_eq!(
        fs::read(game.join("extra_dlls/steamclient_extra_x64.dll")).unwrap(),
        b"extra64"
    );
    assert_eq!(
        fs::read(game.join("extra_dlls/steamstub_x64.dll")).unwrap(),
        b"stub64"
    );
    assert_eq!(
        fs::read(game.join("GameOverlayRenderer64.dll")).unwrap(),
        b"gor64"
    );
    let ini = fs::read_to_string(game.join("ColdClientLoader.ini")).unwrap();
    assert_eq!(ini, coldclient_loader_ini("game.exe", "730"));
    assert_eq!(
        fs::read_to_string(game.join("steam_settings/steam_interfaces.txt")).unwrap(),
        "SteamUser022\n"
    );

    // Missing main exe.
    let (ok, message) = applier.deploy_coldclient_loader(&tmp.path().join("empty"), "730", &log);
    assert!(!ok);
    assert_eq!(message, "Could not find main game executable");

    // Missing loader in cache.
    let no_loader = GoldbergApplier::new(&tmp.path().join("no-cache"), &third_party);
    let game2 = tmp.path().join("game2");
    write_file(&game2.join("game.exe"), &pe_exe(0x8664));
    let (ok, message) = no_loader.deploy_coldclient_loader(&game2, "730", &log);
    assert!(!ok);
    assert_eq!(message, "steamclient_loader_x64.exe not found in cache");
}

#[test]
fn coldloader_dll_deploy_and_restore() {
    let tmp = TempDir::new("gbe-coldloader");
    let game = tmp.path().join("game");
    let cache = tmp.path().join("cache");
    let third_party = tmp.path().join("third_party");
    write_file(&game.join("game.exe"), &pe_exe(0x8664));
    write_file(&game.join("steam_api64.dll"), b"orig64");
    write_file(&cache.join("steamclient64.dll"), b"sc64");
    write_file(
        &third_party.join("coldloader/coldloader_x64.dll"),
        b"cold64",
    );
    write_file(&third_party.join("coldloader/version_x64.dll"), b"proxy64");
    let applier = GoldbergApplier::new(&cache, &third_party);
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    let (ok, message) = applier.apply_coldloader_dll(&game, "730", &log);
    assert!(ok);
    assert_eq!(
        message,
        "ColdLoader DLL deployed — game loads Goldberg automatically via DLL proxy"
    );
    assert_eq!(fs::read(game.join("coldloader.dll")).unwrap(), b"cold64");
    assert_eq!(fs::read(game.join("version.dll")).unwrap(), b"proxy64");
    assert_eq!(fs::read(game.join("steamclient64.dll")).unwrap(), b"sc64");
    assert_eq!(
        fs::read_to_string(game.join("coldloader.ini")).unwrap(),
        coldloader_ini("730", "steamclient64.dll")
    );
    assert_eq!(
        fs::read_to_string(game.join("steam_settings/steam_appid.txt")).unwrap(),
        "730"
    );
    let missing = GoldbergApplier::new(&cache, &tmp.path().join("no-third-party"));
    let (ok, message) = missing.apply_coldloader_dll(&game, "730", &log);
    assert!(!ok);
    assert_eq!(
        message,
        "coldloader.dll not found in third_party/coldloader/"
    );

    // Restore: backups, settings, coldclient files, extra_dlls, small proxies.
    write_file(&game.join("steam_api.dll"), b"goldberg32");
    write_file(&game.join("steam_api.dll.bak"), b"orig32");
    write_file(&game.join("extra_dlls/x.dll"), b"x");
    write_file(&game.join("winmm.dll"), &vec![1u8; 600_000]);
    write_file(&game.join("version.dll"), b"proxy");
    write_file(&game.join("winhttp.dll"), b"unrelated");
    write_file(&game.join("game.exe.steamstub.bak"), b"stub-bak");
    let (ok, message) = applier.restore(&game, &log);
    assert!(ok);
    assert_eq!(message, "Restored 1 file(s)");
    assert_eq!(fs::read(game.join("steam_api.dll")).unwrap(), b"orig32");
    assert!(!game.join("steam_api.dll.bak").exists());
    assert!(!game.join("steam_settings").exists());
    assert!(!game.join("ColdClientLoader.ini").exists());
    assert!(!game.join("coldloader.ini").exists());
    assert!(!game.join("coldloader.dll").exists());
    assert!(!game.join("steamclient64.dll").exists());
    assert!(!game.join("extra_dlls").exists());
    assert!(!game.join("version.dll").exists());
    assert!(game.join("winmm.dll").exists());
    assert!(game.join("winhttp.dll").exists());
    assert!(game.join("game.exe.steamstub.bak").exists());

    let empty_game = tmp.path().join("empty-game");
    fs::create_dir_all(&empty_game).unwrap();
    let (ok, message) = applier.restore(&empty_game, &log);
    assert!(ok);
    assert_eq!(message, "No backups to restore");
}

#[test]
fn retry_copy_succeeds_and_reports_locked_targets() {
    let tmp = TempDir::new("gbe-retry");
    let source = tmp.path().join("src.dll");
    write_file(&source, b"data");
    let target = tmp.path().join("dst.dll");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    retry_copy(&source, &target, "copy", 4, Some(&log)).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"data");
    assert!(logs.borrow().is_empty());

    // A directory target always fails; with two attempts it logs one retry.
    let blocked = tmp.path().join("blocked");
    fs::create_dir_all(&blocked).unwrap();
    let result = retry_copy(&source, &blocked, "replacement of test.dll", 2, Some(&log));
    assert!(result.is_err());
    let logged = logs.borrow();
    assert_eq!(logged.len(), 1);
    assert!(logged[0].contains("retrying replacement of test.dll in 0.1s..."));
}
