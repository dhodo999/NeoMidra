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

//! Tests for the Fix Game orchestrator helpers (port of
//! `sff/game/fix_game/service.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use common::{FakeHttp, TempDir};
use serde_json::json;
use sff_core::fix_game_cache::FixGameCache;
use sff_core::fix_game_service::{
    DefaultFixGameBackend, DrmCheckResult, EmuMode, FixGameBackend, FixGameOptions, FixGameService,
    GseConfigContext, GseRunRequest, LaunchPlatform, STEAM_STORE_API, cache_from_lua, check_drm,
    close_game_processes_with, ensure_gse_user_ini, extract_launch_configs, find_gse_exe_with,
    generate_launch_scripts, restore_game_with, run_gse_config_with, stage_gse_tool,
    write_lutris_setup,
};
use sff_core::goldberg_applier::GoldbergApplier;
use sff_core::goldberg_updater::GoldbergUpdater;

fn write_file(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn emu_mode_and_drm_result_strings() {
    assert_eq!(EmuMode::Regular.as_str(), "regular");
    assert_eq!(
        EmuMode::parse("coldclient_advanced"),
        Some(EmuMode::ColdclientAdvanced)
    );
    assert_eq!(EmuMode::ColdloaderDll.as_str(), "coldloader_dll");
    assert_eq!(EmuMode::parse("bogus"), None);
    assert_eq!(DrmCheckResult::Clean.as_str(), "clean");
    assert_eq!(DrmCheckResult::ThirdParty.as_str(), "third_party");
}

#[test]
fn extract_launch_configs_filters_os_and_preserves_order() {
    let pics = json!({
        "config": {"launch": {
            "0": {"executable": "game.exe", "arguments": "-a", "workingdir": "bin",
                  "description": "Play", "config": {"oslist": "windows"}},
            "1": {"executable": "game.sh", "config": {"oslist": "linux"}},
            "2": {"executable": "any.exe", "config": {}},
            "3": {"executable": "mac", "config": {"oslist": "macos"}}
        }}
    });
    let windows = extract_launch_configs(&pics, "windows");
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].executable, "game.exe");
    assert_eq!(windows[0].arguments, "-a");
    assert_eq!(windows[0].workingdir, "bin");
    assert_eq!(windows[0].description, "Play");
    assert_eq!(windows[1].executable, "any.exe");
    assert_eq!(windows[1].description, "");

    let linux = extract_launch_configs(&pics, "linux");
    assert_eq!(linux.len(), 2);
    assert_eq!(linux[0].executable, "game.sh");
    assert_eq!(linux[1].executable, "any.exe");
    assert!(extract_launch_configs(&json!({}), "windows").is_empty());
}

#[test]
fn check_drm_detects_all_states() {
    let tmp = TempDir::new("svc-drm");
    let _ = tmp;
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let url = |app: i64| format!("{STEAM_STORE_API}/appdetails?appids={app}");
    let http = FakeHttp::new()
        .route(
            &url(1),
            200,
            json!({"1":{"success":true,"data":{"drm_notice":"Denuvo Anti-Tamper"}}}).to_string(),
        )
        .route(
            &url(2),
            200,
            json!({"2":{"success":true,"data":{"ext_user_account_notice":"Ubisoft Account"}}})
                .to_string(),
        )
        .route(
            &url(3),
            200,
            json!({"3":{"success":true,"data":{"drm_notice":"Other DRM"}}}).to_string(),
        )
        .route(
            &url(4),
            200,
            json!({"4":{"success":true,"data":{}}}).to_string(),
        )
        .route(&url(5), 200, json!({"5":{"success":false}}).to_string())
        .route(&url(6), 500, "boom");
    assert_eq!(check_drm(&http, 1, &log), DrmCheckResult::Denuvo);
    assert_eq!(check_drm(&http, 2, &log), DrmCheckResult::ThirdParty);
    assert_eq!(check_drm(&http, 3, &log), DrmCheckResult::DrmDetected);
    assert_eq!(check_drm(&http, 4, &log), DrmCheckResult::Clean);
    assert_eq!(check_drm(&http, 5, &log), DrmCheckResult::Error);
    assert_eq!(check_drm(&http, 6, &log), DrmCheckResult::Error);
    assert_eq!(check_drm(&http, 7, &log), DrmCheckResult::Error);
    let logged = logs.borrow().clone();
    assert!(
        logged
            .iter()
            .any(|line| line == "DRM: Denuvo detected (Denuvo Anti-Tamper)")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "Third-party account required: Ubisoft Account")
    );
    assert!(logged.iter().any(|line| line == "DRM notice: Other DRM"));
    assert!(logged.iter().any(|line| line == "No DRM detected"));
    assert!(
        logged
            .iter()
            .any(|line| line == "Could not fetch store data")
    );
    assert!(
        logged
            .iter()
            .any(|line| line.starts_with("DRM check failed:"))
    );
}

