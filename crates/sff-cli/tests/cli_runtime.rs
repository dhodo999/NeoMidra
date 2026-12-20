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

//! Offline runtime-injected tests for cloud rclone and Drive CLI commands.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sff_cli::{
    AddGameCliConfig, BatchCliConfig, CliRuntime, CrackFixCliConfig, DlcCheckCliConfig,
    DownloadCliConfig, FixGameCliConfig, GenEmuCliConfig, LinuxAchievementsCliConfig,
    LinuxSetupCliConfig, LinuxShortcutCliConfig, LinuxSteamStartCliConfig, OlderVersionCliConfig,
    OnlineFixCliConfig, QueueRunCliConfig, RemoveGameCliConfig, SteamautoCliConfig,
    UnpackCliConfig, run_with,
};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sff-cli-{tag}-{}-{counter}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct FakeRuntime {
    rclone_result: (i32, String),
    authorize_result: bool,
    authorize_log: String,
    rclone_calls: RefCell<Vec<Vec<String>>>,
    captured_meta: RefCell<Option<String>>,
    authorize_dirs: RefCell<Vec<PathBuf>>,
    fix_game_result: bool,
    fix_game_log: String,
    fix_game_calls: RefCell<Vec<FixGameCliConfig>>,
    steamauto_exit: Result<i32, String>,
    steamauto_error: Option<String>,
    steamauto_log: String,
    steamauto_calls: RefCell<Vec<SteamautoCliConfig>>,
    online_fix_result: bool,
    online_fix_log: String,
    online_fix_calls: RefCell<Vec<OnlineFixCliConfig>>,
    unpack_count: usize,
    unpack_log: String,
    unpack_calls: RefCell<Vec<UnpackCliConfig>>,
    crack_fix_result: (bool, String),
    crack_fix_log: String,
    crack_fix_calls: RefCell<Vec<CrackFixCliConfig>>,
    manifest_check_result: Result<Vec<sff_core::update_check::UpdateCheck>, String>,
    manifest_check_log: String,
    manifest_check_calls: RefCell<Vec<PathBuf>>,
    dlc_check_result: Result<Vec<sff_core::dlc::ParsedDlc>, String>,
    dlc_check_log: String,
    dlc_check_calls: RefCell<Vec<DlcCheckCliConfig>>,
    gen_emu_result: Result<(), String>,
    gen_emu_log: String,
    gen_emu_calls: RefCell<Vec<GenEmuCliConfig>>,
    linux_achievements_result: bool,
    linux_achievements_log: String,
    linux_achievements_calls: RefCell<Vec<LinuxAchievementsCliConfig>>,
    shortcut_result: bool,
    shortcut_log: String,
    shortcut_calls: RefCell<Vec<LinuxShortcutCliConfig>>,
    update_check_result: Result<(bool, Option<serde_json::Value>), String>,
    update_check_calls: RefCell<usize>,
    release_notes_result: Result<String, String>,
    release_notes_calls: RefCell<Vec<String>>,
    drive_list_result: Result<serde_json::Value, String>,
    drive_list_calls: RefCell<Vec<std::path::PathBuf>>,
    drive_backup_result: Result<bool, String>,
    drive_backup_calls: RefCell<Vec<(std::path::PathBuf, serde_json::Value)>>,
    drive_restore_result: Result<serde_json::Value, String>,
    drive_restore_calls: RefCell<
        Vec<(
            std::path::PathBuf,
            serde_json::Value,
            std::path::PathBuf,
            String,
        )>,
    >,
    drive_log: String,
    older_version_result: Result<sff_core::older_version::OlderVersionReport, String>,
    older_version_log: String,
    older_version_calls: RefCell<Vec<OlderVersionCliConfig>>,
    linux_steam_kill_result: bool,
    linux_steam_kill_log: String,
    linux_steam_kill_calls: RefCell<usize>,
    linux_steam_status_result: bool,
    linux_steam_status_calls: RefCell<usize>,
    linux_steam_start_result: String,
    linux_steam_start_log: String,
    linux_steam_start_calls: RefCell<Vec<LinuxSteamStartCliConfig>>,
    batch_result: Result<sff_cli::BatchReport, String>,
    batch_log: String,
    batch_calls: RefCell<Vec<BatchCliConfig>>,
    linux_setup_result: Result<serde_json::Value, String>,
    linux_setup_log: String,
    linux_setup_calls: RefCell<Vec<LinuxSetupCliConfig>>,
    download_result: bool,
    download_log: String,
    download_calls: RefCell<Vec<DownloadCliConfig>>,
    queue_run_summary: sff_core::worker_pool::QueueRunSummary,
    queue_run_error: Option<String>,
    queue_run_log: String,
    queue_run_calls: RefCell<Vec<QueueRunCliConfig>>,
    add_game_report: sff_core::add_game::AddGameReport,
    add_game_error: Option<String>,
    add_game_log: String,
    add_game_calls: RefCell<Vec<AddGameCliConfig>>,
    remove_game_report: sff_core::remove_game::RemoveGameReport,
    remove_game_error: Option<String>,
    remove_game_log: String,
    remove_game_calls: RefCell<Vec<RemoveGameCliConfig>>,
}

impl FakeRuntime {
    fn new() -> FakeRuntime {
        FakeRuntime {
            rclone_result: (0, String::new()),
            authorize_result: true,
            authorize_log: "[OK] Google Drive connected.".to_string(),
            rclone_calls: RefCell::new(Vec::new()),
            captured_meta: RefCell::new(None),
            authorize_dirs: RefCell::new(Vec::new()),
            fix_game_result: true,
            fix_game_log: "=== Fix Game Complete ===".to_string(),
            fix_game_calls: RefCell::new(Vec::new()),
            steamauto_exit: Ok(0),
            steamauto_error: None,
            steamauto_log: String::new(),
            steamauto_calls: RefCell::new(Vec::new()),
            online_fix_result: true,
            online_fix_log: String::new(),
            online_fix_calls: RefCell::new(Vec::new()),
            unpack_count: 0,
            unpack_log: String::new(),
            unpack_calls: RefCell::new(Vec::new()),
            crack_fix_result: (false, String::new()),
            crack_fix_log: String::new(),
            crack_fix_calls: RefCell::new(Vec::new()),
            manifest_check_result: Ok(Vec::new()),
            manifest_check_log: String::new(),
            manifest_check_calls: RefCell::new(Vec::new()),
            dlc_check_result: Ok(Vec::new()),
            dlc_check_log: String::new(),
            dlc_check_calls: RefCell::new(Vec::new()),
            gen_emu_result: Ok(()),
            gen_emu_log: String::new(),
            gen_emu_calls: RefCell::new(Vec::new()),
            linux_achievements_result: true,
            linux_achievements_log: String::new(),
            linux_achievements_calls: RefCell::new(Vec::new()),
            shortcut_result: true,
            shortcut_log: String::new(),
            shortcut_calls: RefCell::new(Vec::new()),
            update_check_result: Ok((false, None)),
            update_check_calls: RefCell::new(0),
            release_notes_result: Ok(String::new()),
            release_notes_calls: RefCell::new(Vec::new()),
            drive_list_result: Ok(serde_json::json!({})),
            drive_list_calls: RefCell::new(Vec::new()),
            drive_backup_result: Ok(true),
            drive_backup_calls: RefCell::new(Vec::new()),
            drive_restore_result: Ok(
                serde_json::json!({"ok": true, "message": "restored", "results": []}),
            ),
            drive_restore_calls: RefCell::new(Vec::new()),
            drive_log: String::new(),
            older_version_result: Ok(sample_older_report()),
            older_version_log: String::new(),
            older_version_calls: RefCell::new(Vec::new()),
            linux_steam_kill_result: true,
            linux_steam_kill_log: String::new(),
            linux_steam_kill_calls: RefCell::new(0),
            linux_steam_status_result: false,
            linux_steam_status_calls: RefCell::new(0),
            linux_steam_start_result: "SUCCESS".to_string(),
            linux_steam_start_log: String::new(),
            linux_steam_start_calls: RefCell::new(Vec::new()),
            batch_result: Ok(sff_cli::BatchReport {
                total: 0,
                dry_run: false,
                succeeded: Vec::new(),
                failed: Vec::new(),
            }),
            batch_log: String::new(),
            batch_calls: RefCell::new(Vec::new()),
            linux_setup_result: Ok(serde_json::json!({"installed": true})),
            linux_setup_log: String::new(),
            linux_setup_calls: RefCell::new(Vec::new()),
            download_result: true,
            download_log: "[native] Depot 100 done".to_string(),
            download_calls: RefCell::new(Vec::new()),
            queue_run_summary: sff_core::worker_pool::QueueRunSummary::default(),
            queue_run_error: None,
            queue_run_log: String::new(),
            queue_run_calls: RefCell::new(Vec::new()),
            add_game_report: sff_core::add_game::AddGameReport {
                app_id: String::new(),
                game_name: String::new(),
                lua_path: PathBuf::new(),
                lua_installed: false,
                manifest_ids: std::collections::BTreeMap::new(),
                manifest_paths: Vec::new(),
                missing_depots: Vec::new(),
                pins_written: 0,
                keys_added: 0,
                acf_path: None,
                plan_path: None,
                library_added: false,
            },
            add_game_error: None,
            add_game_log: String::new(),
            add_game_calls: RefCell::new(Vec::new()),
            remove_game_report: sff_core::remove_game::RemoveGameReport {
                app_id: String::new(),
                lua_removed: false,
                acf_path: None,
                manifests_deleted: 0,
                keys_removed: 0,
            },
            remove_game_error: None,
            remove_game_log: String::new(),
            remove_game_calls: RefCell::new(Vec::new()),
        }
    }
}

