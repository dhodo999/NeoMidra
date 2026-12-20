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

//! Tests for the SteamAutoCrack wrapper helpers (port of
//! `sff/game/steamauto.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use common::TempDir;
use serde_json::{Value, json};
use sff_core::settings::SettingsStore;
use sff_core::steamauto::{
    EXE_PATHS, SteamautoOutput, SteamautoRunContext, clean_legacy_cli_config,
    ensure_config_has_api_key, get_steamauto_cli_path_with, load_base_config, run_steamauto_with,
    snapshot_executables, verify_and_restore, write_run_config,
};

const CLI_RELATIVE: &str = "third_party/SteamAutoCrack/cli/SteamAutoCrack.CLI.exe";

#[test]
fn cli_path_resolution_checks_meipass_then_root() {
    let tmp = TempDir::new("steamauto-path");
    let meipass = tmp.path().join("meipass");
    let root = tmp.path().join("root");
    assert_eq!(get_steamauto_cli_path_with(Some(&meipass), &root), None);

    let root_cli = root.join(EXE_PATHS[0]);
    fs::create_dir_all(root_cli.parent().unwrap()).unwrap();
    fs::write(&root_cli, b"cli").unwrap();
    assert_eq!(
        get_steamauto_cli_path_with(Some(&meipass), &root),
        Some(fs::canonicalize(&root_cli).unwrap())
    );

    let meipass_cli = meipass.join(EXE_PATHS[2]);
    fs::create_dir_all(meipass_cli.parent().unwrap()).unwrap();
    fs::write(&meipass_cli, b"cli2").unwrap();
    assert_eq!(
        get_steamauto_cli_path_with(Some(&meipass), &root),
        Some(fs::canonicalize(&meipass_cli).unwrap())
    );
    let _ = CLI_RELATIVE;
}

#[test]
fn snapshot_and_restore_recovers_deleted_executables() {
    let tmp = TempDir::new("steamauto-snap");
    let game = tmp.path().join("game");
    fs::create_dir_all(game.join("sub")).unwrap();
    fs::write(game.join("a.exe"), b"alpha").unwrap();
    fs::write(game.join("b.exe"), b"beta").unwrap();
    fs::write(game.join("readme.txt"), b"text").unwrap();
    fs::write(game.join("sub").join("nested.exe"), b"nested").unwrap();

    let backups = snapshot_executables(&game).unwrap();
    let originals: Vec<String> = backups
        .keys()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(originals, vec!["a.exe", "b.exe"]);
    let backup_dir = game.join(".steamidra_exe_backups");
    assert_eq!(fs::read(backup_dir.join("a.exe")).unwrap(), b"alpha");

    fs::remove_file(game.join("a.exe")).unwrap();
    let messages: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| messages.borrow_mut().push(line.to_string());
    let restored = verify_and_restore(&backups, &log);
    assert_eq!(restored, 1);
    assert_eq!(fs::read(game.join("a.exe")).unwrap(), b"alpha");
    assert!(!backup_dir.exists());
    assert_eq!(
        messages.borrow()[0],
        "[SteaMidra] RESTORED a.exe — SteamAutoCrack removed it without producing a patched version."
    );

    // Original and backup both gone: warn without restoring.
    let backups = snapshot_executables(&game).unwrap();
    fs::remove_file(game.join("b.exe")).unwrap();
    fs::remove_file(game.join(".steamidra_exe_backups").join("b.exe")).unwrap();
    messages.borrow_mut().clear();
    let restored = verify_and_restore(&backups, &log);
    assert_eq!(restored, 0);
    assert!(
        messages
            .borrow()
            .iter()
            .any(|line| line.contains("WARNING: b.exe was removed and backup is also missing"))
    );
    assert!(!game.join(".steamidra_exe_backups").exists());
}