#[test]
fn launch_scripts_from_pics_for_windows_and_linux() {
    let tmp = TempDir::new("svc-launch");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let cache = FixGameCache::new(&tmp.path().join("cache"));
    cache.save_pics_data(
        730,
        &json!({"config": {"launch": {
            "0": {"executable": "game.exe", "arguments": "-a", "workingdir": "bin",
                  "description": "Play", "config": {"oslist": "windows,linux"}},
            "1": {"executable": "safe.exe", "description": "Safe Mode",
                  "config": {"oslist": "windows,linux"}}
        }}}),
    );
    let applier = GoldbergApplier::new(&tmp.path().join("goldberg"), &tmp.path().join("tp"));
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    generate_launch_scripts(
        &cache,
        &applier,
        730,
        &game,
        "regular",
        LaunchPlatform::Windows,
        &log,
    );
    assert_eq!(
        fs::read_to_string(game.join("Launch.bat")).unwrap(),
        "@echo off\ncd /d \"%~dp0bin\"\nstart \"\" \"game.exe\" -a\n"
    );
    assert_eq!(
        fs::read_to_string(game.join("Launch_Safe_Mode.bat")).unwrap(),
        "@echo off\ncd /d \"%~dp0\"\nstart \"\" \"safe.exe\" \n"
    );
    let logged = logs.borrow().clone();
    assert!(
        logged
            .iter()
            .any(|line| line == "✓ Created Launch.bat (game.exe)")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "✓ Created Launch_Safe_Mode.bat (safe.exe)")
    );

    let native_game = tmp.path().join("game-native");
    fs::create_dir_all(&native_game).unwrap();
    generate_launch_scripts(
        &cache,
        &applier,
        730,
        &native_game,
        "regular",
        LaunchPlatform::LinuxNative,
        &log,
    );
    assert_eq!(
        fs::read_to_string(native_game.join("launch.sh")).unwrap(),
        "#!/bin/sh\ncd \"$(dirname \"$0\")/bin\"\nexec \"game.exe\" -a\n"
    );
    assert!(native_game.join("launch_Safe_Mode.sh").exists());

    let wine_game = tmp.path().join("game-wine");
    fs::create_dir_all(&wine_game).unwrap();
    generate_launch_scripts(
        &cache,
        &applier,
        730,
        &wine_game,
        "regular",
        LaunchPlatform::LinuxWine,
        &log,
    );
    assert_eq!(
        fs::read_to_string(wine_game.join("launch_wine.sh")).unwrap(),
        "#!/bin/sh\ncd \"$(dirname \"$0\")/bin\"\nexec wine \"game.exe\" -a\n"
    );
    assert!(wine_game.join("launch_wine_Safe_Mode.sh").exists());
    let lutris = fs::read_to_string(wine_game.join("LUTRIS_SETUP.txt")).unwrap();
    assert!(lutris.contains("- Executable: game.exe"));
    assert!(lutris.contains("Default Goldberg port: 47584"));
    assert!(lutris.contains("GSE Saves/"));
}

