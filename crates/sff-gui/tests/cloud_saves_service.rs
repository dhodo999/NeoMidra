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

//! GUI cloud saves service tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde_json::json;
use sff_core::google_drive::{
    DriveClient, DriveItem, DriveOpError, DriveToken, save_token, token_path,
};
use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_gui::{AutoBackupConfig, CloudSavesService, SaveScanOptions};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("sff-gui-cloud-{label}-{}-{id}", std::process::id()));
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

fn write_acf(steam: &Path, app_id: &str, name: &str, installdir: &str) {
    write(
        &steam.join(format!("steamapps/appmanifest_{app_id}.acf")),
        &format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"installdir\"\t\t\"{installdir}\"\n}}\n"
        ),
    );
}

struct NoHttp;

impl HttpClient for NoHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        Err(HttpError::Request(format!("offline: {}", request.url)))
    }
}

const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

#[derive(Default)]
struct FakeDrive {
    next_id: RefCell<u32>,
    folders: RefCell<BTreeMap<String, Vec<DriveItem>>>,
    media: RefCell<BTreeMap<String, Vec<u8>>>,
}

impl FakeDrive {
    fn new() -> FakeDrive {
        let fake = FakeDrive::default();
        fake.folders
            .borrow_mut()
            .insert("root".to_string(), Vec::new());
        fake
    }

    fn new_id(&self) -> String {
        let mut id = self.next_id.borrow_mut();
        *id += 1;
        format!("drive-{}", *id)
    }

    fn add_folder(&self, parent: &str, name: &str) -> String {
        let id = self.new_id();
        self.folders
            .borrow_mut()
            .entry(parent.to_string())
            .or_default()
            .push(DriveItem {
                id: id.clone(),
                name: name.to_string(),
                mime_type: FOLDER_MIME.to_string(),
                size: None,
            });
        self.folders.borrow_mut().insert(id.clone(), Vec::new());
        id
    }
}

impl DriveClient for FakeDrive {
    fn list_children(&self, parent_id: &str) -> Result<Vec<DriveItem>, DriveOpError> {
        Ok(self
            .folders
            .borrow()
            .get(parent_id)
            .cloned()
            .unwrap_or_default())
    }

    fn create_folder(&self, name: &str, parent_id: &str) -> Result<String, DriveOpError> {
        Ok(self.add_folder(parent_id, name))
    }

    fn upload_file(
        &self,
        local_path: &Path,
        name: &str,
        parent_id: &str,
        existing_id: Option<&str>,
    ) -> Result<(), DriveOpError> {
        let bytes = fs::read(local_path).map_err(|err| DriveOpError::Other(err.to_string()))?;
        if let Some(id) = existing_id {
            self.media.borrow_mut().insert(id.to_string(), bytes);
            for items in self.folders.borrow_mut().values_mut() {
                for item in items {
                    if item.id == id {
                        item.name = name.to_string();
                    }
                }
            }
            return Ok(());
        }
        let id = self.new_id();
        self.folders
            .borrow_mut()
            .entry(parent_id.to_string())
            .or_default()
            .push(DriveItem {
                id: id.clone(),
                name: name.to_string(),
                mime_type: "application/octet-stream".to_string(),
                size: Some(
                    fs::metadata(local_path)
                        .map(|m| m.len() as i64)
                        .unwrap_or(0),
                ),
            });
        self.media.borrow_mut().insert(id, bytes);
        Ok(())
    }

    fn download_file(&self, file_id: &str, local_path: &Path) -> Result<(), DriveOpError> {
        let bytes = self
            .media
            .borrow()
            .get(file_id)
            .cloned()
            .ok_or_else(|| DriveOpError::Other("missing file".to_string()))?;
        if let Some(parent) = local_path.parent() {
            fs::create_dir_all(parent).map_err(|err| DriveOpError::Other(err.to_string()))?;
        }
        fs::write(local_path, bytes).map_err(|err| DriveOpError::Other(err.to_string()))
    }

    fn get_media_bytes(&self, file_id: &str) -> Result<Vec<u8>, DriveOpError> {
        self.media
            .borrow()
            .get(file_id)
            .cloned()
            .ok_or_else(|| DriveOpError::Other("missing file".to_string()))
    }
}

fn save_source(tmp: &TempDir, name: &str) -> PathBuf {
    let dir = tmp.path().join("live-saves").join(name);
    write(&dir.join("slot1.sav"), "original");
    write(&dir.join("nested/slot2.sav"), "second");
    dir
}