#[test]
fn clean_legacy_config_removes_bad_keys_and_list_items_preserving_order() {
    let input = json!({
        "Keep": 1,
        "Enable Debug Log.": true,
        "Nested": {"Enable Debug Log": 1, "Inner": "x"},
        "List": ["Enable Debug Log", "ok", {"Enable Debug Log.": 1, "Fine": 2}]
    });
    let cleaned = clean_legacy_cli_config(&input);
    let object = cleaned.as_object().unwrap();
    let keys: Vec<&str> = object.keys().map(String::as_str).collect();
    assert_eq!(keys, vec!["Keep", "Nested", "List"]);
    assert_eq!(cleaned["Nested"], json!({"Inner": "x"}));
    assert_eq!(cleaned["List"], json!(["ok", {"Fine": 2}]));
    assert_eq!(clean_legacy_cli_config(&json!("scalar")), json!("scalar"));
}

#[test]
fn load_base_config_tolerates_missing_and_invalid_files() {
    let tmp = TempDir::new("steamauto-base");
    let cli = tmp.path().join("cli");
    fs::create_dir_all(&cli).unwrap();
    assert!(load_base_config(&cli).is_empty());
    fs::write(cli.join("config.json"), "{broken").unwrap();
    assert!(load_base_config(&cli).is_empty());
    fs::write(cli.join("config.json"), "[1,2]").unwrap();
    assert!(load_base_config(&cli).is_empty());
    fs::write(
        cli.join("config.json"),
        r#"{"Enable Debug Log.": true, "Other": 1}"#,
    )
    .unwrap();
    let base = load_base_config(&cli);
    assert_eq!(base.len(), 1);
    assert_eq!(base["Other"], json!(1));
}