#[test]
fn launch_script_coldclient_and_main_exe_fallbacks() {
    let tmp = TempDir::new("svc-fallback");
    let cache = FixGameCache::new(&tmp.path().join("cache"));
    let applier = GoldbergApplier::new(&tmp.path().join("goldberg"), &tmp.path().join("tp"));
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    let cc = tmp.path().join("coldclient");
    write_file(&cc.join("steamclient_loader_x64.exe"), b"loader");
    generate_launch_scripts(
        &cache,
        &applier,
        999,
        &cc,
        "coldclient_simple",
        LaunchPlatform::Windows,
        &log,
    );
    assert_eq!(
        fs::read_to_string(cc.join("Launch.bat")).unwrap(),
        "@echo off\ncd /d \"%~dp0\"\nstart \"\" \"steamclient_loader_x64.exe\"\n"
    );
    let cc_wine = tmp.path().join("coldclient-wine");
    write_file(&cc_wine.join("steamclient_loader_x64.exe"), b"loader");
    generate_launch_scripts(
        &cache,
        &applier,
        999,
        &cc_wine,
        "coldclient_loader",
        LaunchPlatform::LinuxWine,
        &log,
    );
    assert_eq!(
        fs::read_to_string(cc_wine.join("launch_wine.sh")).unwrap(),
        "#!/bin/sh\ncd \"$(dirname \"$0\")\"\nexec wine \"steamclient_loader_x64.exe\"\n"
    );
    assert!(cc_wine.join("LUTRIS_SETUP.txt").exists());

    let main = tmp.path().join("main");
    write_file(&main.join("game.exe"), &[0u8; 100]);
    write_file(&main.join("helper.exe"), &vec![0u8; 500]);
    write_file(&main.join("crasher.exe"), &vec![0u8; 800]);
    generate_launch_scripts(
        &cache,
        &applier,
        998,
        &main,
        "regular",
        LaunchPlatform::Windows,
        &log,
    );
    assert_eq!(
        fs::read_to_string(main.join("Launch.bat")).unwrap(),
        "@echo off\ncd /d \"%~dp0\"\nstart \"\" \"game.exe\"\n"
    );
    let main_wine = tmp.path().join("main-wine");
    write_file(&main_wine.join("game.exe"), &[0u8; 100]);
    generate_launch_scripts(
        &cache,
        &applier,
        998,
        &main_wine,
        "regular",
        LaunchPlatform::LinuxWine,
        &log,
    );
    assert_eq!(
        fs::read_to_string(main_wine.join("launch_wine.sh")).unwrap(),
        "#!/bin/sh\ncd \"$(dirname \"$0\")\"\nexec wine \"game.exe\"\n"
    );
    assert!(main_wine.join("LUTRIS_SETUP.txt").exists());
    let logged = logs.borrow().clone();
    assert!(
        logged
            .iter()
            .any(|line| line == "✓ Created Launch.bat (via steamclient_loader_x64.exe)")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "✓ Created launch_wine.sh (wine steamclient_loader_x64.exe)")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "✓ Created Launch.bat (game.exe)")
    );
    assert!(
        logged
            .iter()
            .any(|line| line == "✓ Created LUTRIS_SETUP.txt with Lutris/Wine instructions")
    );
}

#[test]
fn lutris_setup_content_matches_predecessor() {
    let tmp = TempDir::new("svc-lutris");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    write_lutris_setup(&game, "game.exe", &log);
    let content = fs::read_to_string(game.join("LUTRIS_SETUP.txt")).unwrap();
    assert!(content.starts_with("To launch this game on Linux with Lutris:\n\n1. Open Lutris"));
    assert!(content.contains("   - Executable: game.exe\n"));
    assert!(
        content
            .ends_with("Default Goldberg port: 47584 — make sure it is open in your firewall.\n")
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "✓ Created LUTRIS_SETUP.txt with Lutris/Wine instructions")
    );
}

#[test]
fn close_game_processes_handles_top_level_exes() {
    let tmp = TempDir::new("svc-close");
    let game = tmp.path().join("game");
    write_file(&game.join("a.exe"), b"x");
    write_file(&game.join("b.EXE"), b"x");
    write_file(&game.join("sub").join("c.exe"), b"x");
    write_file(&game.join("readme.txt"), b"x");
    let killed: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let killer = |name: &str| {
        killed.borrow_mut().push(name.to_string());
        name == "a.exe"
    };
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    close_game_processes_with(&game, &log, &killer, false);
    assert_eq!(*killed.borrow(), vec!["a.exe", "b.EXE"]);
    assert_eq!(
        logs.borrow().as_slice(),
        &["Closed running game process(es) before fixing: a.exe, b.EXE".to_string()]
    );

    logs.borrow_mut().clear();
    let none = |_: &str| false;
    close_game_processes_with(&game, &log, &none, false);
    assert!(logs.borrow().is_empty());
    close_game_processes_with(&tmp.path().join("missing"), &log, &killer, false);
    assert!(logs.borrow().is_empty());
}