impl CliRuntime for FakeRuntime {
    fn run_rclone(&self, argv: &[String]) -> (i32, String) {
        self.rclone_calls.borrow_mut().push(argv.to_vec());
        if argv.get(1).map(String::as_str) == Some("copyto")
            && let Some(source) = argv.get(2)
            && let Ok(text) = fs::read_to_string(source)
        {
            *self.captured_meta.borrow_mut() = Some(text);
        }
        self.rclone_result.clone()
    }

    fn authorize_drive(&self, data_dir: &Path, log: &dyn Fn(&str)) -> bool {
        self.authorize_dirs
            .borrow_mut()
            .push(data_dir.to_path_buf());
        log(&self.authorize_log);
        self.authorize_result
    }

    fn run_add_game(
        &self,
        config: &AddGameCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<sff_core::add_game::AddGameReport, String> {
        self.add_game_calls.borrow_mut().push(config.clone());
        if !self.add_game_log.is_empty() {
            log(&self.add_game_log);
        }
        if let Some(err) = &self.add_game_error {
            return Err(err.clone());
        }
        Ok(self.add_game_report.clone())
    }

    fn run_remove_game(
        &self,
        config: &RemoveGameCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<sff_core::remove_game::RemoveGameReport, String> {
        self.remove_game_calls.borrow_mut().push(config.clone());
        if !self.remove_game_log.is_empty() {
            log(&self.remove_game_log);
        }
        if let Some(err) = &self.remove_game_error {
            return Err(err.clone());
        }
        Ok(self.remove_game_report.clone())
    }

    fn run_fix_game(&self, config: &FixGameCliConfig, log: &dyn Fn(&str)) -> bool {
        self.fix_game_calls.borrow_mut().push(config.clone());
        log(&self.fix_game_log);
        self.fix_game_result
    }

    fn run_steamauto(
        &self,
        config: &SteamautoCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<i32, String> {
        self.steamauto_calls.borrow_mut().push(config.clone());
        if !self.steamauto_log.is_empty() {
            log(&self.steamauto_log);
        }
        if let Some(err) = &self.steamauto_error {
            return Err(err.clone());
        }
        self.steamauto_exit.clone()
    }

    fn run_online_fix(&self, config: &OnlineFixCliConfig, log: &dyn Fn(&str)) -> bool {
        self.online_fix_calls.borrow_mut().push(config.clone());
        if !self.online_fix_log.is_empty() {
            log(&self.online_fix_log);
        }
        self.online_fix_result
    }

    fn run_unpack(&self, config: &UnpackCliConfig, log: &dyn Fn(&str)) -> usize {
        self.unpack_calls.borrow_mut().push(config.clone());
        if !self.unpack_log.is_empty() {
            log(&self.unpack_log);
        }
        self.unpack_count
    }

    fn run_crack_fix(&self, config: &CrackFixCliConfig, log: &dyn Fn(&str)) -> (bool, String) {
        self.crack_fix_calls.borrow_mut().push(config.clone());
        if !self.crack_fix_log.is_empty() {
            log(&self.crack_fix_log);
        }
        self.crack_fix_result.clone()
    }

    fn manifest_check(
        &self,
        tracking_dir: &Path,
        log: &dyn Fn(&str),
    ) -> Result<Vec<sff_core::update_check::UpdateCheck>, String> {
        self.manifest_check_calls
            .borrow_mut()
            .push(tracking_dir.to_path_buf());
        if !self.manifest_check_log.is_empty() {
            log(&self.manifest_check_log);
        }
        self.manifest_check_result.clone()
    }

    fn run_dlc_check(
        &self,
        config: &DlcCheckCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<Vec<sff_core::dlc::ParsedDlc>, String> {
        self.dlc_check_calls.borrow_mut().push(config.clone());
        if !self.dlc_check_log.is_empty() {
            log(&self.dlc_check_log);
        }
        self.dlc_check_result.clone()
    }

    fn run_gen_emu(&self, config: &GenEmuCliConfig, log: &dyn Fn(&str)) -> Result<(), String> {
        self.gen_emu_calls.borrow_mut().push(config.clone());
        if !self.gen_emu_log.is_empty() {
            log(&self.gen_emu_log);
        }
        self.gen_emu_result.clone()
    }

    fn run_linux_achievements(
        &self,
        config: &LinuxAchievementsCliConfig,
        log: &dyn Fn(&str),
    ) -> bool {
        self.linux_achievements_calls
            .borrow_mut()
            .push(config.clone());
        if !self.linux_achievements_log.is_empty() {
            log(&self.linux_achievements_log);
        }
        self.linux_achievements_result
    }

    fn run_shortcut(&self, config: &LinuxShortcutCliConfig, log: &dyn Fn(&str)) -> bool {
        self.shortcut_calls.borrow_mut().push(config.clone());
        if !self.shortcut_log.is_empty() {
            log(&self.shortcut_log);
        }
        self.shortcut_result
    }

    fn check_update(
        &self,
        log: &dyn Fn(&str),
    ) -> Result<(bool, Option<serde_json::Value>), String> {
        *self.update_check_calls.borrow_mut() += 1;
        log("[update] fake check");
        self.update_check_result.clone()
    }

    fn release_notes(&self, version: &str, log: &dyn Fn(&str)) -> Result<String, String> {
        self.release_notes_calls
            .borrow_mut()
            .push(version.to_string());
        log("[update] fake notes");
        self.release_notes_result.clone()
    }

    fn linux_setup(
        &self,
        config: &LinuxSetupCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<serde_json::Value, String> {
        self.linux_setup_calls.borrow_mut().push(config.clone());
        if !self.linux_setup_log.is_empty() {
            log(&self.linux_setup_log);
        }
        self.linux_setup_result.clone()
    }

    fn run_batch(
        &self,
        config: &BatchCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<sff_cli::BatchReport, String> {
        self.batch_calls.borrow_mut().push(config.clone());
        if !self.batch_log.is_empty() {
            log(&self.batch_log);
        }
        self.batch_result.clone()
    }

    fn linux_steam_kill(&self, log: &dyn Fn(&str)) -> bool {
        *self.linux_steam_kill_calls.borrow_mut() += 1;
        if !self.linux_steam_kill_log.is_empty() {
            log(&self.linux_steam_kill_log);
        }
        self.linux_steam_kill_result
    }

    fn linux_steam_status(&self) -> bool {
        *self.linux_steam_status_calls.borrow_mut() += 1;
        self.linux_steam_status_result
    }

    fn linux_steam_start(&self, config: &LinuxSteamStartCliConfig, log: &dyn Fn(&str)) -> String {
        self.linux_steam_start_calls
            .borrow_mut()
            .push(config.clone());
        if !self.linux_steam_start_log.is_empty() {
            log(&self.linux_steam_start_log);
        }
        self.linux_steam_start_result.clone()
    }

    fn run_older_version(
        &self,
        config: &OlderVersionCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<sff_core::older_version::OlderVersionReport, String> {
        self.older_version_calls.borrow_mut().push(config.clone());
        if !self.older_version_log.is_empty() {
            log(&self.older_version_log);
        }
        self.older_version_result.clone()
    }

    fn drive_list(
        &self,
        data_dir: &std::path::Path,
        log: &dyn Fn(&str),
    ) -> Result<serde_json::Value, String> {
        self.drive_list_calls
            .borrow_mut()
            .push(data_dir.to_path_buf());
        if !self.drive_log.is_empty() {
            log(&self.drive_log);
        }
        self.drive_list_result.clone()
    }

    fn drive_backup(
        &self,
        data_dir: &std::path::Path,
        entry: &serde_json::Value,
        log: &dyn Fn(&str),
    ) -> Result<bool, String> {
        self.drive_backup_calls
            .borrow_mut()
            .push((data_dir.to_path_buf(), entry.clone()));
        if !self.drive_log.is_empty() {
            log(&self.drive_log);
        }
        self.drive_backup_result.clone()
    }

    fn drive_restore(
        &self,
        data_dir: &std::path::Path,
        entry: &serde_json::Value,
        backup_root: &std::path::Path,
        timestamp: &str,
        log: &dyn Fn(&str),
    ) -> Result<serde_json::Value, String> {
        self.drive_restore_calls.borrow_mut().push((
            data_dir.to_path_buf(),
            entry.clone(),
            backup_root.to_path_buf(),
            timestamp.to_string(),
        ));
        if !self.drive_log.is_empty() {
            log(&self.drive_log);
        }
        self.drive_restore_result.clone()
    }

    fn download_depot(
        &self,
        config: &DownloadCliConfig,
        log: &dyn Fn(&str),
        progress: &(dyn Fn(u64, u64) + Sync),
        _cancel: &(dyn Fn() -> bool + Sync),
    ) -> bool {
        self.download_calls.borrow_mut().push(config.clone());
        log(&self.download_log);
        progress(100, 100);
        self.download_result
    }

    fn queue_run(
        &self,
        config: &QueueRunCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<sff_core::worker_pool::QueueRunSummary, String> {
        self.queue_run_calls.borrow_mut().push(config.clone());
        if !self.queue_run_log.is_empty() {
            log(&self.queue_run_log);
        }
        if let Some(err) = &self.queue_run_error {
            return Err(err.clone());
        }
        Ok(self.queue_run_summary)
    }
}

fn run_with_fake(args: &[&str], runtime: &FakeRuntime) -> (i32, String, String) {
    let owned: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = run_with(&owned, &mut stdout, &mut stderr, runtime);
    (
        code,
        String::from_utf8_lossy(&stdout).into_owned(),
        String::from_utf8_lossy(&stderr).into_owned(),
    )
}

#[test]
fn cloud_scan_rclone_invokes_runner_and_prints_listing() {
    let dir = TempDir::new("scan_rclone_cli");
    let remote = dir.path().join("remote-cache");
    let game_dir = remote.join("730 - CS2");
    fs::create_dir_all(&game_dir).unwrap();
    fs::write(
        game_dir.join("steamidra_meta.json"),
        r#"{"schema_version":2,"app_id":730,"game_name":"Counter-Strike 2","sources":[{"source_path":"/saves/cs2"}],"backed_up_at":"2025-01-01T00:00:00Z"}"#,
    )
    .unwrap();
    let runtime = FakeRuntime::new();
    let (code, stdout, stderr) = run_with_fake(
        &[
            "cloud",
            "scan-rclone",
            "rclone",
            "remote:backups",
            remote.to_string_lossy().as_ref(),
        ],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    let listing: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(listing["All Backups"]["folder_path"], "remote:backups");
    assert_eq!(listing["All Backups"]["games"][0]["app_id"], 730);
    assert_eq!(
        listing["All Backups"]["games"][0]["game_name"],
        "Counter-Strike 2"
    );
    let calls = runtime.rclone_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0][0], "rclone");
    assert_eq!(calls[0][1], "copy");
    assert_eq!(calls[0][2], "remote:backups/SteaMidraAllSaves");
    assert_eq!(calls[0][3], remote.display().to_string());
    assert!(calls[0].contains(&"--include".to_string()));
    drop(calls);

    let failing = FakeRuntime {
        rclone_result: (1, "permission denied".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(
        &[
            "cloud",
            "scan-rclone",
            "rclone",
            "remote:backups",
            remote.to_string_lossy().as_ref(),
        ],
        &failing,
    );
    assert_eq!(code, 1);
    assert!(stderr.contains("permission denied"));
}

#[test]
fn cloud_backup_rclone_reads_entry_and_uploads_sources_and_meta() {
    let dir = TempDir::new("backup_rclone_cli");
    let save = dir.path().join("save");
    fs::create_dir_all(&save).unwrap();
    fs::write(save.join("slot.sav"), b"slot").unwrap();
    let entry = dir.path().join("entry.json");
    fs::write(
        &entry,
        serde_json::json!({
            "label": "730 - CS2",
            "app_id": 730,
            "game_name": "Counter-Strike 2",
            "location": "Games",
            "sources": [{
                "source_path": save.display().to_string(),
                "storage_path": "01_save"
            }]
        })
        .to_string(),
    )
    .unwrap();
    let runtime = FakeRuntime::new();
    let (code, stdout, stderr) = run_with_fake(
        &[
            "cloud",
            "backup-rclone",
            entry.to_string_lossy().as_ref(),
            "rclone",
            "remote:backups/",
            "2025-01-01T00:00:00Z",
        ],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Uploaded: 730 - CS2"));
    let calls = runtime.rclone_calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0][1], "copy");
    assert_eq!(
        calls[0][3],
        "remote:backups/SteaMidraAllSaves/730 - CS2/01_save"
    );
    assert_eq!(calls[1][1], "copyto");
    assert!(calls[1][3].ends_with("/steamidra_meta.json"));
    drop(calls);
    let meta: serde_json::Value =
        serde_json::from_str(runtime.captured_meta.borrow().as_deref().unwrap()).unwrap();
    assert_eq!(meta["schema_version"], 2);
    assert_eq!(meta["app_id"], 730);
    assert_eq!(meta["backed_up_at"], "2025-01-01T00:00:00Z");
}

#[test]
fn cloud_authorize_drive_uses_runtime_and_reports_result() {
    let dir = TempDir::new("authorize_drive_cli");
    let runtime = FakeRuntime::new();
    let (code, stdout, stderr) = run_with_fake(
        &[
            "cloud",
            "authorize-drive",
            dir.path().to_string_lossy().as_ref(),
        ],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("[OK] Google Drive connected."));
    assert_eq!(
        runtime.authorize_dirs.borrow().as_slice(),
        &[dir.path().to_path_buf()]
    );

    let failing = FakeRuntime {
        authorize_result: false,
        authorize_log: "[!] Google Drive not available in this build.".to_string(),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) = run_with_fake(
        &[
            "cloud",
            "authorize-drive",
            dir.path().to_string_lossy().as_ref(),
        ],
        &failing,
    );
    assert_eq!(code, 1);
    assert!(stderr.contains("google drive authorization failed"));
    assert!(stdout.contains("[!] Google Drive not available in this build."));
}

#[test]
fn fix_game_command_parses_options_wires_runtime_and_reports_result() {
    let dir = TempDir::new("fix_game_cli");
    let game = dir.path().join("game");
    let saves = dir.path().join("saves");
    let cache = dir.path().join("cache");
    let third_party = dir.path().join("third_party");
    let game_s = game.to_string_lossy().into_owned();
    let saves_s = saves.to_string_lossy().into_owned();
    let cache_s = cache.to_string_lossy().into_owned();
    let third_party_s = third_party.to_string_lossy().into_owned();
    let runtime = FakeRuntime::new();
    let args = [
        "fix-game",
        "730",
        game_s.as_str(),
        saves_s.as_str(),
        cache_s.as_str(),
        third_party_s.as_str(),
        "--mode",
        "coldclient_advanced",
        "--language",
        "french",
        "--steam-id",
        "76561198000000001",
        "--player-name",
        "Bob",
        "--api-key",
        "KEY123",
        "--avatar",
        "avatar.png",
        "--default-avatar",
        "SFF.png",
        "--skip-drm",
        "--skip-steamstub",
        "--no-steamless-experimental",
        "--skip-goldberg-update",
        "--no-launch-script",
        "--simple-settings",
        "--gse-auth",
        "login",
        "--gse-username",
        "alice",
        "--gse-password",
        "pw",
        "--linux-wine",
        "--gse-config-exe",
        "gse.exe",
        "--gse-run-dir",
        "gse-run",
        "--steamless",
        "steamless.dll",
        "--dotnet",
        "dotnet",
        "--wine-path",
        "wine",
    ];
    let (code, stdout, stderr) = run_with_fake(&args, &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("=== Fix Game Complete ==="));
    let calls = runtime.fix_game_calls.borrow();
    assert_eq!(calls.len(), 1);
    let config = &calls[0];
    assert_eq!(config.options.app_id, 730);
    assert_eq!(config.options.game_dir, game);
    assert_eq!(config.options.gbe_saves_root, saves);
    assert_eq!(config.cache_dir, cache);
    assert_eq!(config.third_party_dir, third_party);
    assert_eq!(config.options.emu_mode, "coldclient_advanced");
    assert_eq!(config.options.language, "french");
    assert_eq!(config.options.steam_id, "76561198000000001");
    assert_eq!(config.options.player_name, "Bob");
    assert_eq!(config.options.steam_web_api_key.as_deref(), Some("KEY123"));
    assert_eq!(
        config.options.avatar_path,
        Some(PathBuf::from("avatar.png"))
    );
    assert_eq!(
        config.options.default_avatar_path,
        Some(PathBuf::from("SFF.png"))
    );
    assert!(config.options.skip_drm_check);
    assert!(config.options.skip_steamstub);
    assert!(!config.options.steamless_experimental);
    assert!(config.options.skip_goldberg_update);
    assert!(!config.options.create_launch_bat);
    assert!(config.options.simple_settings);
    assert_eq!(config.options.gse_auth_mode, "login");
    assert_eq!(config.options.gse_username, "alice");
    assert_eq!(config.options.gse_password, "pw");
    assert!(config.options.is_linux);
    assert!(!config.options.linux_native);
    assert_eq!(config.gse_config_exe, Some(PathBuf::from("gse.exe")));
    assert_eq!(config.gse_run_dir, Some(PathBuf::from("gse-run")));
    assert_eq!(config.steamless_path, Some(PathBuf::from("steamless.dll")));
    assert_eq!(config.dotnet_path, Some(PathBuf::from("dotnet")));
    assert_eq!(config.wine_path, Some(PathBuf::from("wine")));
    drop(calls);

    let failing = FakeRuntime {
        fix_game_result: false,
        ..FakeRuntime::new()
    };
    let minimal = [
        "fix-game",
        "440",
        game_s.as_str(),
        saves_s.as_str(),
        cache_s.as_str(),
        third_party_s.as_str(),
        "--linux-native",
    ];
    let (code, stdout, stderr) = run_with_fake(&minimal, &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("fix game failed"));
    assert!(stdout.contains("=== Fix Game Complete ==="));
    let calls = failing.fix_game_calls.borrow();
    assert!(calls[0].options.is_linux);
    assert!(calls[0].options.linux_native);
    drop(calls);

    let (code, _, stderr) = run_with_fake(
        &[
            "fix-game",
            "not-a-number",
            game_s.as_str(),
            saves_s.as_str(),
            cache_s.as_str(),
            third_party_s.as_str(),
        ],
        &runtime,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <app_id>"));
    let (code, _, stderr) = run_with_fake(
        &[
            "fix-game",
            "730",
            game_s.as_str(),
            saves_s.as_str(),
            cache_s.as_str(),
            third_party_s.as_str(),
            "--gse-auth",
            "bogus",
        ],
        &runtime,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid --gse-auth"));
}

#[test]
fn download_depot_command_parses_options_wires_runtime_and_reports_result() {
    let dir = TempDir::new("download_depot_cli");
    let out = dir.path().join("out");
    let manifest = dir.path().join("manifest.bin");
    let out_s = out.to_string_lossy().into_owned();
    let manifest_s = manifest.to_string_lossy().into_owned();
    let key = "aa".repeat(32);
    let runtime = FakeRuntime::new();
    let args = [
        "download",
        "depot",
        "730",
        "731",
        "123456",
        key.as_str(),
        out_s.as_str(),
        "--manifest",
        manifest_s.as_str(),
        "--os",
        "linux",
        "--include",
        "Data",
        "--include",
        "bin",
        "--workers",
        "4",
        "--max-hosts",
        "2",
        "--throttle",
        "1024",
        "--cell",
        "7",
        "--max-servers",
        "5",
        "--no-cm",
    ];
    let (code, stdout, stderr) = run_with_fake(&args, &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("[native] Depot 100 done"));
    assert!(stdout.contains("[progress] 100/100"));
    let calls = runtime.download_calls.borrow();
    assert_eq!(calls.len(), 1);
    let config = &calls[0];
    assert_eq!(config.app_id, 730);
    assert_eq!(config.depot_id, 731);
    assert_eq!(config.manifest_gid, 123456);
    assert_eq!(config.depot_key_hex, key);
    assert_eq!(config.output_dir, out);
    assert_eq!(config.manifest_path, Some(manifest));
    assert_eq!(config.os_filter, "linux");
    assert_eq!(
        config.include_dirs,
        vec!["Data".to_string(), "bin".to_string()]
    );
    assert_eq!(config.max_workers, 4);
    assert_eq!(config.max_hosts, 2);
    assert_eq!(config.throttle_rate, 1024);
    assert_eq!(config.cell_id, 7);
    assert_eq!(config.max_servers, 5);
    assert!(!config.use_cm);
    drop(calls);

    let failing = FakeRuntime {
        download_result: false,
        ..FakeRuntime::new()
    };
    let minimal = [
        "download",
        "depot",
        "100",
        "101",
        "200",
        key.as_str(),
        out_s.as_str(),
    ];
    let (code, stdout, stderr) = run_with_fake(&minimal, &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("download failed"));
    assert!(stdout.contains("[native] Depot 100 done"));
    let calls = failing.download_calls.borrow();
    assert_eq!(calls[0].manifest_path, None);
    assert_eq!(calls[0].os_filter, "all");
    assert_eq!(calls[0].include_dirs, Vec::<String>::new());
    assert_eq!(calls[0].max_workers, 0);
    assert_eq!(calls[0].max_hosts, 4);
    assert_eq!(calls[0].throttle_rate, 0);
    assert_eq!(calls[0].cell_id, 0);
    assert_eq!(calls[0].max_servers, 20);
    assert!(calls[0].use_cm);
    drop(calls);

    let (code, _, stderr) = run_with_fake(
        &[
            "download",
            "depot",
            "100",
            "101",
            "200",
            "not-a-key",
            out_s.as_str(),
        ],
        &runtime,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid depot key"));
    let (code, _, stderr) = run_with_fake(
        &[
            "download",
            "depot",
            "100",
            "101",
            "200",
            key.as_str(),
            out_s.as_str(),
            "--workers",
            "abc",
        ],
        &runtime,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid --workers"));
}

#[test]
fn queue_run_command_parses_options_wires_runtime_and_reports_summary() {
    let dir = TempDir::new("queue_run_cli");
    let data = dir.path().join("data");
    let plans = dir.path().join("plans");
    let out = dir.path().join("out");
    let data_s = data.to_string_lossy().into_owned();
    let plans_s = plans.to_string_lossy().into_owned();
    let out_s = out.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        queue_run_summary: sff_core::worker_pool::QueueRunSummary {
            started: 2,
            completed: 2,
            failed: 0,
            cancelled: 0,
            paused: 0,
        },
        queue_run_log: "[queue] workers finished".to_string(),
        ..FakeRuntime::new()
    };
    let args = [
        "queue",
        "run",
        data_s.as_str(),
        plans_s.as_str(),
        out_s.as_str(),
        "--concurrency",
        "3",
        "--max-retries",
        "2",
        "--no-cm",
    ];
    let (code, stdout, stderr) = run_with_fake(&args, &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("[queue] workers finished"));
    let json_line = stdout
        .lines()
        .find(|line| line.starts_with('{'))
        .expect("summary json");
    let summary: serde_json::Value = serde_json::from_str(json_line).unwrap();
    assert_eq!(summary["started"], 2);
    assert_eq!(summary["completed"], 2);
    assert_eq!(summary["failed"], 0);
    let calls = runtime.queue_run_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].data_dir, data);
    assert_eq!(calls[0].plans_dir, plans);
    assert_eq!(calls[0].output_root, out);
    assert_eq!(calls[0].concurrency, 3);
    assert_eq!(calls[0].max_retries, 2);
    assert!(!calls[0].use_cm);
    drop(calls);

    let failing = FakeRuntime {
        queue_run_summary: sff_core::worker_pool::QueueRunSummary {
            started: 1,
            completed: 0,
            failed: 1,
            cancelled: 0,
            paused: 0,
        },
        queue_run_log: String::new(),
        ..FakeRuntime::new()
    };
    let minimal = [
        "queue",
        "run",
        data_s.as_str(),
        plans_s.as_str(),
        out_s.as_str(),
    ];
    let (code, stdout, stderr) = run_with_fake(&minimal, &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("1 queue item(s) failed"));
    assert!(stdout.contains("\"failed\":1"));
    let calls = failing.queue_run_calls.borrow();
    assert_eq!(calls[0].concurrency, 2);
    assert_eq!(calls[0].max_retries, 1);
    assert!(calls[0].use_cm);
    drop(calls);

    let errored = FakeRuntime {
        queue_run_error: Some("plan missing".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&minimal, &errored);
    assert_eq!(code, 1);
    assert!(stderr.contains("plan missing"));

    let (code, _, stderr) = run_with_fake(
        &[
            "queue",
            "run",
            data_s.as_str(),
            plans_s.as_str(),
            out_s.as_str(),
            "--concurrency",
            "x",
        ],
        &runtime,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid --concurrency"));
}

#[test]
fn add_game_command_parses_options_wires_runtime_and_reports_summary() {
    let dir = TempDir::new("add_game_cli");
    let steam = dir.path().join("steam");
    let data = dir.path().join("data");
    let library = dir.path().join("library");
    let lua = dir.path().join("game.lua");
    let steam_s = steam.to_string_lossy().into_owned();
    let data_s = data.to_string_lossy().into_owned();
    let library_s = library.to_string_lossy().into_owned();
    let lua_s = lua.to_string_lossy().into_owned();
    let mut manifest_ids = std::collections::BTreeMap::new();
    manifest_ids.insert("731".to_string(), "555".to_string());
    manifest_ids.insert("732".to_string(), "666".to_string());
    let runtime = FakeRuntime {
        add_game_log: "Loading Lua".to_string(),
        add_game_report: sff_core::add_game::AddGameReport {
            app_id: "730".to_string(),
            game_name: "Test Game".to_string(),
            lua_path: data.join("saved_lua").join("730.lua"),
            lua_installed: true,
            manifest_ids,
            manifest_paths: vec![data.join("manifests").join("731_555.manifest")],
            missing_depots: vec!["999".to_string()],
            pins_written: 2,
            keys_added: 1,
            acf_path: None,
            plan_path: Some(data.join("plans").join("730.json")),
            library_added: false,
        },
        ..FakeRuntime::new()
    };
    let args = [
        "add-game",
        steam_s.as_str(),
        "730",
        "--lua",
        lua_s.as_str(),
        "--data-dir",
        data_s.as_str(),
        "--library",
        library_s.as_str(),
        "--source",
        "ryuu",
        "--ryuu-key",
        "rk",
        "--ryuu-premium",
        "--ryuu-branch",
        "beta",
        "--ryuu-file-type",
        "lua",
        "--hubcap-key",
        "hk",
        "--depotbox-key",
        "dk",
        "--manifesthub-key",
        "mk",
        "--use-hubcap",
        "--name",
        "Test Game",
        "--build-id",
        "42",
        "--pin",
        "731=555",
        "--pin",
        "732=666",
        "--decrypt",
        "--no-pin",
        "--no-acf",
        "--download-content",
        "--output-root",
        library_s.as_str(),
        "--no-cm",
    ];
    let (code, stdout, stderr) = run_with_fake(&args, &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Loading Lua"));
    let json_line = stdout
        .lines()
        .find(|line| line.starts_with('{'))
        .expect("summary json");
    let summary: serde_json::Value = serde_json::from_str(json_line).unwrap();
    assert_eq!(summary["app_id"], "730");
    assert_eq!(summary["game_name"], "Test Game");
    assert_eq!(summary["lua_installed"], true);
    assert_eq!(summary["manifests"], 2);
    assert_eq!(summary["pins_written"], 2);
    assert_eq!(summary["keys_added"], 1);
    assert_eq!(summary["missing_depots"][0], "999");
    assert!(summary["acf_path"].is_null());
    assert!(summary["plan_path"].as_str().unwrap().ends_with("730.json"));
    let calls = runtime.add_game_calls.borrow();
    assert_eq!(calls.len(), 1);
    let call = &calls[0];
    assert_eq!(call.steam_path, steam);
    assert_eq!(call.app_id, "730");
    assert_eq!(call.data_dir, data);
    assert_eq!(call.library_path.as_deref(), Some(library.as_path()));
    assert_eq!(call.lua_path.as_deref(), Some(lua.as_path()));
    assert_eq!(call.source, "ryuu");
    assert_eq!(call.ryuu_key.as_deref(), Some("rk"));
    assert!(call.ryuu_premium);
    assert_eq!(call.ryuu_branch.as_deref(), Some("beta"));
    assert_eq!(call.ryuu_file_type.as_deref(), Some("lua"));
    assert_eq!(call.hubcap_key.as_deref(), Some("hk"));
    assert_eq!(call.depotbox_key.as_deref(), Some("dk"));
    assert_eq!(call.manifesthub_key.as_deref(), Some("mk"));
    assert!(call.use_hubcap);
    assert_eq!(call.game_name.as_deref(), Some("Test Game"));
    assert_eq!(call.build_id.as_deref(), Some("42"));
    assert_eq!(
        call.manifest_overrides.get("731").map(String::as_str),
        Some("555")
    );
    assert_eq!(
        call.manifest_overrides.get("732").map(String::as_str),
        Some("666")
    );
    assert!(call.decrypt_manifests);
    assert!(!call.pin_manifests);
    assert!(!call.write_acf);
    assert!(call.download_content);
    assert_eq!(call.output_root.as_deref(), Some(library.as_path()));
    assert!(!call.use_cm);
    drop(calls);

    let defaults = FakeRuntime {
        add_game_report: sff_core::add_game::AddGameReport {
            app_id: "440".to_string(),
            game_name: "TF2".to_string(),
            lua_path: PathBuf::from("./saved_lua/440.lua"),
            lua_installed: true,
            manifest_ids: std::collections::BTreeMap::new(),
            manifest_paths: Vec::new(),
            missing_depots: Vec::new(),
            pins_written: 0,
            keys_added: 0,
            acf_path: None,
            plan_path: None,
            library_added: false,
        },
        ..FakeRuntime::new()
    };
    let minimal = ["add-game", steam_s.as_str(), "440", "--lua", lua_s.as_str()];
    let (code, stdout, stderr) = run_with_fake(&minimal, &defaults);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"manifests\":0"));
    let calls = defaults.add_game_calls.borrow();
    assert_eq!(calls[0].data_dir, PathBuf::from("."));
    assert_eq!(calls[0].source, "freelua");
    assert!(calls[0].pin_manifests);
    assert!(calls[0].write_acf);
    assert!(!calls[0].decrypt_manifests);
    assert!(!calls[0].use_hubcap);
    assert!(!calls[0].download_content);
    assert_eq!(calls[0].output_root, None);
    assert!(calls[0].use_cm);
    drop(calls);

    let errored = FakeRuntime {
        add_game_error: Some("lua fetch failed".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&minimal, &errored);
    assert_eq!(code, 1);
    assert!(stderr.contains("lua fetch failed"));

    let (code, _, stderr) = run_with_fake(
        &["add-game", steam_s.as_str(), "abc", "--lua", lua_s.as_str()],
        &defaults,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <app_id>: abc"));

    let (code, _, stderr) = run_with_fake(
        &[
            "add-game",
            steam_s.as_str(),
            "730",
            "--lua",
            lua_s.as_str(),
            "--pin",
            "not-a-pin",
        ],
        &defaults,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid --pin"));

    let (code, _, stderr) = run_with_fake(
        &[
            "add-game",
            steam_s.as_str(),
            "730",
            "--lua",
            lua_s.as_str(),
            "--source",
            "bogus",
        ],
        &defaults,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid --source"));
}

#[test]
fn remove_game_command_parses_options_wires_runtime_and_reports_summary() {
    let dir = TempDir::new("remove_game_cli");
    let steam = dir.path().join("steam");
    let acf = steam.join("steamapps").join("appmanifest_730.acf");
    let steam_s = steam.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        remove_game_log: "Removed Lua from Steam config".to_string(),
        remove_game_report: sff_core::remove_game::RemoveGameReport {
            app_id: "730".to_string(),
            lua_removed: true,
            acf_path: Some(acf.clone()),
            manifests_deleted: 2,
            keys_removed: 1,
        },
        ..FakeRuntime::new()
    };
    let args = [
        "remove-game",
        steam_s.as_str(),
        "730",
        "--full",
        "--remove-keys",
    ];
    let (code, stdout, stderr) = run_with_fake(&args, &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Removed Lua from Steam config"));
    let json_line = stdout
        .lines()
        .find(|line| line.starts_with('{'))
        .expect("summary json");
    let summary: serde_json::Value = serde_json::from_str(json_line).unwrap();
    assert_eq!(summary["app_id"], "730");
    assert_eq!(summary["lua_removed"], true);
    assert_eq!(summary["acf_removed"], true);
    assert_eq!(summary["manifests_deleted"], 2);
    assert_eq!(summary["keys_removed"], 1);
    let calls = runtime.remove_game_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].steam_path, steam);
    assert_eq!(calls[0].app_id, "730");
    assert_eq!(
        calls[0].scope,
        sff_core::remove_game::RemoveGameScope::FullWithKeys
    );
    drop(calls);

    let minimal = FakeRuntime {
        remove_game_report: sff_core::remove_game::RemoveGameReport {
            app_id: "440".to_string(),
            lua_removed: false,
            acf_path: None,
            manifests_deleted: 0,
            keys_removed: 0,
        },
        ..FakeRuntime::new()
    };
    let base = ["remove-game", steam_s.as_str(), "440"];
    let (code, stdout, stderr) = run_with_fake(&base, &minimal);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"lua_removed\":false"));
    let calls = minimal.remove_game_calls.borrow();
    assert_eq!(
        calls[0].scope,
        sff_core::remove_game::RemoveGameScope::LuaOnly
    );
    drop(calls);

    let (code, _, stderr) = run_with_fake(
        &["remove-game", steam_s.as_str(), "440", "--full"],
        &minimal,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        minimal.remove_game_calls.borrow()[1].scope,
        sff_core::remove_game::RemoveGameScope::Full
    );

    let errored = FakeRuntime {
        remove_game_error: Some("ACF parse error".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&base, &errored);
    assert_eq!(code, 1);
    assert!(stderr.contains("ACF parse error"));

    let (code, _, stderr) = run_with_fake(&["remove-game", steam_s.as_str(), "abc"], &minimal);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <app_id>: abc"));

    let (code, _, stderr) = run_with_fake(
        &["remove-game", steam_s.as_str(), "440", "--bogus"],
        &minimal,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("unknown remove-game option: --bogus"));
}

#[test]
fn steamauto_command_parses_options_wires_runtime_and_reports_exit() {
    let dir = TempDir::new("steamauto_cli");
    let game = dir.path().join("game");
    let data = dir.path().join("data");
    let third_party = dir.path().join("third_party");
    let cli = dir.path().join("SteamAutoCrack.CLI.exe");
    let game_s = game.to_string_lossy().into_owned();
    let data_s = data.to_string_lossy().into_owned();
    let third_s = third_party.to_string_lossy().into_owned();
    let cli_s = cli.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        steamauto_exit: Ok(0),
        steamauto_log: "SteamAutoCrack done".to_string(),
        ..FakeRuntime::new()
    };
    let args = [
        "steamauto",
        "730",
        game_s.as_str(),
        "--mode",
        "steamless_only",
        "--cli",
        cli_s.as_str(),
        "--data-dir",
        data_s.as_str(),
        "--third-party",
        third_s.as_str(),
        "--api-key",
        "custom",
    ];
    let (code, stdout, stderr) = run_with_fake(&args, &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("SteamAutoCrack done"));
    let summary: serde_json::Value = serde_json::from_str(
        stdout
            .lines()
            .find(|line| line.starts_with('{'))
            .expect("summary json"),
    )
    .unwrap();
    assert_eq!(summary["exit_code"], 0);
    let calls = runtime.steamauto_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].app_id, "730");
    assert_eq!(calls[0].game_dir, game);
    assert_eq!(calls[0].mode, "steamless_only");
    assert_eq!(calls[0].cli_path.as_deref(), Some(cli.as_path()));
    assert_eq!(calls[0].data_dir, data);
    assert_eq!(calls[0].third_party_dir, third_party);
    assert_eq!(calls[0].api_key, "custom");
    drop(calls);

    let minimal = FakeRuntime::new();
    let (code, _, stderr) = run_with_fake(&["steamauto", "440", game_s.as_str()], &minimal);
    assert_eq!(code, 0, "stderr: {stderr}");
    let calls = minimal.steamauto_calls.borrow();
    assert_eq!(calls[0].mode, "full");
    assert_eq!(calls[0].cli_path, None);
    assert_eq!(calls[0].data_dir, PathBuf::from("."));
    assert_eq!(calls[0].third_party_dir, PathBuf::from("third_party"));
    assert_eq!(calls[0].api_key, sff_core::strings::steam_web_api_key());
    drop(calls);

    let errored = FakeRuntime {
        steamauto_error: Some("cli blew up".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["steamauto", "440", game_s.as_str()], &errored);
    assert_eq!(code, 1);
    assert!(stderr.contains("cli blew up"));

    let (code, _, stderr) = run_with_fake(&["steamauto", "abc", game_s.as_str()], &minimal);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <app_id>: abc"));

    let (code, _, stderr) = run_with_fake(
        &["steamauto", "440", game_s.as_str(), "--mode", "weird"],
        &minimal,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid --mode: weird"));

    let (code, _, stderr) = run_with_fake(&["steamauto", "440"], &minimal);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <game_dir>"));
}

#[test]
fn online_fix_command_parses_options_wires_runtime_and_reports_result() {
    let dir = TempDir::new("online_fix_cli");
    let data = dir.path().join("data");
    let data_s = data.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        online_fix_log: "Found: https://online-fix.me/games/hades".to_string(),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) = run_with_fake(
        &["online-fix", "Hades", "--data-dir", data_s.as_str()],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Found: https://online-fix.me/games/hades"));
    let calls = runtime.online_fix_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].game_name, "Hades");
    assert_eq!(calls[0].data_dir, data);
    drop(calls);

    let minimal = FakeRuntime::new();
    let (code, _, stderr) = run_with_fake(&["online-fix", "Hades"], &minimal);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(
        minimal.online_fix_calls.borrow()[0].data_dir,
        PathBuf::from(".")
    );

    let failing = FakeRuntime {
        online_fix_result: false,
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["online-fix", "Hades"], &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("online fix failed"));

    let (code, _, stderr) = run_with_fake(&["online-fix"], &minimal);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <game_name>"));
}

#[test]
fn unpack_command_parses_options_wires_runtime_and_reports_count() {
    let dir = TempDir::new("unpack_cli");
    let game = dir.path().join("game");
    let third_party = dir.path().join("third_party");
    let steamless = dir.path().join("Steamless.CLI.exe");
    let dotnet = dir.path().join("dotnet");
    let wine = dir.path().join("wine");
    let game_s = game.to_string_lossy().into_owned();
    let third_s = third_party.to_string_lossy().into_owned();
    let steamless_s = steamless.to_string_lossy().into_owned();
    let dotnet_s = dotnet.to_string_lossy().into_owned();
    let wine_s = wine.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        unpack_count: 2,
        unpack_log: "✓ Unpacked SteamStub from game.exe".to_string(),
        ..FakeRuntime::new()
    };
    let args = [
        "unpack",
        game_s.as_str(),
        "--third-party",
        third_s.as_str(),
        "--steamless",
        steamless_s.as_str(),
        "--dotnet",
        dotnet_s.as_str(),
        "--wine-path",
        wine_s.as_str(),
        "--experimental",
    ];
    let (code, stdout, stderr) = run_with_fake(&args, &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Unpacked SteamStub from game.exe"));
    let summary: serde_json::Value = serde_json::from_str(
        stdout
            .lines()
            .find(|line| line.starts_with('{'))
            .expect("summary json"),
    )
    .unwrap();
    assert_eq!(summary["count"], 2);
    assert_eq!(summary["mode"], "unpack");
    let calls = runtime.unpack_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].game_dir, game);
    assert_eq!(calls[0].third_party_dir, third_party);
    assert_eq!(
        calls[0].steamless_path.as_deref(),
        Some(steamless.as_path())
    );
    assert_eq!(calls[0].dotnet_path.as_deref(), Some(dotnet.as_path()));
    assert_eq!(calls[0].wine_path.as_deref(), Some(wine.as_path()));
    assert!(calls[0].experimental);
    assert!(!calls[0].restore);
    drop(calls);

    let minimal = FakeRuntime::new();
    let (code, stdout, stderr) = run_with_fake(&["unpack", game_s.as_str(), "--restore"], &minimal);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"mode\":\"restore\""));
    let calls = minimal.unpack_calls.borrow();
    assert_eq!(calls[0].third_party_dir, PathBuf::from("third_party"));
    assert_eq!(calls[0].steamless_path, None);
    assert!(calls[0].restore);
    drop(calls);

    let (code, _, stderr) = run_with_fake(&["unpack"], &minimal);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <game_dir>"));
}

#[test]
fn crack_fix_command_parses_options_wires_runtime_and_reports_outcome() {
    let dir = TempDir::new("crack_fix_cli");
    let game = dir.path().join("game");
    let data = dir.path().join("data");
    let game_s = game.to_string_lossy().into_owned();
    let data_s = data.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        crack_fix_result: (true, "Crack fix 'hades.zip' applied to Hades.".to_string()),
        crack_fix_log: "Downloaded: hades.zip (12 KB)".to_string(),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) = run_with_fake(
        &[
            "crack-fix",
            "Hades",
            game_s.as_str(),
            "--data-dir",
            data_s.as_str(),
            "--game-index",
            "1",
            "--fix-index",
            "2",
            "--yes",
        ],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Downloaded: hades.zip (12 KB)"));
    let summary: serde_json::Value = serde_json::from_str(
        stdout
            .lines()
            .find(|line| line.starts_with('{'))
            .expect("summary json"),
    )
    .unwrap();
    assert_eq!(summary["ok"], true);
    assert_eq!(
        summary["message"],
        "Crack fix 'hades.zip' applied to Hades."
    );
    let calls = runtime.crack_fix_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].game_name, "Hades");
    assert_eq!(calls[0].game_folder, game);
    assert_eq!(calls[0].data_dir, data);
    assert_eq!(calls[0].game_index, 1);
    assert_eq!(calls[0].fix_index, 2);
    assert!(calls[0].yes);
    drop(calls);

    let minimal = FakeRuntime {
        crack_fix_result: (true, "applied".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["crack-fix", "Hades", game_s.as_str()], &minimal);
    assert_eq!(code, 0, "stderr: {stderr}");
    let calls = minimal.crack_fix_calls.borrow();
    assert_eq!(calls[0].data_dir, PathBuf::from("."));
    assert_eq!(calls[0].game_index, 0);
    assert_eq!(calls[0].fix_index, 0);
    assert!(!calls[0].yes);
    drop(calls);

    let failed = FakeRuntime {
        crack_fix_result: (false, "No crack selected.".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["crack-fix", "Hades", game_s.as_str()], &failed);
    assert_eq!(code, 1);
    assert!(stderr.contains("No crack selected."));

    let (code, _, stderr) = run_with_fake(
        &["crack-fix", "Hades", game_s.as_str(), "--game-index", "abc"],
        &minimal,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid --game-index: abc"));

    let (code, _, stderr) = run_with_fake(&["crack-fix", "Hades"], &minimal);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <game_folder>"));
}

#[test]
fn manifest_check_command_parses_wires_runtime_and_prints_statuses() {
    let dir = TempDir::new("manifest_check_cli");
    let tracking = dir.path().join("depots");
    let tracking_s = tracking.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        manifest_check_result: Ok(vec![
            sff_core::update_check::UpdateCheck {
                app_id: "730".to_string(),
                status: sff_core::update_check::UpdateStatus::UpdateAvailable,
                detail: "depot 731: 555.. -> 666..".to_string(),
            },
            sff_core::update_check::UpdateCheck {
                app_id: "440".to_string(),
                status: sff_core::update_check::UpdateStatus::UpToDate,
                detail: String::new(),
            },
        ]),
        manifest_check_log: "Checked 2 app(s)".to_string(),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) =
        run_with_fake(&["manifest", "check", tracking_s.as_str()], &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Checked 2 app(s)"));
    let listing: serde_json::Value = serde_json::from_str(
        stdout
            .lines()
            .find(|line| line.starts_with('['))
            .expect("summary json"),
    )
    .unwrap();
    assert_eq!(listing[0]["app_id"], "730");
    assert_eq!(listing[0]["status"], "update_available");
    assert_eq!(listing[1]["status"], "up_to_date");
    assert_eq!(runtime.manifest_check_calls.borrow()[0], tracking);

    let failing = FakeRuntime {
        manifest_check_result: Err("tracking dir unreadable".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["manifest", "check", tracking_s.as_str()], &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("tracking dir unreadable"));

    let (code, _, stderr) = run_with_fake(&["manifest", "check"], &runtime);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <tracking_dir>"));
}

#[test]
fn dlc_check_command_parses_options_wires_runtime_and_prints_dlcs() {
    let dir = TempDir::new("dlc_check_cli");
    let steam = dir.path().join("steam");
    let steam_s = steam.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        dlc_check_result: Ok(vec![
            sff_core::dlc::ParsedDlc {
                id: 200,
                name: "Expansion".to_string(),
                release_state: "released".to_string(),
                kind: sff_core::dlc::DlcType::Depot,
                in_applist: true,
            },
            sff_core::dlc::ParsedDlc {
                id: 300,
                name: "Bonus".to_string(),
                release_state: "released".to_string(),
                kind: sff_core::dlc::DlcType::NotDepot,
                in_applist: false,
            },
        ]),
        dlc_check_log: "Found 2 DLC(s)".to_string(),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) = run_with_fake(
        &["dlc", "check", "730", "--steam", steam_s.as_str()],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Found 2 DLC(s)"));
    let listing: serde_json::Value = serde_json::from_str(
        stdout
            .lines()
            .find(|line| line.starts_with('['))
            .expect("dlc json"),
    )
    .unwrap();
    assert_eq!(listing[0]["id"], 200);
    assert_eq!(listing[0]["kind"], "depot");
    assert_eq!(listing[0]["in_applist"], true);
    assert_eq!(listing[1]["kind"], "not_depot");
    let calls = runtime.dlc_check_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].app_id, 730);
    assert_eq!(calls[0].steam_path.as_deref(), Some(steam.as_path()));
    drop(calls);

    let minimal = FakeRuntime {
        dlc_check_result: Ok(Vec::new()),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) = run_with_fake(&["dlc", "check", "730"], &minimal);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert_eq!(stdout.trim(), "[]");
    assert_eq!(minimal.dlc_check_calls.borrow()[0].steam_path, None);

    let failing = FakeRuntime {
        dlc_check_result: Err("network down".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["dlc", "check", "730"], &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("network down"));

    let (code, _, stderr) = run_with_fake(&["dlc", "check", "abc"], &minimal);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <app_id>: abc"));
}

#[test]
fn gen_emu_command_parses_options_wires_runtime_and_reports_result() {
    let dir = TempDir::new("gen_emu_cli");
    let steam = dir.path().join("steam");
    let settings = dir.path().join("steam_settings");
    let root = dir.path().join("app");
    let data = dir.path().join("data");
    let steam_s = steam.to_string_lossy().into_owned();
    let settings_s = settings.to_string_lossy().into_owned();
    let root_s = root.to_string_lossy().into_owned();
    let data_s = data.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        gen_emu_log: "Running generate_emu_config".to_string(),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) = run_with_fake(
        &[
            "gen-emu",
            "730",
            "--steam",
            steam_s.as_str(),
            "--mode",
            "all",
            "--settings-dir",
            settings_s.as_str(),
            "--root",
            root_s.as_str(),
            "--data-dir",
            data_s.as_str(),
            "--username",
            "bob",
            "--password",
            "secret",
            "--steam32-id",
            "12345",
        ],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Running generate_emu_config"));
    assert!(stdout.contains("\"ok\":true"));
    let calls = runtime.gen_emu_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].app_id, "730");
    assert_eq!(calls[0].mode, sff_core::game_specific::GenEmuMode::All);
    assert_eq!(calls[0].steam_root, steam);
    assert_eq!(
        calls[0].dst_steam_settings_folder.as_deref(),
        Some(settings.as_path())
    );
    assert_eq!(calls[0].root, root);
    assert_eq!(calls[0].data_dir, data);
    assert_eq!(calls[0].username.as_deref(), Some("bob"));
    assert_eq!(calls[0].password.as_deref(), Some("secret"));
    assert_eq!(calls[0].steam32_id.as_deref(), Some("12345"));
    drop(calls);

    let minimal = FakeRuntime::new();
    let (code, _, stderr) =
        run_with_fake(&["gen-emu", "440", "--steam", steam_s.as_str()], &minimal);
    assert_eq!(code, 0, "stderr: {stderr}");
    let calls = minimal.gen_emu_calls.borrow();
    assert_eq!(
        calls[0].mode,
        sff_core::game_specific::GenEmuMode::SteamSettings
    );
    assert_eq!(calls[0].root, PathBuf::from("."));
    assert_eq!(calls[0].data_dir, PathBuf::from("."));
    assert_eq!(calls[0].dst_steam_settings_folder, None);
    drop(calls);

    let failing = FakeRuntime {
        gen_emu_result: Err("missing credentials".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) =
        run_with_fake(&["gen-emu", "440", "--steam", steam_s.as_str()], &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("missing credentials"));

    let (code, _, stderr) =
        run_with_fake(&["gen-emu", "abc", "--steam", steam_s.as_str()], &minimal);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <app_id>: abc"));

    let (code, _, stderr) = run_with_fake(
        &[
            "gen-emu",
            "440",
            "--steam",
            steam_s.as_str(),
            "--mode",
            "nope",
        ],
        &minimal,
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid --mode: nope"));

    let (code, _, stderr) = run_with_fake(&["gen-emu", "440"], &minimal);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing --steam"));
}

#[test]
fn cloud_restore_rclone_downloads_payload_and_restores_it() {
    let dir = TempDir::new("cloud_restore_rclone_cli");
    let local_tmp = dir.path().join("download");
    fs::create_dir_all(local_tmp.join("save")).unwrap();
    fs::write(local_tmp.join("save").join("slot.sav"), b"remote-save").unwrap();
    let target = dir.path().join("target");
    fs::create_dir_all(&target).unwrap();
    let entry = dir.path().join("entry.json");
    fs::write(
        &entry,
        serde_json::json!({
            "schema_version": 2,
            "folder_path": "remote:backups/SteaMidraAllSaves/730 - Game",
            "rclone_path": "remote:backups/SteaMidraAllSaves/730 - Game",
            "app_id": 730,
            "game_name": "Game",
            "sources": [{
                "source_path": target.display().to_string(),
                "storage_path": "save"
            }]
        })
        .to_string(),
    )
    .unwrap();
    let backup_root = dir.path().join("safety");
    let runtime = FakeRuntime::new();
    let entry_s = entry.to_string_lossy().into_owned();
    let local_tmp_s = local_tmp.to_string_lossy().into_owned();
    let backup_root_s = backup_root.to_string_lossy().into_owned();
    let args = [
        "cloud",
        "restore-rclone",
        entry_s.as_str(),
        "rclone",
        local_tmp_s.as_str(),
        backup_root_s.as_str(),
        "20250101_000000",
    ];
    let (code, stdout, stderr) = run_with_fake(&args, &runtime);
    assert_eq!(code, 0, "stdout: {stdout} stderr: {stderr}");
    assert_eq!(fs::read(target.join("slot.sav")).unwrap(), b"remote-save");
    assert!(stdout.contains("\"ok\":true"), "{stdout}");
    let calls = runtime.rclone_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0][0], "rclone");
    assert_eq!(calls[0][1], "copy");
    assert_eq!(calls[0][2], "remote:backups/SteaMidraAllSaves/730 - Game");
    assert_eq!(calls[0][3], local_tmp.display().to_string());
    drop(calls);

    let failing = FakeRuntime {
        rclone_result: (1, "offline".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&args, &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("offline") || stderr.contains("rclone restore failed"));
}

#[test]
fn linux_achievements_command_parses_options_wires_runtime_and_reports_result() {
    let dir = TempDir::new("linux_ach_cli");
    let root = dir.path().join("app");
    let home = dir.path().join("home");
    let root_s = root.to_string_lossy().into_owned();
    let home_s = home.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        linux_achievements_log: "Achievement generation complete.".to_string(),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) = run_with_fake(
        &[
            "linux",
            "achievements",
            "730",
            "440",
            "--root",
            root_s.as_str(),
            "--home",
            home_s.as_str(),
            "--python",
            "python3",
        ],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Achievement generation complete."));
    assert!(stdout.contains("\"ok\":true"));
    let calls = runtime.linux_achievements_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].app_ids, vec![730, 440]);
    assert_eq!(calls[0].root, root);
    assert_eq!(calls[0].home.as_deref(), Some(home.as_path()));
    assert_eq!(calls[0].python, "python3");
    drop(calls);

    let minimal = FakeRuntime::new();
    let (code, _, stderr) = run_with_fake(&["linux", "achievements", "730"], &minimal);
    assert_eq!(code, 0, "stderr: {stderr}");
    let calls = minimal.linux_achievements_calls.borrow();
    assert_eq!(calls[0].root, PathBuf::from("."));
    assert_eq!(calls[0].home, None);
    assert_eq!(calls[0].python, "python3");
    drop(calls);

    let failing = FakeRuntime {
        linux_achievements_result: false,
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["linux", "achievements", "730"], &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("achievement generation failed"));

    let (code, _, stderr) = run_with_fake(&["linux", "achievements", "abc"], &minimal);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <app_id>: abc"));
}

#[test]
fn linux_shortcut_command_parses_options_wires_runtime_and_reports_result() {
    let dir = TempDir::new("linux_shortcut_cli");
    let home = dir.path().join("home");
    let home_s = home.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        shortcut_log: "Desktop shortcut created".to_string(),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) = run_with_fake(
        &[
            "linux",
            "shortcut",
            "730",
            "Counter-Strike 2",
            "--home",
            home_s.as_str(),
            "--sgdb-key",
            "sgdb",
        ],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Desktop shortcut created"));
    let calls = runtime.shortcut_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].appid, "730");
    assert_eq!(calls[0].game_name, "Counter-Strike 2");
    assert_eq!(calls[0].home.as_deref(), Some(home.as_path()));
    assert_eq!(calls[0].sgdb_api_key, "sgdb");
    drop(calls);