#[test]
fn cloud_service_scans_accounts_games_userdata_emulator_and_custom_paths() {
    let tmp = TempDir::new("scan");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let root = tmp.path().join("root");
    write_acf(&steam, "730", "Counter-Strike 2", "CS2");
    write(&steam.join("userdata/12345/730/remote/slot1.sav"), "abc");
    write(&steam.join("userdata/12345/440/remote/slot2.sav"), "defg");
    fs::create_dir_all(steam.join("userdata/99999")).unwrap();
    let service = CloudSavesService::new(&steam, &data, &root);

    let accounts = service.steam_accounts();
    assert_eq!(
        accounts
            .iter()
            .map(|account| account.steam32_id.as_str())
            .collect::<Vec<_>>(),
        vec!["12345", "99999"]
    );
    assert_eq!(accounts[0].label, "Account 12345");

    let games = service.steam_games("12345");
    assert_eq!(games.len(), 2);
    let cs2 = games.iter().find(|game| game.app_id == "730").unwrap();
    assert_eq!(cs2.name, "Counter-Strike 2");
    assert_eq!(cs2.size_bytes, 3);
    assert_eq!(cs2.size, "3.0 B");

    let custom = save_source(&tmp, "custom-730");
    let emu_base = tmp.path().join("emu-rune");
    write(&emu_base.join("EmuGame/save.dat"), "emu");
    let mut custom_paths = BTreeMap::new();
    custom_paths.insert("730".to_string(), custom.display().to_string());
    let emu_locations = vec![("Public RUNE".to_string(), emu_base)];
    let env = |_name: &str| -> Option<String> { None };
    let glob = |_pattern: &str| -> Vec<String> { Vec::new() };
    let options = SaveScanOptions {
        steam32_id: Some("12345"),
        manifest_text: None,
        custom_paths: &custom_paths,
        emu_locations: &emu_locations,
        is_windows: false,
        home: &tmp.path().display().to_string(),
        env: &env,
        glob: &glob,
    };
    let entries = service.scan_locations_with(&options);
    assert_eq!(entries.len(), 3);
    assert!(entries.iter().any(|entry| entry["app_id"] == 440));
    let steam_entry = entries.iter().find(|entry| entry["app_id"] == 730).unwrap();
    assert_eq!(steam_entry["location"], "Games");
    assert_eq!(steam_entry["game_name"], "Counter-Strike 2");
    let sources = steam_entry["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 2);
    assert!(
        sources
            .iter()
            .any(|source| source["kind"] == "steam_userdata")
    );
    assert!(sources.iter().any(|source| source["kind"] == "custom"));
    assert_eq!(steam_entry["file_count"], 3);
    let emu_entry = entries
        .iter()
        .find(|entry| entry["label"] == "EmuGame")
        .unwrap();
    assert!(emu_entry["app_id"].is_null());
    assert_eq!(emu_entry["sources"][0]["kind"], "emulator");
    assert_eq!(emu_entry["sources"][0]["location"], "Public RUNE");

    let paths = service
        .set_custom_save_path("731", &custom.display().to_string())
        .unwrap();
    assert!(paths.contains_key("731"));
    assert!(service.custom_save_paths().contains_key("731"));
    let cleared = service.set_custom_save_path("731", "").unwrap();
    assert!(!cleared.contains_key("731"));
}

#[test]
fn cloud_service_scans_ludusavi_manifest_paths() {
    let tmp = TempDir::new("ludusavi");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let root = tmp.path().join("root");
    write_acf(&steam, "500", "Test Game", "TestGame");
    let save_file = steam.join("steamapps/common/TestGame/saves/slot1.sav");
    write(&save_file, "ludusavi save");
    let manifest = r#""Test Game":
  files:
    "<base>/saves/slot1.sav":
      tags:
        - save
  steam:
    id: 500
"#;
    let service = CloudSavesService::new(&steam, &data, &root);
    let custom_paths = BTreeMap::new();
    let emu_locations: Vec<(String, PathBuf)> = Vec::new();
    let home = tmp.path().display().to_string();
    let env = |_name: &str| -> Option<String> { None };
    let glob = |_pattern: &str| -> Vec<String> { Vec::new() };
    let options = SaveScanOptions {
        steam32_id: None,
        manifest_text: Some(manifest),
        custom_paths: &custom_paths,
        emu_locations: &emu_locations,
        is_windows: false,
        home: &home,
        env: &env,
        glob: &glob,
    };
    let entries = service.scan_locations_with(&options);
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry["app_id"], 500);
    assert_eq!(entry["game_name"], "Test Game");
    assert_eq!(entry["label"], "500 - Test Game");
    assert_eq!(entry["sources"][0]["kind"], "ludusavi");
    assert_eq!(entry["sources"][0]["location"], "Ludusavi Manifest");
    assert_eq!(entry["file_count"], 1);
}