#[test]
fn restore_game_reports_and_restores_files() {
    let tmp = TempDir::new("svc-restore");
    let game = tmp.path().join("game");
    write_file(&game.join("steam_api.dll"), b"goldberg");
    write_file(&game.join("steam_api.dll.bak"), b"orig");
    write_file(&game.join("game.exe.steamstub.bak"), b"stub");
    write_file(&game.join("game.exe"), b"new");
    write_file(&game.join("Launch.bat"), b"bat");
    write_file(&game.join("Launch_Safe.bat"), b"bat");
    write_file(&game.join("steam_settings").join("configs.app.ini"), b"x");
    let cache = FixGameCache::new(&tmp.path().join("cache"));
    let applier = GoldbergApplier::new(&tmp.path().join("goldberg"), &tmp.path().join("tp"));
    let killer = |_: &str| false;
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    let (ok, message) = restore_game_with(&cache, &applier, &game, &log, &killer);
    assert!(ok);
    assert_eq!(
        message,
        "Reverted: 1 SteamStub backup(s), restored 1 file(s), 2 launch script(s)"
    );
    assert_eq!(fs::read(game.join("steam_api.dll")).unwrap(), b"orig");
    assert_eq!(fs::read(game.join("game.exe")).unwrap(), b"stub");
    assert!(!game.join("steam_api.dll.bak").exists());
    assert!(!game.join("game.exe.steamstub.bak").exists());
    assert!(!game.join("Launch.bat").exists());
    assert!(!game.join("Launch_Safe.bat").exists());
    assert!(!game.join("steam_settings").exists());
    let logged = logs.borrow().clone();
    assert!(logged.iter().any(|line| line == "=== Restoring Game ==="));
    assert!(logged.iter().any(|line| line == "Deleted Launch.bat"));
    assert!(logged.iter().any(|line| line == "=== Restore Complete ==="));

    let clean = tmp.path().join("clean");
    fs::create_dir_all(&clean).unwrap();
    let (ok, message) = restore_game_with(&cache, &applier, &clean, &log, &killer);
    assert!(!ok);
    assert_eq!(
        message,
        "Nothing to revert in this folder — no Fix Game backups, no steam_settings/, no launch scripts. Either Fix Game was never applied here or the changes are already reverted."
    );
}

#[test]
fn gse_exe_lookup_staging_and_user_ini() {
    let tmp = TempDir::new("svc-gse");
    let meipass = tmp.path().join("meipass");
    let root = tmp.path().join("root");
    let appdata = tmp.path().join("appdata");
    let rel = "third_party/gbe_fork_tools/generate_emu_config/generate_emu_config.exe";
    assert_eq!(
        find_gse_exe_with(Some(&meipass), &root, Some(&appdata), false),
        None
    );
    assert_eq!(
        find_gse_exe_with(Some(&meipass), &root, Some(&appdata), true),
        None
    );
    write_file(
        &appdata.join("SteaMidra/gse_tool/generate_emu_config.exe"),
        b"exe",
    );
    assert_eq!(
        find_gse_exe_with(Some(&meipass), &root, Some(&appdata), true),
        Some(appdata.join("SteaMidra/gse_tool/generate_emu_config.exe"))
    );
    write_file(&root.join(rel), b"exe");
    assert_eq!(
        find_gse_exe_with(Some(&meipass), &root, Some(&appdata), true),
        Some(root.join(rel))
    );
    write_file(&meipass.join(rel), b"exe");
    assert_eq!(
        find_gse_exe_with(Some(&meipass), &root, Some(&appdata), true),
        Some(meipass.join(rel))
    );

    let source = tmp.path().join("source");
    write_file(&source.join("generate_emu_config.exe"), b"exe");
    write_file(&source.join("readme.txt"), b"readme");
    write_file(&source.join("_internal").join("data.bin"), b"data");
    write_file(&source.join("output").join("old.txt"), b"old");
    let run_dir = tmp.path().join("run");
    stage_gse_tool(&source.join("generate_emu_config.exe"), &run_dir).unwrap();
    assert_eq!(
        fs::read(run_dir.join("generate_emu_config.exe")).unwrap(),
        b"exe"
    );
    assert_eq!(fs::read(run_dir.join("readme.txt")).unwrap(), b"readme");
    assert_eq!(
        fs::read(run_dir.join("_internal/data.bin")).unwrap(),
        b"data"
    );
    assert!(!run_dir.join("output").exists());

    let ini = tmp.path().join("steam_settings/configs.user.ini");
    ensure_gse_user_ini(&ini);
    assert_eq!(
        fs::read_to_string(&ini).unwrap(),
        "[user::saves]\nsaves_folder_name=GSE Saves\n"
    );
    fs::write(&ini, "[user::general]\naccount_name=Bob\n").unwrap();
    ensure_gse_user_ini(&ini);
    assert_eq!(
        fs::read_to_string(&ini).unwrap(),
        "[user::general]\naccount_name=Bob\n\n[user::saves]\nsaves_folder_name=GSE Saves\n"
    );
    fs::write(&ini, "[user::saves]\nsaves_folder_name=Custom\n").unwrap();
    ensure_gse_user_ini(&ini);
    assert_eq!(
        fs::read_to_string(&ini).unwrap(),
        "[user::saves]\nsaves_folder_name=Custom\n"
    );
}

