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

//! GUI DLC unlocker and Linux tools service tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_gui::{DlcUnlockerRequest, LinuxStatusOptions, ToolsService};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("sff-gui-tools-{label}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

struct NoHttp;

impl HttpClient for NoHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        Err(HttpError::Request(format!("offline: {}", request.url)))
    }
}

fn request(unlocker: &str, app_id: &str, game_dir: &Path, dlc_ids: &str) -> DlcUnlockerRequest {
    DlcUnlockerRequest {
        app_id: app_id.to_string(),
        game_dir: game_dir.display().to_string(),
        dlc_ids: dlc_ids.to_string(),
        unlocker: unlocker.to_string(),
    }
}

#[test]
fn tools_service_installs_and_uninstalls_steam_and_uplay_unlockers() {
    let tmp = TempDir::new("dlc");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let root = tmp.path().join("root");
    fs::create_dir_all(&steam).unwrap();
    let service = ToolsService::new(&steam, &data, &root);
    let no_log = |_: &str| {};

    let game_dir = tmp.path().join("game");
    write(&game_dir.join("steam_api64.dll"), "original");
    let source = tmp.path().join("cream-src");
    write(&source.join("steam_api64.dll"), "creamapi-dll");
    let status = service.dlc_status("730", &game_dir);
    assert_eq!(status.platform, "steam");
    assert!(status.compatible.contains(&"creamapi".to_string()));
    assert!(status.compatible.contains(&"smokeapi".to_string()));
    assert!(!status.creamapi_installed);
    assert_eq!(status.active_unlocker, "");

    let invalid_app = request("creamapi", "abc", &game_dir, "100");
    assert!(
        service
            .install_dlc_unlocker_with(&invalid_app, Some(&source), &no_log)
            .unwrap_err()
            .contains("Invalid App ID")
    );
    let invalid_dlc = request("creamapi", "730", &game_dir, "100, nope");
    assert!(
        service
            .install_dlc_unlocker_with(&invalid_dlc, Some(&source), &no_log)
            .unwrap_err()
            .contains("Invalid DLC ID")
    );

    let cream = request("creamapi", "730", &game_dir, "100, 200 300");
    let installed = service
        .install_dlc_unlocker_with(&cream, Some(&source), &no_log)
        .unwrap();
    assert!(installed.creamapi_installed);
    assert_eq!(installed.active_unlocker, "creamapi");
    assert_eq!(
        fs::read_to_string(game_dir.join("steam_api64.dll")).unwrap(),
        "creamapi-dll"
    );
    assert_eq!(
        fs::read_to_string(game_dir.join("steam_api64_o.dll")).unwrap(),
        "original"
    );
    let ini = fs::read_to_string(game_dir.join("cream_api.ini")).unwrap();
    assert!(ini.contains("appid = 730"));
    assert!(ini.contains("100 = DLC_100"));
    assert!(ini.contains("300 = DLC_300"));
    let status = service.dlc_status("730", &game_dir);
    assert!(status.creamapi_installed);
    assert_eq!(status.active_unlocker, "creamapi");

    let uninstalled = service.uninstall_dlc_unlocker(&cream).unwrap();
    assert!(!uninstalled.creamapi_installed);
    assert_eq!(
        fs::read_to_string(game_dir.join("steam_api64.dll")).unwrap(),
        "original"
    );
    assert!(!game_dir.join("steam_api64_o.dll").exists());
    assert!(!game_dir.join("cream_api.ini").exists());

    let smoke_dir = tmp.path().join("smoke-game");
    write(&smoke_dir.join("steam_api64.dll"), "smoke-original");
    let smoke_source = tmp.path().join("smoke-src");
    write(&smoke_source.join("smoke_api64.dll"), "smokeapi-dll");
    let smoke = request("smokeapi", "730", &smoke_dir, "100 200");
    let installed = service
        .install_dlc_unlocker_with(&smoke, Some(&smoke_source), &no_log)
        .unwrap();
    assert!(installed.smokeapi_installed);
    assert_eq!(installed.active_unlocker, "smokeapi");
    assert_eq!(
        fs::read_to_string(smoke_dir.join("steam_api64.dll")).unwrap(),
        "smokeapi-dll"
    );
    assert!(smoke_dir.join("SmokeAPI.config.json").exists());
    let uninstalled = service.uninstall_dlc_unlocker(&smoke).unwrap();
    assert!(!uninstalled.smokeapi_installed);
    assert_eq!(
        fs::read_to_string(smoke_dir.join("steam_api64.dll")).unwrap(),
        "smoke-original"
    );

    let uplay_dir = tmp.path().join("uplay-game");
    write(&uplay_dir.join("upc_r2_loader.dll"), "uplay-original");
    let uplay_source = tmp.path().join("uplay-src");
    write(&uplay_source.join("UplayR2Unlocker.dll"), "uplay-unlocker");
    let uplay = request("uplay_r2", "730", &uplay_dir, "");
    let installed = service
        .install_dlc_unlocker_with(&uplay, Some(&uplay_source), &no_log)
        .unwrap();
    assert_eq!(installed.platform, "ubisoft");
    assert!(installed.uplay_r2_installed);
    assert_eq!(installed.active_unlocker, "uplay_r2");
    assert_eq!(
        fs::read_to_string(uplay_dir.join("upc_r2_loader.dll")).unwrap(),
        "uplay-unlocker"
    );
    assert!(uplay_dir.join("UplayR2Unlocker.jsonc").exists());
    let uninstalled = service.uninstall_dlc_unlocker(&uplay).unwrap();
    assert!(!uninstalled.uplay_r2_installed);
    assert_eq!(
        fs::read_to_string(uplay_dir.join("upc_r2_loader.dll")).unwrap(),
        "uplay-original"
    );

    let missing_source = tmp.path().join("no-such-source");
    let err = service
        .install_dlc_unlocker_with(&cream, Some(&missing_source), &no_log)
        .unwrap_err();
    assert!(err.contains("CreamAPI DLL"), "err: {err}");
    let unknown = request("bogus", "730", &game_dir, "1");
    assert!(
        service
            .install_dlc_unlocker_with(&unknown, Some(&source), &no_log)
            .unwrap_err()
            .contains("Unsupported unlocker")
    );
    let _ = NoHttp;
}