#[test]
fn cloud_service_backs_up_locally_scans_backups_and_restores_with_safety() {
    let tmp = TempDir::new("local");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let root = tmp.path().join("root");
    let source = save_source(&tmp, "730 - CS2");
    let backups = tmp.path().join("backups");
    let service = CloudSavesService::new(&steam, &data, &root);
    let entry = json!({
        "app_id": 730,
        "game_name": "CS2",
        "label": "730 - CS2",
        "location": "Custom Path",
        "folder_name": "custom",
        "source_path": source.display().to_string(),
        "file_count": 2
    });
    let no_log = |_: &str| {};
    assert_eq!(
        service
            .backup_locations_local(&[], &backups, "2026-01-02T03:04:05", &no_log)
            .unwrap_err(),
        "No entries to back up."
    );
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let result = service
        .backup_locations_local(
            std::slice::from_ref(&entry),
            &backups,
            "2026-01-02T03:04:05",
            &log,
        )
        .unwrap();
    assert!(result.ok);
    assert_eq!(result.succeeded, 1);
    assert_eq!(result.failed, 0);
    assert_eq!(result.message, "Backup complete: 1 succeeded, 0 failed");
    assert!(!logs.borrow().is_empty());

    let scanned = service
        .scan_backup_root("local", Some(&backups), &no_log)
        .unwrap();
    let games = scanned["All Backups"]["games"].as_array().unwrap();
    assert_eq!(games.len(), 1);
    let game = &games[0];
    assert_eq!(game["app_id"], 730);
    assert_eq!(game["schema_version"], 2);

    write(&source.join("slot1.sav"), "changed");
    let restore_logs = RefCell::new(Vec::new());
    let restore_log = |line: &str| restore_logs.borrow_mut().push(line.to_string());
    let restored = service.restore_entry_local(game, "20260102_030405", &restore_log);
    assert_eq!(restored["ok"], true);
    assert_eq!(
        fs::read_to_string(source.join("slot1.sav")).unwrap(),
        "original"
    );
    assert_eq!(
        fs::read_to_string(source.join("nested/slot2.sav")).unwrap(),
        "second"
    );
    assert!(!restore_logs.borrow().is_empty());

    assert_eq!(
        service
            .backup_locations(std::slice::from_ref(&entry), "bogus", None, &no_log)
            .unwrap_err(),
        "Provider 'bogus' not supported for all-saves backup."
    );
    assert_eq!(
        service
            .backup_locations_drive_with(&[], &FakeDrive::new(), "2026", &no_log)
            .unwrap_err(),
        "No entries to back up."
    );
}