#[test]
fn cache_from_lua_saves_app_info() {
    let tmp = TempDir::new("svc-lua");
    let cache = FixGameCache::new(&tmp.path().join("cache"));
    cache_from_lua(&cache, "addappid(730)\n\"1000\" = \"DLC One\"\n", 730);
    let info = cache.load_app_info(730).unwrap();
    assert_eq!(info.dlc_list.get("1000").unwrap(), "DLC One");
}

struct FakeFixBackend {
    calls: RefCell<Vec<String>>,
    applied_mode: RefCell<Option<EmuMode>>,
    update_ok: bool,
    gse_ok: bool,
    unpack: Option<usize>,
}

impl FakeFixBackend {
    fn new() -> FakeFixBackend {
        FakeFixBackend {
            calls: RefCell::new(Vec::new()),
            applied_mode: RefCell::new(None),
            update_ok: true,
            gse_ok: false,
            unpack: Some(2),
        }
    }
}

fn push_call(backend: &FakeFixBackend, call: impl Into<String>) {
    backend.calls.borrow_mut().push(call.into());
}

impl FixGameBackend for FakeFixBackend {
    fn update_goldberg(
        &self,
        _updater: &GoldbergUpdater,
        _http: &dyn sff_core::http::HttpClient,
        _third_party_root: &Path,
        linux_native: bool,
        _log: &dyn Fn(&str),
    ) -> bool {
        push_call(self, format!("update:{linux_native}"));
        self.update_ok
    }

    fn generate_gse_config(
        &self,
        app_id: i64,
        _game_dir: &Path,
        auth_mode: &str,
        _username: &str,
        _password: &str,
        _log: &dyn Fn(&str),
    ) -> bool {
        push_call(self, format!("gse:{app_id}:{auth_mode}"));
        self.gse_ok
    }

    fn unpack_steamstub(
        &self,
        _cache: &FixGameCache,
        _game_dir: &Path,
        experimental: bool,
        _log: &dyn Fn(&str),
    ) -> Option<usize> {
        push_call(self, format!("unpack:{experimental}"));
        self.unpack
    }

    fn close_processes(&self, _game_dir: &Path, _log: &dyn Fn(&str)) {
        push_call(self, "close");
    }

    fn apply_emulator(
        &self,
        _applier: &GoldbergApplier,
        _game_dir: &Path,
        app_id: i64,
        mode: EmuMode,
        linux_native: bool,
        _log: &dyn Fn(&str),
    ) -> (bool, String) {
        push_call(
            self,
            format!("apply:{app_id}:{}:{linux_native}", mode.as_str()),
        );
        *self.applied_mode.borrow_mut() = Some(mode);
        (true, format!("Applied {}", mode.as_str()))
    }
}

fn drm_http(details: serde_json::Value) -> FakeHttp {
    FakeHttp::new().route(
        "https://store.steampowered.com/api/appdetails?appids=730",
        200,
        serde_json::json!({"730": {"success": true, "data": details}}).to_string(),
    )
}

fn pipeline_options(tmp: &Path) -> FixGameOptions {
    let game = tmp.join("game");
    write_file(&game.join("game.exe"), b"MZ");
    let mut options = FixGameOptions::new(730, &game, tmp.join("gbe_saves"));
    options.simple_settings = true;
    options.skip_drm_check = false;
    options.skip_goldberg_update = true;
    options.skip_steamstub = false;
    options.is_linux = false;
    options
}

fn pipeline_service(tmp: &Path) -> FixGameService {
    let cache_dir = tmp.join("cache");
    let third_party = tmp.join("third_party");
    let service = FixGameService::new(cache_dir.as_path(), third_party.as_path());
    write_file(
        &tmp.join("cache").join("goldberg").join("steam_api.dll"),
        b"dll",
    );
    write_file(
        &tmp.join("cache").join("goldberg").join("steam_api64.dll"),
        b"dll",
    );
    service
}