    let minimal = FakeRuntime::new();
    let (code, _, stderr) = run_with_fake(&["linux", "shortcut", "730", "CS2"], &minimal);
    assert_eq!(code, 0, "stderr: {stderr}");
    let calls = minimal.shortcut_calls.borrow();
    assert_eq!(calls[0].home, None);
    assert_eq!(calls[0].sgdb_api_key, "");
    drop(calls);

    let failing = FakeRuntime {
        shortcut_result: false,
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["linux", "shortcut", "730", "CS2"], &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("shortcut creation failed"));

    let (code, _, stderr) = run_with_fake(&["linux", "shortcut", "abc", "CS2"], &minimal);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid <appid>: abc"));
}

#[test]
fn update_commands_check_releases_and_print_notes() {
    let runtime = FakeRuntime {
        update_check_result: Ok((
            true,
            Some(serde_json::json!({
                "tag_name": "v9.9.9",
                "html_url": "https://github.com/drappula/SFF/releases/tag/v9.9.9"
            })),
        )),
        release_notes_result: Ok("Release notes body".to_string()),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) = run_with_fake(&["update", "check"], &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    let summary: serde_json::Value = serde_json::from_str(
        stdout
            .lines()
            .find(|line| line.starts_with('{'))
            .expect("update summary"),
    )
    .unwrap();
    assert_eq!(summary["available"], true);
    assert_eq!(summary["latest"], "v9.9.9");
    assert_eq!(summary["current"], sff_core::strings::VERSION);
    assert_eq!(*runtime.update_check_calls.borrow(), 1);

    let (code, stdout, stderr) = run_with_fake(&["update", "notes", "v9.9.9"], &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Release notes body"));
    assert_eq!(
        runtime.release_notes_calls.borrow()[0],
        "v9.9.9".to_string()
    );

    let failing = FakeRuntime {
        update_check_result: Err("github down".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["update", "check"], &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("github down"));

    let (code, _, stderr) = run_with_fake(&["update", "notes"], &runtime);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <version>"));
}

#[test]
fn cloud_drive_commands_parse_options_wire_runtime_and_report() {
    let dir = TempDir::new("cloud-drive-cmd");
    let entry_path = dir.path().join("entry.json");
    std::fs::write(
        &entry_path,
        serde_json::json!({"label": "Game"}).to_string(),
    )
    .unwrap();
    let entry_s = entry_path.to_string_lossy().into_owned();
    let data_dir = dir.path().join("data");
    let data_s = data_dir.to_string_lossy().into_owned();
    let root = dir.path().join("backups");
    let root_s = root.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        drive_list_result: Ok(serde_json::json!({"All Backups": {"games": []}})),
        drive_restore_result: Ok(
            serde_json::json!({"ok": true, "message": "Restored 1 of 1 save location(s).", "results": []}),
        ),
        drive_log: "[drive] fake".to_string(),
        ..FakeRuntime::new()
    };

    let (code, stdout, stderr) = run_with_fake(&["cloud", "list-drive", &data_s], &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("[drive] fake"));
    assert!(stdout.contains("All Backups"));
    assert_eq!(runtime.drive_list_calls.borrow()[0], data_dir);

    let (code, stdout, stderr) =
        run_with_fake(&["cloud", "backup-drive", &entry_s, &data_s], &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("{\"ok\":true}"));
    let backup_calls = runtime.drive_backup_calls.borrow();
    assert_eq!(backup_calls[0].0, data_dir);
    assert_eq!(backup_calls[0].1["label"], "Game");

    let (code, stdout, stderr) = run_with_fake(
        &[
            "cloud",
            "restore-drive",
            &entry_s,
            &data_s,
            &root_s,
            "20260102_030405",
        ],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("Restored 1 of 1"));
    let restore_calls = runtime.drive_restore_calls.borrow();
    assert_eq!(restore_calls[0].0, data_dir);
    assert_eq!(restore_calls[0].2, root);
    assert_eq!(restore_calls[0].3, "20260102_030405");

    let failing = FakeRuntime {
        drive_backup_result: Ok(false),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["cloud", "backup-drive", &entry_s, &data_s], &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("drive backup failed"));

    let failing_restore = FakeRuntime {
        drive_restore_result: Ok(
            serde_json::json!({"ok": false, "message": "Download failed.", "results": []}),
        ),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(
        &["cloud", "restore-drive", &entry_s, &data_s, &root_s, "t"],
        &failing_restore,
    );
    assert_eq!(code, 1);
    assert!(stderr.contains("Download failed."));
}

fn sample_older_report() -> sff_core::older_version::OlderVersionReport {
    let mut pinned = std::collections::BTreeMap::new();
    pinned.insert("731".to_string(), "111".to_string());
    sff_core::older_version::OlderVersionReport {
        app_id: "730".to_string(),
        build_id: "555".to_string(),
        game_name: "Test Game".to_string(),
        status: "Done — pinned build 555, ACF updated, and reloaded live.".to_string(),
        pinned,
        removed: 1,
        manifest_count: 1,
        acf_applied: true,
        content_ok: true,
    }
}

#[test]
fn older_version_command_parses_options_wires_runtime_and_reports() {
    let dir = TempDir::new("older-cli");
    let steam = dir.path().join("steam");
    let steam_s = steam.to_string_lossy().into_owned();
    let data = dir.path().join("data");
    let data_s = data.to_string_lossy().into_owned();
    let library = dir.path().join("lib");
    let library_s = library.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        older_version_log: "[older-version] fake".to_string(),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) = run_with_fake(
        &[
            "older-version",
            &steam_s,
            "730",
            "555",
            "--library",
            &library_s,
            "--data-dir",
            &data_s,
            "--name",
            "Test Game",
            "--no-content",
            "--no-cm",
            "--no-acf",
        ],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("[older-version] fake"));
    assert!(stdout.contains("\"ok\":true"));
    assert!(stdout.contains("\"acf_applied\":true"));
    let calls = runtime.older_version_calls.borrow();
    assert_eq!(calls.len(), 1);
    let config = &calls[0];
    assert_eq!(config.steam_path, steam);
    assert_eq!(config.app_id, "730");
    assert_eq!(config.build_id, "555");
    assert_eq!(config.library.as_ref(), Some(&library));
    assert_eq!(config.data_dir, data);
    assert_eq!(config.game_name.as_deref(), Some("Test Game"));
    assert!(!config.download_content);
    assert!(!config.use_cm);
    assert!(!config.write_acf);

    let (code, _, stderr) = run_with_fake(&["older-version", &steam_s, "730"], &runtime);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <build_id>"));

    let failing = FakeRuntime {
        older_version_result: Err("Build not found. Check the Build ID.".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(
        &["older-version", &steam_s, "730", "555", "--no-content"],
        &failing,
    );
    assert_eq!(code, 1);
    assert!(stderr.contains("Build not found"));
}

#[test]
fn linux_steam_commands_parse_options_wire_runtime_and_report() {
    let dir = TempDir::new("linux-steam");
    let steam = dir.path().join("steam");
    let steam_s = steam.to_string_lossy().into_owned();
    let home = dir.path().join("home");
    let home_s = home.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        linux_steam_kill_log: "[steam] killed".to_string(),
        linux_steam_status_result: true,
        linux_steam_start_log: "[steam] started".to_string(),
        ..FakeRuntime::new()
    };

    let (code, stdout, stderr) = run_with_fake(&["linux", "steam", "kill"], &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("[steam] killed"));
    assert!(stdout.contains("\"killed\":true"));
    assert_eq!(*runtime.linux_steam_kill_calls.borrow(), 1);

    let (code, stdout, stderr) = run_with_fake(&["linux", "steam", "status"], &runtime);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("\"running\":true"));
    assert_eq!(*runtime.linux_steam_status_calls.borrow(), 1);

    let (code, stdout, stderr) = run_with_fake(
        &[
            "linux",
            "steam",
            "start",
            "--steam",
            &steam_s,
            "--home",
            &home_s,
            "--sls",
            "/opt/SLSteam.so",
            "--lib",
            "/opt/library-inject.so",
        ],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("[steam] started"));
    assert!(stdout.contains("\"status\":\"SUCCESS\""));
    let calls = runtime.linux_steam_start_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].steam_path.as_ref(), Some(&steam));
    assert_eq!(calls[0].home.as_ref(), Some(&home));
    assert_eq!(calls[0].cached_slssteam.as_deref(), Some("/opt/SLSteam.so"));
    assert_eq!(
        calls[0].cached_library_inject.as_deref(),
        Some("/opt/library-inject.so")
    );

    let failing = FakeRuntime {
        linux_steam_start_result: "FAILED".to_string(),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["linux", "steam", "start"], &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("failed to start Steam"));

    let (code, _, stderr) = run_with_fake(&["linux", "steam", "whoops"], &runtime);
    assert_eq!(code, 2);
    assert!(stderr.contains("unknown linux steam subcommand: whoops"));
}