#[test]
fn cloud_service_drive_status_authorizes_and_syncs_backup_restore() {
    let tmp = TempDir::new("drive");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let root = tmp.path().join("root");
    fs::create_dir_all(&data).unwrap();
    let service = CloudSavesService::new(&steam, &data, &root);
    let env = |name: &str| -> Option<String> {
        match name {
            "SFF_GDRIVE_CLIENT_ID" => Some("client-id".to_string()),
            "SFF_GDRIVE_CLIENT_SECRET" => Some("client-secret".to_string()),
            _ => None,
        }
    };
    let no_env = |_name: &str| -> Option<String> { None };
    let status = service.drive_status_with(&no_env, 100.0);
    assert!(!status.configured);
    assert!(!status.connected);
    let status = service.drive_status_with(&env, 100.0);
    assert!(status.configured);
    assert!(!status.connected);

    let token_file = token_path(&data);
    let token = DriveToken {
        access_token: "access-token".to_string(),
        refresh_token: "refresh-token".to_string(),
        expiry_epoch: Some(1_000_000.0),
        client_id: Some("client-id".to_string()),
        client_secret: Some("client-secret".to_string()),
        token_type: "Bearer".to_string(),
        scope: String::new(),
    };
    save_token(&token_file, &token).unwrap();
    let status = service.drive_status_with(&env, 100.0);
    assert!(status.configured);
    assert!(status.connected);

    let http = NoHttp;
    let no_browser = |_url: &str| -> Result<(), String> {
        Err("browser should not open when already connected".to_string())
    };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    assert!(service.authorize_drive_with(
        &http,
        &env,
        &no_browser,
        100.0,
        Duration::from_millis(10),
        &log,
    ));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("already connected"))
    );

    let source = save_source(&tmp, "730 - CS2");
    let entry = json!({
        "app_id": 730,
        "game_name": "CS2",
        "label": "730 - CS2",
        "location": "Custom Path",
        "folder_name": "730 - CS2",
        "source_path": source.display().to_string(),
        "file_count": 2
    });
    let drive = FakeDrive::new();
    let drive_logs = RefCell::new(Vec::new());
    let drive_log = |line: &str| drive_logs.borrow_mut().push(line.to_string());
    let result = service
        .backup_locations_drive_with(&[entry], &drive, "2026-01-02T03:04:05", &drive_log)
        .unwrap();
    assert!(result.ok);
    assert_eq!(result.succeeded, 1);
    assert_eq!(result.failed, 0);
    let scanned = service.scan_backup_root_drive_with(&drive);
    let games = scanned["All Backups"]["games"].as_array().unwrap();
    assert_eq!(games.len(), 1);
    let game = &games[0];
    assert_eq!(game["app_id"], 730);

    write(&source.join("slot1.sav"), "changed again");
    let restore_result =
        service.restore_entry_drive_with(game, &drive, "20260102_030405", &drive_log);
    assert_eq!(restore_result["ok"], true);
    assert_eq!(
        fs::read_to_string(source.join("slot1.sav")).unwrap(),
        "original"
    );
    assert_eq!(
        fs::read_to_string(source.join("nested/slot2.sav")).unwrap(),
        "second"
    );

    let entry_missing = json!({
        "app_id": 1,
        "label": "Missing",
        "source_path": "/nonexistent",
        "file_count": 0
    });
    let missing_result = service
        .backup_locations_drive_with(&[entry_missing], &drive, "2026-01-02T03:04:05", &drive_log)
        .unwrap();
    assert!(!missing_result.ok);
    assert_eq!(missing_result.failed, 1);

    service.drive_disconnect().unwrap();
    assert!(!token_file.exists());
    let status = service.drive_status_with(&env, 100.0);
    assert!(!status.connected);

    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let no_browser = |_url: &str| -> Result<(), String> { Ok(()) };
    assert!(!service.authorize_drive_with(
        &http,
        &no_env,
        &no_browser,
        100.0,
        Duration::from_millis(10),
        &log,
    ));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("not available"))
    );
}

#[test]
fn cloud_service_resolves_rclone_executable_override_and_saved_setting() {
    let tmp = TempDir::new("rclone-exe");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let service = CloudSavesService::new(&steam, &data, tmp.path());
    let configured = tmp.path().join("custom-rclone");
    sff_gui::SettingsService::new(&data)
        .set_value("cloud_rclone_exe", &configured.display().to_string())
        .unwrap();
    assert_eq!(service.resolve_rclone_executable(None), Some(configured));
    let override_path = tmp.path().join("override-rclone");
    assert_eq!(
        service.resolve_rclone_executable(Some(&override_path.display().to_string())),
        Some(override_path)
    );
    assert_eq!(
        service.resolve_rclone_executable(Some("   ")),
        Some(tmp.path().join("custom-rclone"))
    );
}

#[test]
fn cloud_service_reports_backup_progress_per_entry() {
    let tmp = TempDir::new("progress");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let root = tmp.path().join("root");
    let first = save_source(&tmp, "730 - CS2");
    let second = save_source(&tmp, "440 - TF2");
    let backups = tmp.path().join("backups");
    let service = CloudSavesService::new(&steam, &data, &root);
    let entries = vec![
        json!({
            "app_id": 730,
            "game_name": "CS2",
            "label": "730 - CS2",
            "location": "Custom Path",
            "folder_name": "730 - CS2",
            "source_path": first.display().to_string(),
            "file_count": 2
        }),
        json!({
            "app_id": 440,
            "game_name": "TF2",
            "label": "440 - TF2",
            "location": "Custom Path",
            "folder_name": "440 - TF2",
            "source_path": second.display().to_string(),
            "file_count": 2
        }),
    ];
    let progress = RefCell::new(Vec::new());
    let no_log = |_: &str| {};
    let result = service
        .backup_locations_local_with_progress(
            &entries,
            &backups,
            "2026-01-02T03:04:05",
            &|item| progress.borrow_mut().push(item),
            &no_log,
        )
        .unwrap();
    assert!(result.ok);
    assert_eq!(result.succeeded, 2);
    let recorded = progress.borrow();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].done, 1);
    assert_eq!(recorded[0].total, 2);
    assert_eq!(recorded[0].percent, 50);
    assert_eq!(recorded[0].current_label, "730 - CS2");
    assert_eq!(recorded[0].succeeded, 1);
    assert_eq!(recorded[0].failed, 0);
    assert_eq!(recorded[1].done, 2);
    assert_eq!(recorded[1].percent, 100);
    assert_eq!(recorded[1].current_label, "440 - TF2");
    assert_eq!(recorded[1].succeeded, 2);
}