#[test]
fn tools_service_reports_linux_status_updates_permissions_and_flat_repair() {
    let tmp = TempDir::new("linux");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let root = tmp.path().join("root");
    let home = tmp.path().join("home");
    fs::create_dir_all(&steam).unwrap();
    write(&home.join(".local/share/SLSsteam/SLSsteam.so"), "so");
    write(
        &home.join(".local/share/SteaMidra/SLSsteam/VERSION"),
        "v1.2.3",
    );
    write(&steam.join("steam.cfg"), "BootStrapperInhibitAll=Enable\n");
    let service = ToolsService::new(&steam, &data, &root);
    let options = LinuxStatusOptions {
        is_linux: true,
        home: &home,
        steam_running: true,
    };
    let status = service.linux_status_with(&options);
    assert!(status.is_linux);
    assert_eq!(status.steam_type, "native");
    assert!(status.slssteam_installed);
    assert_eq!(status.slssteam_version, "v1.2.3");
    assert!(status.steam_running);
    assert_eq!(status.updates_state, "blocked");

    assert_eq!(
        service.linux_set_updates_blocked(false).unwrap(),
        "unblocked"
    );
    let status = service.linux_status_with(&options);
    assert_eq!(status.updates_state, "unblocked");
    assert_eq!(service.linux_set_updates_blocked(true).unwrap(), "blocked");
    assert_eq!(service.linux_status_with(&options).updates_state, "blocked");

    let game_dir = tmp.path().join("game");
    write(&game_dir.join("run.sh"), "#!/bin/sh\n");
    write(&game_dir.join("readme.txt"), "text");
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let changed = service.linux_fix_permissions(&game_dir, &log);
    if cfg!(unix) {
        assert_eq!(changed, 1);
        assert!(!logs.borrow().is_empty());
    } else {
        assert_eq!(changed, 0);
    }

    #[cfg(unix)]
    {
        let flat_game = steam.join("steamapps/common/FlatGame");
        write(&flat_game.join("sub\\save.dat"), "flat");
        let summary = service.linux_repair_flat_files_with(1_000_000, false, &log);
        assert_eq!(summary.scanned_games, 1);
        assert_eq!(summary.repaired, 1);
        assert!(flat_game.join("sub/save.dat").exists());
    }
    let _ = NoHttp;
}

#[test]
fn tools_service_gates_gaming_mode_and_safe_mode_to_linux() {
    let tmp = TempDir::new("linux-only");
    let service = ToolsService::new(tmp.path(), tmp.path(), tmp.path());
    let log = |_line: &str| {};
    if cfg!(target_os = "linux") {
        return;
    }
    let gaming = service.linux_patch_gaming_mode(&log).unwrap_err();
    assert!(gaming.contains("Linux"), "err: {gaming}");
    let safe = service.linux_enable_deck_safe_mode().unwrap_err();
    assert!(safe.contains("Linux"), "err: {safe}");
}