#[test]
fn batch_command_parses_options_wires_runtime_and_reports_summary() {
    let dir = TempDir::new("batch-cli");
    let steam = dir.path().join("steam");
    let steam_s = steam.to_string_lossy().into_owned();
    let data = dir.path().join("data");
    let data_s = data.to_string_lossy().into_owned();
    let library = dir.path().join("lib");
    let library_s = library.to_string_lossy().into_owned();
    let file_a = dir.path().join("730.lua");
    let file_b = dir.path().join("570.zip");
    let a_s = file_a.to_string_lossy().into_owned();
    let b_s = file_b.to_string_lossy().into_owned();
    let report = sff_cli::BatchReport {
        total: 2,
        dry_run: true,
        succeeded: vec![a_s.clone(), b_s.clone()],
        failed: Vec::new(),
    };
    let runtime = FakeRuntime {
        batch_result: Ok(report),
        batch_log: "[batch] fake".to_string(),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) = run_with_fake(
        &[
            "batch",
            &steam_s,
            &data_s,
            &a_s,
            &b_s,
            "--library",
            &library_s,
            "--dry-run",
            "--no-pin",
            "--no-acf",
            "--decrypt",
        ],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("[batch] fake"));
    assert!(stdout.contains("\"total\":2"));
    assert!(stdout.contains("\"dry_run\":true"));
    let calls = runtime.batch_calls.borrow();
    assert_eq!(calls.len(), 1);
    let config = &calls[0];
    assert_eq!(config.steam_path, steam);
    assert_eq!(config.data_dir, data);
    assert_eq!(config.files, vec![file_a, file_b]);
    assert_eq!(config.library.as_ref(), Some(&library));
    assert!(config.dry_run);
    assert!(!config.pin_manifests);
    assert!(!config.write_acf);
    assert!(config.decrypt_manifests);

    let (code, _, stderr) = run_with_fake(&["batch", &steam_s, &data_s], &runtime);
    assert_eq!(code, 2);
    assert!(stderr.contains("missing <file>"));

    let failing = FakeRuntime {
        batch_result: Err("boom".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["batch", &steam_s, &data_s, &a_s], &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("boom"));
}

#[test]
fn linux_setup_command_parses_options_wires_runtime_and_reports() {
    let dir = TempDir::new("linux-setup");
    let steam = dir.path().join("steam");
    let steam_s = steam.to_string_lossy().into_owned();
    let home = dir.path().join("home");
    let home_s = home.to_string_lossy().into_owned();
    let runtime = FakeRuntime {
        linux_setup_result: Ok(serde_json::json!({
            "installed": true,
            "action": "reinstalled",
            "update_available": true,
            "latest": "v1.2.3",
            "restarted": true
        })),
        linux_setup_log: "[setup] fake".to_string(),
        ..FakeRuntime::new()
    };
    let (code, stdout, stderr) = run_with_fake(
        &[
            "linux",
            "setup",
            &steam_s,
            "--home",
            &home_s,
            "--check",
            "--reinstall",
            "--restart",
        ],
        &runtime,
    );
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("[setup] fake"));
    assert!(stdout.contains("\"action\":\"reinstalled\""));
    let calls = runtime.linux_setup_calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].steam_path, steam);
    assert_eq!(calls[0].home.as_ref(), Some(&home));
    assert!(calls[0].check);
    assert!(calls[0].reinstall);
    assert!(calls[0].restart);

    let failing = FakeRuntime {
        linux_setup_result: Err("dotnet failed".to_string()),
        ..FakeRuntime::new()
    };
    let (code, _, stderr) = run_with_fake(&["linux", "setup", &steam_s], &failing);
    assert_eq!(code, 1);
    assert!(stderr.contains("dotnet failed"));
}