#[test]
fn cloud_service_lists_and_tests_rclone_remotes() {
    let tmp = TempDir::new("rclone-remotes");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let service = CloudSavesService::new(&steam, &data, tmp.path());
    let exe = tmp.path().join("rclone");
    write(&exe, "fake");
    let calls: RefCell<Vec<Vec<String>>> = RefCell::new(Vec::new());
    let run = |args: &[String]| -> (i32, String) {
        calls.borrow_mut().push(args.to_vec());
        match args.get(1).map(String::as_str) {
            Some("listremotes") => (0, "gdrive:\nremote:\n".to_string()),
            Some("lsd") => (0, String::new()),
            _ => (1, "unexpected".to_string()),
        }
    };
    let remotes = service.rclone_list_remotes_with(&exe, &run);
    assert!(remotes.ok);
    assert_eq!(remotes.remotes, vec!["gdrive:", "remote:"]);
    let checked = service.rclone_test_remote_with(&exe, "gdrive:Backups", &run);
    assert!(checked.ok, "{}", checked.error);
    let recorded = calls.borrow();
    assert_eq!(recorded[0][1], "listremotes");
    assert_eq!(recorded[1][1], "lsd");
    assert_eq!(recorded[1][2], "gdrive:");

    let failed = service.rclone_test_remote_with(&exe, "remote:x", &|_args: &[String]| {
        (1, "remote unreachable".to_string())
    });
    assert!(!failed.ok);
    assert!(failed.error.contains("unreachable"));
    let missing = service.rclone_test_remote_with(&tmp.path().join("missing"), "x:", &run);
    assert!(!missing.ok);
    assert!(missing.error.contains("rclone executable not found"));
    let empty = service.rclone_test_remote_with(&exe, "  ", &run);
    assert!(!empty.ok);
    assert!(empty.error.contains("No remote"));
}