#[test]
fn fix_game_pipeline_runs_all_steps_and_writes_configs_and_launch_script() {
    let tmp = TempDir::new("fix-pipeline");
    let service = pipeline_service(tmp.path());
    let cache = FixGameCache::new(&tmp.path().join("cache"));
    let mut info = sff_core::fix_game_cache::CachedAppInfo {
        app_id: 730,
        ..sff_core::fix_game_cache::CachedAppInfo::default()
    };
    info.dlc_list
        .insert("100".to_string(), "DLC One".to_string());
    cache.save_app_info(&info);
    let mut options = pipeline_options(tmp.path());
    options.gse_username = "alice".to_string();
    let backend = FakeFixBackend::new();
    let http = drm_http(json!({}));
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    assert!(service.fix_game_with(&http, &backend, &options, None, &log));
    let joined = logs.borrow().join("\n");
    assert!(joined.contains("=== Fix Game Pipeline: App 730 ==="));
    assert!(joined.contains("--- Step 0: DRM Detection ---"));
    assert!(joined.contains("--- Step 1: Goldberg Update ---"));
    assert!(joined.contains("Goldberg auto-update skipped"));
    assert!(joined.contains("--- Step 2: Config Generation ---"));
    assert!(joined.contains("--- Step 3: SteamStub Unpacking ---"));
    assert!(joined.contains("Unpacked 2 SteamStub-protected file(s)"));
    assert!(joined.contains("--- Step 4: Goldberg Application ---"));
    assert!(joined.contains("Applied regular"));
    assert!(joined.contains("--- Step 5: Launch Script ---"));
    assert!(joined.contains("=== Fix Game Complete ==="));
    assert!(joined.contains(&format!(
        "Save data: {}",
        tmp.path().join("gbe_saves").join("730").display()
    )));

    let game = tmp.path().join("game");
    assert_eq!(
        std::fs::read_to_string(game.join("steam_appid.txt")).unwrap(),
        "730"
    );
    assert!(
        game.join("steam_settings")
            .join("configs.app.ini")
            .is_file()
    );
    assert!(tmp.path().join("gbe_saves").join("730").is_dir());
    assert!(
        tmp.path()
            .join("gbe_saves")
            .join("settings")
            .join("configs.user.ini")
            .is_file()
    );
    assert!(game.join("Launch.bat").is_file());
    let calls = backend.calls.borrow().clone();
    assert_eq!(calls.first().map(String::as_str), Some("close"));
    assert!(calls.contains(&"unpack:true".to_string()));
    assert!(calls.contains(&"apply:730:regular:false".to_string()));
    assert_eq!(calls.iter().filter(|c| c.as_str() == "close").count(), 2);
}

#[test]
fn fix_game_pipeline_aborts_on_denuvo_and_unknown_mode() {
    let tmp = TempDir::new("fix-pipeline-drm");
    let service = pipeline_service(tmp.path());
    let options = pipeline_options(tmp.path());
    let backend = FakeFixBackend::new();
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let http = drm_http(json!({"drm_notice": "Denuvo Anti-Tamper"}));
    assert!(!service.fix_game_with(&http, &backend, &options, None, &log));
    assert!(
        logs.borrow()
            .join("\n")
            .contains("ABORT: Denuvo DRM detected")
    );
    assert!(backend.calls.borrow().is_empty());

    let tmp2 = TempDir::new("fix-pipeline-mode");
    let service2 = pipeline_service(tmp2.path());
    let mut options2 = pipeline_options(tmp2.path());
    options2.skip_drm_check = true;
    options2.skip_steamstub = true;
    options2.emu_mode = "bogus".to_string();
    let backend2 = FakeFixBackend::new();
    logs.borrow_mut().clear();
    assert!(!service2.fix_game_with(&drm_http(json!({})), &backend2, &options2, None, &log));
    assert!(logs.borrow().join("\n").contains("Unknown mode: bogus"));
    assert!(backend2.applied_mode.borrow().is_none());
}