#[test]
fn ensure_config_has_api_key_uses_settings_then_default() {
    let tmp = TempDir::new("steamauto-key");
    let cli = tmp.path().join("cli");
    fs::create_dir_all(&cli).unwrap();
    let store = SettingsStore::new(tmp.path().join("settings.bin"), tmp.path().join("key.bin"));

    ensure_config_has_api_key(&cli, &store, "default-key");
    let written: Value =
        serde_json::from_str(&fs::read_to_string(cli.join("config.json")).unwrap()).unwrap();
    assert_eq!(
        written,
        json!({"EMUGameInfoConfigs": {"SteamWebAPIKey": "default-key"}})
    );

    store.set_hidden("steam_web_api_key", "custom-key").unwrap();
    fs::write(cli.join("config.json"), "{broken").unwrap();
    ensure_config_has_api_key(&cli, &store, "default-key");
    let written: Value =
        serde_json::from_str(&fs::read_to_string(cli.join("config.json")).unwrap()).unwrap();
    assert_eq!(
        written["EMUGameInfoConfigs"]["SteamWebAPIKey"],
        json!("custom-key")
    );

    // Existing key is preserved.
    fs::write(
        cli.join("config.json"),
        r#"{"EMUGameInfoConfigs": {"SteamWebAPIKey": "existing"}}"#,
    )
    .unwrap();
    ensure_config_has_api_key(&cli, &store, "default-key");
    let written: Value =
        serde_json::from_str(&fs::read_to_string(cli.join("config.json")).unwrap()).unwrap();
    assert_eq!(
        written["EMUGameInfoConfigs"]["SteamWebAPIKey"],
        json!("existing")
    );

    // Non-object EMUGameInfoConfigs is replaced.
    fs::write(cli.join("config.json"), r#"{"EMUGameInfoConfigs": "bad"}"#).unwrap();
    ensure_config_has_api_key(&cli, &store, "default-key");
    let written: Value =
        serde_json::from_str(&fs::read_to_string(cli.join("config.json")).unwrap()).unwrap();
    assert_eq!(
        written["EMUGameInfoConfigs"]["SteamWebAPIKey"],
        json!("custom-key")
    );
}

#[test]
fn write_run_config_handles_modes_and_fallback_dir() {
    let tmp = TempDir::new("steamauto-cfg");
    let cli = tmp.path().join("cli");
    let data = tmp.path().join("data");
    fs::create_dir_all(&cli).unwrap();
    let store = SettingsStore::new(tmp.path().join("settings.bin"), tmp.path().join("key.bin"));

    // Missing config and full mode -> None.
    assert_eq!(
        write_run_config(&cli, "full", &store, "key", Some(&data)),
        None
    );

    fs::write(
        cli.join("config.json"),
        r#"{"Enable Debug Log.": false, "ProcessConfigs": {"Unpack": false, "Keep": true}}"#,
    )
    .unwrap();
    let steamless = write_run_config(&cli, "steamless_only", &store, "key", Some(&data)).unwrap();
    assert_eq!(steamless, cli.join("config.steamless_only.json"));
    let written: Value = serde_json::from_str(&fs::read_to_string(&steamless).unwrap()).unwrap();
    assert_eq!(
        written["ProcessConfigs"],
        json!({
            "Unpack": true,
            "Keep": true,
            "GenerateEMUGameInfo": false,
            "GenerateEMUConfig": false,
            "ApplyEMU": false,
            "GenerateCrackOnly": false,
            "Restore": false
        })
    );
    assert!(written.get("Enable Debug Log.").is_none());
    assert_eq!(
        written["EMUGameInfoConfigs"]["SteamWebAPIKey"],
        json!("key")
    );

    let full = write_run_config(&cli, "full", &store, "key", Some(&data)).unwrap();
    assert_eq!(full, cli.join("config.steamidra.json"));
    let written: Value = serde_json::from_str(&fs::read_to_string(&full).unwrap()).unwrap();
    assert_eq!(
        written["ProcessConfigs"],
        json!({"Unpack": false, "Keep": true})
    );

    // Primary location blocked by a directory of the same name -> writable fallback.
    fs::remove_file(cli.join("config.steamidra.json")).unwrap();
    fs::create_dir_all(cli.join("config.steamidra.json")).unwrap();
    let fallback = write_run_config(&cli, "full", &store, "key", Some(&data)).unwrap();
    assert_eq!(
        fallback,
        data.join("sac_config").join("config.steamidra.json")
    );
    assert_eq!(
        fs::read_to_string(data.join("sac_config").join("config.json")).unwrap(),
        fs::read_to_string(cli.join("config.json")).unwrap()
    );
}

#[test]
fn run_steamauto_writes_config_runs_cli_and_detects_alias_crash() {
    let tmp = TempDir::new("steamauto-run");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("game.exe"), b"exe").unwrap();
    let cli_dir = tmp.path().join("cli");
    fs::create_dir_all(&cli_dir).unwrap();
    let cli = cli_dir.join("SteamAutoCrack.CLI.exe");
    fs::write(&cli, b"cli").unwrap();
    fs::write(
        cli_dir.join("config.json"),
        r#"{"ProcessConfigs":{"Unpack":true}}"#,
    )
    .unwrap();
    let settings = SettingsStore::new(tmp.path().join("settings.bin"), tmp.path().join("key.bin"));
    let args_seen: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let cwd_seen: RefCell<Option<PathBuf>> = RefCell::new(None);
    let config_text: RefCell<String> = RefCell::new(String::new());
    let run_cli = |argv: &[String], cwd: &Path| -> Result<SteamautoOutput, String> {
        args_seen.borrow_mut().extend(argv.iter().cloned());
        *cwd_seen.borrow_mut() = Some(cwd.to_path_buf());
        if let Some(pos) = argv.iter().position(|arg| arg == "--config") {
            *config_text.borrow_mut() = fs::read_to_string(&argv[pos + 1]).unwrap();
        }
        Ok(SteamautoOutput {
            returncode: 3,
            output: "step 1\nstep 2\n".to_string(),
        })
    };
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_func = |line: &str| logs.borrow_mut().push(line.to_string());
    let ctx = SteamautoRunContext {
        game_path: &game,
        app_id: "730",
        mode: "full",
        cli: &cli,
        settings: &settings,
        default_api_key: "DEFAULT_KEY",
        fallback_data_dir: Some(tmp.path()),
        print_func: &print_func,
        run_cli: &run_cli,
    };
    assert_eq!(run_steamauto_with(&ctx).unwrap(), 3);
    let args = args_seen.borrow().clone();
    assert_eq!(args[0], cli.display().to_string());
    assert_eq!(args[1], "crack");
    assert_eq!(args[3], "--appid");
    assert_eq!(args[4], "730");
    assert!(args.contains(&"--config".to_string()));
    let config_path = PathBuf::from(&args[args.iter().position(|a| a == "--config").unwrap() + 1]);
    assert!(!config_path.exists());
    assert_eq!(
        fs::canonicalize(cwd_seen.borrow().as_ref().unwrap()).unwrap(),
        fs::canonicalize(&cli_dir).unwrap()
    );
    assert!(
        config_text
            .borrow()
            .contains("\"SteamWebAPIKey\": \"DEFAULT_KEY\"")
    );
    assert!(config_text.borrow().contains("\"ProcessConfigs\""));
    assert!(logs.borrow().iter().any(|line| line == "step 1"));
    assert!(logs.borrow().iter().any(|line| line == "step 2"));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "[SteaMidra] Backed up 1 executable(s).")
    );
    assert!(!game.join(".steamidra_exe_backups").exists());

    let crash_args: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let crash_run = |argv: &[String], _cwd: &Path| -> Result<SteamautoOutput, String> {
        crash_args.borrow_mut().extend(argv.iter().cloned());
        Ok(SteamautoOutput {
            returncode: 0,
            output: "line\nNames and aliases cannot contain whitespace\n".to_string(),
        })
    };
    logs.borrow_mut().clear();
    let crash_ctx = SteamautoRunContext {
        app_id: "",
        mode: "steamless_only",
        run_cli: &crash_run,
        ..ctx
    };
    assert_eq!(run_steamauto_with(&crash_ctx).unwrap(), 97);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("STEAMLESS-ONLY mode"))
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("CLI crashed because its bundled"))
    );
    assert_eq!(crash_args.borrow()[4], "0");
}