#[test]
fn cloud_service_rclone_backs_up_scans_and_restores() {
    let tmp = TempDir::new("rclone-flow");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let service = CloudSavesService::new(&steam, &data, tmp.path());
    let exe = tmp.path().join("rclone");
    write(&exe, "fake");
    let save = tmp.path().join("save");
    write(&save.join("slot1.sav"), "one");
    let entry = json!({
        "label": "730 - CS2",
        "app_id": 730,
        "game_name": "Counter-Strike 2",
        "location": "Games",
        "sources": [{
            "source_path": save.display().to_string(),
            "storage_path": "01_save",
            "location": "Steam Userdata",
            "file_count": 1
        }]
    });
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let backup_calls: RefCell<Vec<Vec<String>>> = RefCell::new(Vec::new());
    let backup_run = |args: &[String]| -> (i32, String) {
        backup_calls.borrow_mut().push(args.to_vec());
        (0, String::new())
    };
    let backed = service
        .backup_locations_rclone_with(
            std::slice::from_ref(&entry),
            &exe,
            "remote:backups/",
            "2025-01-01T00:00:00Z",
            &backup_run,
            &log,
        )
        .unwrap();
    assert!(backed.ok);
    assert_eq!(backed.succeeded, 1);
    let recorded = backup_calls.borrow();
    assert!(recorded.iter().any(|args| args[1] == "copy"));
    assert!(recorded.iter().any(|args| args[1] == "copyto"));
    assert!(recorded.iter().any(|args| args[1] == "dedupe"));

    let scan_run = |args: &[String]| -> (i32, String) {
        if args.get(1).map(String::as_str) == Some("copy") {
            let local_tmp = PathBuf::from(&args[3]);
            let game_dir = local_tmp.join("730 - CS2");
            fs::create_dir_all(&game_dir).unwrap();
            fs::write(
                game_dir.join("steamidra_meta.json"),
                json!({
                    "schema_version": 2,
                    "app_id": 730,
                    "game_name": "Counter-Strike 2",
                    "backed_up_at": "2025-01-01T00:00:00Z",
                    "sources": [{
                        "source_path": save.display().to_string(),
                        "storage_path": "01_save",
                        "location": "Steam Userdata",
                        "file_count": 1
                    }]
                })
                .to_string(),
            )
            .unwrap();
        }
        (0, String::new())
    };
    let locations = service
        .scan_backup_root_rclone_with(&exe, "remote:backups/", &scan_run, &log)
        .unwrap();
    let game = &locations["All Backups"]["games"][0];
    assert_eq!(game["game_name"], "Counter-Strike 2");
    assert_eq!(
        game["rclone_path"],
        "remote:backups/SteaMidraAllSaves/730 - CS2"
    );

    let restore_target = tmp.path().join("restored-save");
    fs::create_dir_all(&restore_target).unwrap();
    let restore_entry = json!({
        "schema_version": 2,
        "app_id": 730,
        "game_name": "Counter-Strike 2",
        "rclone_path": "remote:backups/SteaMidraAllSaves/730 - CS2",
        "sources": [{
            "source_path": restore_target.display().to_string(),
            "storage_path": "01_save",
            "location": "Steam Userdata",
            "file_count": 1
        }]
    });
    let restore_run = |args: &[String]| -> (i32, String) {
        if args.get(1).map(String::as_str) == Some("copy") {
            let local_tmp = PathBuf::from(&args[3]);
            let payload = local_tmp.join("01_save");
            fs::create_dir_all(&payload).unwrap();
            fs::write(payload.join("slot1.sav"), "one").unwrap();
        }
        (0, String::new())
    };
    let restored = service
        .restore_entry_rclone_with(&restore_entry, &exe, &restore_run, &log)
        .unwrap();
    assert_eq!(restored["ok"], true, "{restored}");
    assert_eq!(
        fs::read_to_string(restore_target.join("slot1.sav")).unwrap(),
        "one"
    );
    let missing = service.restore_entry_rclone_with(
        &json!({"schema_version": 2, "sources": []}),
        &exe,
        &restore_run,
        &log,
    );
    assert!(missing.unwrap_err().contains("No rclone_path"));
}

#[test]
fn cloud_service_saves_and_runs_auto_backup() {
    let tmp = TempDir::new("autobackup");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let root = tmp.path().join("root");
    write_acf(&steam, "730", "Counter-Strike 2", "CS2");
    write(&steam.join("userdata/12345/730/remote/slot1.sav"), "abc");
    sff_gui::SettingsService::new(&data)
        .set_value("steam32_id", "12345")
        .unwrap();
    let service = CloudSavesService::new(&steam, &data, &root);
    let backups = tmp.path().join("auto-backups");
    let config = AutoBackupConfig {
        provider: "local".to_string(),
        dest_path: backups.display().to_string(),
        ..Default::default()
    };
    let saved = service.save_auto_backup_settings(15, &config).unwrap();
    assert_eq!(saved.interval_minutes, 15);
    assert_eq!(saved.config.provider, "local");
    let loaded = service.auto_backup_settings();
    assert_eq!(loaded.interval_minutes, 15);
    assert_eq!(loaded.config.dest_path, config.dest_path);
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let no_log = |_: &str| {};
    let result = service
        .run_auto_backup_with(&loaded.config, "2026-01-02T03:04:05", &log)
        .unwrap();
    assert!(result.checked >= 1);
    assert!(result.succeeded >= 1);
    assert_eq!(result.failed, 0);
    assert!(result.message.contains("Auto backup complete"));
    let scanned = service
        .scan_backup_root("local", Some(&backups), &no_log)
        .unwrap();
    let games = scanned["All Backups"]["games"].as_array().unwrap();
    assert!(!games.is_empty());
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("auto-backup"))
    );

    let bad = service
        .save_auto_backup_settings(
            10,
            &AutoBackupConfig {
                provider: "bogus".to_string(),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(bad.contains("not supported for auto backup"));
    let missing_remote = service
        .save_auto_backup_settings(
            10,
            &AutoBackupConfig {
                provider: "rclone".to_string(),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(missing_remote.contains("rclone remote destination is required"));
}