#[test]
fn fix_game_pipeline_forces_coldclient_on_drm_and_supports_gse_branches() {
    let tmp = TempDir::new("fix-pipeline-coldclient");
    let service = pipeline_service(tmp.path());
    let mut options = pipeline_options(tmp.path());
    options.emu_mode = "regular".to_string();
    options.skip_steamstub = true;
    let backend = FakeFixBackend::new();
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let http = drm_http(json!({"drm_notice": "Some Other DRM"}));
    assert!(service.fix_game_with(&http, &backend, &options, None, &log));
    assert!(
        logs.borrow()
            .join("\n")
            .contains("DRM detected — forcing ColdClient mode")
    );
    assert_eq!(
        *backend.applied_mode.borrow(),
        Some(EmuMode::ColdclientSimple)
    );

    let tmp2 = TempDir::new("fix-pipeline-gse-fallback");
    let service2 = pipeline_service(tmp2.path());
    let mut options2 = pipeline_options(tmp2.path());
    options2.skip_drm_check = true;
    options2.skip_steamstub = true;
    options2.emu_mode = "coldclient_advanced".to_string();
    options2.gse_auth_mode = "login".to_string();
    options2.gse_username = "alice".to_string();
    let backend2 = FakeFixBackend::new();
    logs.borrow_mut().clear();
    assert!(service2.fix_game_with(&drm_http(json!({})), &backend2, &options2, None, &log));
    let joined = logs.borrow().join("\n");
    assert!(joined.contains("GSE tool unavailable — falling back to Python config generator"));
    assert!(
        backend2
            .calls
            .borrow()
            .contains(&"gse:730:login".to_string())
    );
    assert!(tmp2.path().join("game").join("steam_appid.txt").is_file());
    assert!(
        tmp2.path()
            .join("gbe_saves")
            .join("settings")
            .join("configs.user.ini")
            .is_file()
    );

    let tmp3 = TempDir::new("fix-pipeline-gse-ok");
    let service3 = pipeline_service(tmp3.path());
    let mut options3 = pipeline_options(tmp3.path());
    options3.skip_drm_check = true;
    options3.skip_steamstub = true;
    options3.emu_mode = "coldclient_advanced".to_string();
    let mut backend3 = FakeFixBackend::new();
    backend3.gse_ok = true;
    logs.borrow_mut().clear();
    assert!(service3.fix_game_with(&drm_http(json!({})), &backend3, &options3, None, &log));
    assert!(!tmp3.path().join("game").join("steam_appid.txt").exists());
    assert!(
        tmp3.path()
            .join("gbe_saves")
            .join("settings")
            .join("configs.user.ini")
            .is_file()
    );
    assert!(!logs.borrow().join("\n").contains("falling back"));
}

#[test]
fn run_gse_config_stages_logs_and_copies_output() {
    let tmp = TempDir::new("gse-run");
    let src = tmp.path().join("src");
    let config_exe = src.join("generate_emu_config.exe");
    write_file(&config_exe, b"exe");
    write_file(&src.join("_internal").join("dep.txt"), b"dep");
    write_file(&src.join("support.txt"), b"support");
    let game = tmp.path().join("game");
    let run_dir = tmp
        .path()
        .join("AppData")
        .join("SteaMidra")
        .join("gse_tool");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let seen = RefCell::new(None);
    let runner =
        |request: &GseRunRequest<'_>| -> Result<sff_core::process_runner::ProcessOutput, String> {
            *seen.borrow_mut() = Some((
                request.app_id,
                request.exe.to_path_buf(),
                request.run_dir.to_path_buf(),
                request.env.clone(),
            ));
            let out = request
                .run_dir
                .join("output")
                .join("730")
                .join("steam_settings");
            std::fs::create_dir_all(&out).unwrap();
            std::fs::write(out.join("configs.app.ini"), "[dlc]\n").unwrap();
            let stdout = (1..=17)
                .map(|n| format!("line {n}"))
                .collect::<Vec<_>>()
                .join("\n");
            Ok(sff_core::process_runner::ProcessOutput {
                exit_code: Some(0),
                stdout,
                stderr: "warn 1\nwarn 2\n".to_string(),
                timed_out: false,
            })
        };
    let ctx = GseConfigContext {
        config_exe: &config_exe,
        game_dir: &game,
        run_dir: &run_dir,
        app_id: 730,
        auth_mode: "login",
        username: "alice",
        password: "pw",
        runner: &runner,
        log: &log,
    };
    assert!(run_gse_config_with(&ctx));
    assert!(run_dir.join("generate_emu_config.exe").is_file());
    assert!(run_dir.join("_internal").join("dep.txt").is_file());
    assert!(run_dir.join("support.txt").is_file());
    let seen = seen.borrow().clone().unwrap();
    assert_eq!(seen.0, 730);
    assert_eq!(seen.1, run_dir.join("generate_emu_config.exe"));
    assert_eq!(seen.2, run_dir);
    assert!(
        seen.3
            .contains(&("GSE_CFG_USERNAME".to_string(), "alice".to_string()))
    );
    assert!(
        seen.3
            .contains(&("GSE_CFG_PASSWORD".to_string(), "pw".to_string()))
    );
    let joined = logs.borrow().join("\n");
    assert!(joined.contains("✓ GSE tool staged to"));
    assert!(joined.contains("GSE Fork: login as alice"));
    assert!(joined.contains("[gse] line 3"));
    assert!(!joined.contains("[gse] line 2"));
    assert!(joined.contains("[gse] line 17"));
    assert!(joined.contains("[gse-err] warn 1"));
    assert!(joined.contains("✓ GSE Fork config generation complete"));
    assert!(joined.contains("✓ Copied steam_settings from GSE Fork output"));
    assert!(
        game.join("steam_settings")
            .join("configs.app.ini")
            .is_file()
    );
    let user_ini =
        std::fs::read_to_string(game.join("steam_settings").join("configs.user.ini")).unwrap();
    assert!(user_ini.contains("saves_folder_name=GSE Saves"));
}