#[test]
fn run_steamauto_restores_deleted_executables_and_rejects_missing_cli() {
    let tmp = TempDir::new("steamauto-restore");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    fs::write(game.join("game.exe"), b"original-exe").unwrap();
    let cli_dir = tmp.path().join("cli");
    fs::create_dir_all(&cli_dir).unwrap();
    let cli = cli_dir.join("SteamAutoCrack.CLI.exe");
    fs::write(&cli, b"cli").unwrap();
    let settings = SettingsStore::new(tmp.path().join("settings.bin"), tmp.path().join("key.bin"));
    let game_clone = game.clone();
    let run_cli = move |_argv: &[String], _cwd: &Path| -> Result<SteamautoOutput, String> {
        fs::remove_file(game_clone.join("game.exe")).unwrap();
        Ok(SteamautoOutput {
            returncode: 0,
            output: String::new(),
        })
    };
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_func = |line: &str| logs.borrow_mut().push(line.to_string());
    let ctx = SteamautoRunContext {
        game_path: &game,
        app_id: "440",
        mode: "steamless_only",
        cli: &cli,
        settings: &settings,
        default_api_key: "KEY",
        fallback_data_dir: Some(tmp.path()),
        print_func: &print_func,
        run_cli: &run_cli,
    };
    assert_eq!(run_steamauto_with(&ctx).unwrap(), 0);
    assert_eq!(fs::read(game.join("game.exe")).unwrap(), b"original-exe");
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("RESTORED game.exe"))
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("WARNING: 1 executable(s) were restored"))
    );
    assert!(!game.join(".steamidra_exe_backups").exists());
    assert!(!cli_dir.join("config.steamless_only.json").exists());

    let missing_cli = cli_dir.join("missing.exe");
    let missing_ctx = SteamautoRunContext {
        cli: &missing_cli,
        ..ctx
    };
    let error = run_steamauto_with(&missing_ctx).unwrap_err();
    assert!(error.contains("SteamAutoCrack CLI not found"));
}