#[test]
fn run_gse_config_reports_timeout_exit_code_and_missing_output() {
    let tmp = TempDir::new("gse-run-fail");
    let src = tmp.path().join("src");
    let config_exe = src.join("generate_emu_config.exe");
    write_file(&config_exe, b"exe");
    let game = tmp.path().join("game");
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    let timeout_runner = |_request: &GseRunRequest<'_>| {
        Ok(sff_core::process_runner::ProcessOutput {
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: true,
        })
    };
    let run1 = tmp.path().join("run1");
    let ctx = GseConfigContext {
        config_exe: &config_exe,
        game_dir: &game,
        run_dir: &run1,
        app_id: 730,
        auth_mode: "anonymous",
        username: "",
        password: "",
        runner: &timeout_runner,
        log: &log,
    };
    assert!(!run_gse_config_with(&ctx));
    let joined = logs.borrow().join(
        "
",
    );
    assert!(joined.contains("generate_emu_config.exe timed out after 120 s"));
    assert!(joined.contains("GSE Fork: anonymous mode"));

    logs.borrow_mut().clear();
    let exit_runner = |_request: &GseRunRequest<'_>| {
        Ok(sff_core::process_runner::ProcessOutput {
            exit_code: Some(2),
            stdout: String::new(),
            stderr: String::new(),
            timed_out: false,
        })
    };
    let run2 = tmp.path().join("run2");
    let ctx = GseConfigContext {
        config_exe: &config_exe,
        game_dir: &game,
        run_dir: &run2,
        app_id: 730,
        auth_mode: "anonymous",
        username: "",
        password: "",
        runner: &exit_runner,
        log: &log,
    };
    assert!(!run_gse_config_with(&ctx));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("exited with code 2"))
    );

    logs.borrow_mut().clear();
    let ok_no_output = |_request: &GseRunRequest<'_>| {
        Ok(sff_core::process_runner::ProcessOutput {
            exit_code: Some(0),
            stdout: String::new(),
            stderr: String::new(),
            timed_out: false,
        })
    };
    let run3 = tmp.path().join("run3");
    let ctx = GseConfigContext {
        config_exe: &config_exe,
        game_dir: &game,
        run_dir: &run3,
        app_id: 730,
        auth_mode: "anonymous",
        username: "",
        password: "",
        runner: &ok_no_output,
        log: &log,
    };
    assert!(!run_gse_config_with(&ctx));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("GSE Fork output not found"))
    );
}

#[test]
fn default_backend_finds_steamless_and_reports_unavailable() {
    let tmp = TempDir::new("fix-backend-steamless");
    let cache = FixGameCache::new(&tmp.path().join("cache"));
    let game = tmp.path().join("game");
    std::fs::create_dir_all(&game).unwrap();
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    let empty = DefaultFixGameBackend {
        is_windows: true,
        ..DefaultFixGameBackend::default()
    };
    assert_eq!(empty.unpack_steamstub(&cache, &game, true, &log), None);

    write_file(
        &tmp.path()
            .join("third_party")
            .join("Steamless")
            .join("Steamless.CLI.exe"),
        b"exe",
    );
    let backend = DefaultFixGameBackend {
        root: Some(tmp.path().to_path_buf()),
        is_windows: true,
        ..DefaultFixGameBackend::default()
    };
    assert_eq!(backend.unpack_steamstub(&cache, &game, true, &log), Some(0));
    let joined = logs.borrow().join(
        "
",
    );
    assert!(joined.contains("Found 0 executable(s); 0 eligible for SteamStub scan"));
    assert!(joined.contains("Unpacked 0 SteamStub-protected file(s)"));
}
