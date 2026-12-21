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

//! Desktop cloud-saves service: save location scanning, local/Drive backup,
//! backup browsing and restore over the core save helpers.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use sff_core::acf::Acf;
use sff_core::cloud_save_paths::{ManifestIndex, get_save_paths, parse_game_block};
use sff_core::cloud_saves::{
    backup_save_location_gdrive, backup_save_location_local, backup_save_location_rclone,
    entry_sources, format_size, group_save_entries, list_steam_games, normalize_path,
    rclone_restore_download_command, rclone_scan_command, restore_drive_entry, restore_save_entry,
    scan_backup_root_local, scan_backup_root_rclone_dir, target_can_be_created,
};
use sff_core::google_drive::{
    AuthorizeDriveContext, DriveClient, DriveToken, HttpDriveClient, authorize_drive,
    ensure_access_token, get_backup_root, is_token_valid, list_backup_locations, load_token,
    resolve_client_config, token_path,
};
use sff_core::http::{HttpClient, ReqwestClient};
use sff_core::library::steam_libs;
use sff_core::online_fix::which as which_tool;
use sff_core::process_runner::{ProcessRequest, run_process};
use sff_core::store_metadata::format_iso_utc;

use crate::SettingsService;

/// One Steam userdata account folder.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SteamAccount {
    /// 32-bit Steam account id (userdata folder name).
    pub steam32_id: String,
    /// Display label.
    pub label: String,
}

/// One Steam cloud-save game summary.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CloudGame {
    /// Steam app id.
    pub app_id: String,
    /// Resolved game name.
    pub name: String,
    /// Human-readable remote size.
    pub size: String,
    /// Remote size in bytes.
    pub size_bytes: u64,
}

/// Google Drive connection status.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DriveStatus {
    /// True when OAuth client credentials are available.
    pub configured: bool,
    /// True when a usable token is cached.
    pub connected: bool,
    /// Human-readable status message.
    pub message: String,
}

/// Cloud-saves tab status.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CloudStatus {
    /// Steam root path.
    pub steam_path: String,
    /// Default/local backup root folder.
    pub backup_root: String,
    /// Google Drive connection status.
    pub drive: DriveStatus,
}

/// Result of backing up save location entries.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CloudBackupResult {
    /// True when every entry succeeded.
    pub ok: bool,
    /// Entries backed up successfully.
    pub succeeded: usize,
    /// Entries that failed.
    pub failed: usize,
    /// Summary message.
    pub message: String,
}

/// Per-entry progress emitted while backing up save locations.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CloudBackupProgress {
    /// Entries processed so far.
    pub done: usize,
    /// Total selected entries.
    pub total: usize,
    /// Completion percentage (0-100).
    pub percent: u32,
    /// Label of the entry just processed.
    pub current_label: String,
    /// Entries backed up successfully so far.
    pub succeeded: usize,
    /// Entries that failed so far.
    pub failed: usize,
}

fn backup_progress(
    done: usize,
    total: usize,
    label: &str,
    succeeded: usize,
    failed: usize,
) -> CloudBackupProgress {
    CloudBackupProgress {
        done,
        total,
        percent: (done * 100).checked_div(total).unwrap_or(0) as u32,
        current_label: label.to_string(),
        succeeded,
        failed,
    }
}

/// Configuration for background save backups.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AutoBackupConfig {
    /// Provider id: `local`, `rclone` or `gdrive_api`.
    pub provider: String,
    /// Local backup folder for the `local` provider.
    pub dest_path: String,
    /// Remote destination for the `rclone` provider.
    pub remote_dest: String,
    /// Explicit rclone executable, or empty to use the bundled/PATH lookup.
    pub rclone_exe: String,
}

/// Saved auto-backup settings returned to the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AutoBackupSettings {
    /// Interval in minutes (`0` disables the background watcher).
    pub interval_minutes: u32,
    /// Provider configuration.
    pub config: AutoBackupConfig,
}

/// Outcome of one automatic save backup pass.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AutoBackupResult {
    /// Number of scanned save locations.
    pub checked: usize,
    /// Number of locations backed up.
    pub succeeded: usize,
    /// Number of locations that failed.
    pub failed: usize,
    /// Summary message.
    pub message: String,
}

/// rclone remote listing result.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RcloneRemotes {
    /// True when `rclone listremotes` succeeded.
    pub ok: bool,
    /// Remote names (for example `gdrive:`).
    pub remotes: Vec<String>,
    /// Error text when listing failed.
    pub error: String,
}

/// rclone remote connectivity check result.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RcloneCheck {
    /// True when the remote root could be listed.
    pub ok: bool,
    /// Error text when the check failed.
    pub error: String,
}

/// Injected process runner for rclone commands.
pub type RcloneRunner<'a> = dyn Fn(&[String]) -> (i32, String) + 'a;

/// Injectable scan environment for [`CloudSavesService::scan_locations_with`].
pub struct SaveScanOptions<'a> {
    /// Active Steam account id for userdata scanning.
    pub steam32_id: Option<&'a str>,
    /// Ludusavi manifest text (for installed Steam game save paths).
    pub manifest_text: Option<&'a str>,
    /// Custom `app_id -> path` map from settings.
    pub custom_paths: &'a BTreeMap<String, String>,
    /// Emulator save base folders to scan.
    pub emu_locations: &'a [(String, PathBuf)],
    /// Whether placeholder resolution should use Windows paths.
    pub is_windows: bool,
    /// Home directory used for `<home>` placeholders.
    pub home: &'a str,
    /// Environment lookup for placeholder variables.
    pub env: &'a dyn Fn(&str) -> Option<String>,
    /// Wildcard expansion callback.
    pub glob: &'a dyn Fn(&str) -> Vec<String>,
}

/// Desktop cloud-saves service.
#[derive(Debug, Clone)]
pub struct CloudSavesService {
    /// Steam root.
    pub steam_path: PathBuf,
    /// SteaMidra data directory.
    pub data_dir: PathBuf,
    /// Application root holding bundled resources such as `data/manifest.yaml`.
    pub root: PathBuf,
}

impl CloudSavesService {
    /// Creates a service bound to Steam, data and application root folders.
    pub fn new(
        steam_path: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
        root: impl Into<PathBuf>,
    ) -> CloudSavesService {
        CloudSavesService {
            steam_path: steam_path.into(),
            data_dir: data_dir.into(),
            root: root.into(),
        }
    }

    /// Default or configured local backup destination.
    pub fn backup_root(&self) -> PathBuf {
        let settings = SettingsService::new(&self.data_dir);
        if let Ok(raw) = settings.get_value("cloud_local_backup_dest") {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                let path = PathBuf::from(trimmed);
                if target_can_be_created(&path) {
                    return path;
                }
            }
        }
        self.data_dir.join("save_backups")
    }

    /// Reads the custom save path map from settings.
    pub fn custom_save_paths(&self) -> BTreeMap<String, String> {
        let settings = SettingsService::new(&self.data_dir);
        let Ok(raw) = settings.get_value("cloud_custom_save_paths") else {
            return BTreeMap::new();
        };
        let Ok(value) = serde_json::from_str::<Value>(&raw) else {
            return BTreeMap::new();
        };
        let Some(object) = value.as_object() else {
            return BTreeMap::new();
        };
        object
            .iter()
            .filter_map(|(key, value)| {
                value
                    .as_str()
                    .filter(|path| !path.trim().is_empty())
                    .map(|path| (key.clone(), path.to_string()))
            })
            .collect()
    }

    /// Adds or removes a custom save path for an app id; blank path removes it.
    pub fn set_custom_save_path(
        &self,
        app_id: &str,
        path: &str,
    ) -> Result<BTreeMap<String, String>, String> {
        let app_id = app_id.trim();
        if app_id.is_empty() {
            return Err("app id is required".to_string());
        }
        let mut map = self.custom_save_paths();
        let path = path.trim();
        if path.is_empty() {
            map.remove(app_id);
        } else {
            map.insert(app_id.to_string(), path.to_string());
        }
        let encoded = serde_json::to_string(&map).map_err(|err| err.to_string())?;
        SettingsService::new(&self.data_dir).set_value("cloud_custom_save_paths", &encoded)?;
        Ok(map)
    }

    /// Resolves an explicit override, the saved `cloud_rclone_exe` setting, or
    /// the bundled/PATH rclone executable.
    pub fn resolve_rclone_executable(&self, override_exe: Option<&str>) -> Option<PathBuf> {
        if let Some(raw) = override_exe
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            return Some(PathBuf::from(raw));
        }
        if let Ok(raw) = SettingsService::new(&self.data_dir).get_value("cloud_rclone_exe") {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                return Some(PathBuf::from(trimmed));
            }
        }
        self.bundled_rclone_executable()
    }

    fn bundled_rclone_executable(&self) -> Option<PathBuf> {
        let candidates: [PathBuf; 2] = if cfg!(windows) {
            [
                self.root
                    .join("third_party")
                    .join("rclone")
                    .join("rclone.exe"),
                self.root
                    .join("third_party")
                    .join("rclone_linux")
                    .join("rclone"),
            ]
        } else {
            [
                self.root
                    .join("third_party")
                    .join("rclone_linux")
                    .join("rclone"),
                self.root
                    .join("third_party")
                    .join("rclone")
                    .join("rclone.exe"),
            ]
        };
        for candidate in candidates {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        which_tool("rclone")
    }

    /// Resolves the configured or bundled/PATH rclone executable.
    pub fn rclone_executable(&self) -> Option<PathBuf> {
        self.resolve_rclone_executable(None)
    }

    fn rclone_default_runner(timeout: Duration) -> impl Fn(&[String]) -> (i32, String) {
        move |args: &[String]| -> (i32, String) {
            let Some(program) = args.first() else {
                return (1, "empty rclone command".to_string());
            };
            let request = ProcessRequest::new(program.clone())
                .args(&args[1..])
                .timeout(timeout);
            match run_process(&request) {
                Ok(output) => {
                    if output.timed_out {
                        return (
                            124,
                            format!("rclone timed out after {}s", timeout.as_secs()),
                        );
                    }
                    let code = output.exit_code.unwrap_or(1);
                    let mut text = if code == 0 || output.stderr.trim().is_empty() {
                        output.stdout
                    } else {
                        output.stderr
                    };
                    if text.len() > 600 {
                        text.truncate(600);
                    }
                    (code, text)
                }
                Err(err) => (1, err.to_string()),
            }
        }
    }

    /// Lists configured rclone remotes through an injected runner.
    pub fn rclone_list_remotes_with(&self, exe: &Path, run: &RcloneRunner<'_>) -> RcloneRemotes {
        if !exe.is_file() {
            return RcloneRemotes {
                ok: false,
                remotes: Vec::new(),
                error: "rclone executable not found".to_string(),
            };
        }
        let args = vec![
            exe.display().to_string(),
            "listremotes".to_string(),
            "--long".to_string(),
        ];
        let (code, output) = run(&args);
        if code != 0 {
            return RcloneRemotes {
                ok: false,
                remotes: Vec::new(),
                error: output.chars().take(300).collect(),
            };
        }
        let remotes = output
            .lines()
            .filter_map(|line| line.split_whitespace().next())
            .map(str::to_string)
            .collect();
        RcloneRemotes {
            ok: true,
            remotes,
            error: String::new(),
        }
    }

    /// Lists configured rclone remotes with an explicit/saved/default executable.
    pub fn rclone_list_remotes_for(&self, override_exe: Option<&str>) -> RcloneRemotes {
        let Some(exe) = self.resolve_rclone_executable(override_exe) else {
            return RcloneRemotes {
                ok: false,
                remotes: Vec::new(),
                error: "rclone executable not found".to_string(),
            };
        };
        let run = Self::rclone_default_runner(Duration::from_secs(20));
        self.rclone_list_remotes_with(&exe, &run)
    }

    /// Lists configured rclone remotes with the configured/bundled/PATH executable.
    pub fn rclone_list_remotes(&self) -> RcloneRemotes {
        self.rclone_list_remotes_for(None)
    }

    /// Tests one rclone remote root through an injected runner.
    pub fn rclone_test_remote_with(
        &self,
        exe: &Path,
        remote: &str,
        run: &RcloneRunner<'_>,
    ) -> RcloneCheck {
        if !exe.is_file() {
            return RcloneCheck {
                ok: false,
                error: "rclone executable not found".to_string(),
            };
        }
        let remote = remote.trim();
        if remote.is_empty() {
            return RcloneCheck {
                ok: false,
                error: "No remote specified".to_string(),
            };
        }
        let remote_root = match remote.split_once(':') {
            Some((prefix, _)) => format!("{prefix}:"),
            None => format!("{remote}:"),
        };
        let args = vec![
            exe.display().to_string(),
            "lsd".to_string(),
            remote_root,
            "--max-depth".to_string(),
            "1".to_string(),
            "--timeout".to_string(),
            "15s".to_string(),
        ];
        let (code, stderr) = run(&args);
        if code == 0 {
            RcloneCheck {
                ok: true,
                error: String::new(),
            }
        } else {
            RcloneCheck {
                ok: false,
                error: stderr.chars().take(300).collect(),
            }
        }
    }

    /// Tests one rclone remote root with an explicit/saved/default executable.
    pub fn rclone_test_remote_for(&self, remote: &str, override_exe: Option<&str>) -> RcloneCheck {
        let Some(exe) = self.resolve_rclone_executable(override_exe) else {
            return RcloneCheck {
                ok: false,
                error: "rclone executable not found".to_string(),
            };
        };
        let run = Self::rclone_default_runner(Duration::from_secs(20));
        self.rclone_test_remote_with(&exe, remote, &run)
    }

    /// Tests one rclone remote root with the configured/bundled/PATH executable.
    pub fn rclone_test_remote(&self, remote: &str) -> RcloneCheck {
        self.rclone_test_remote_for(remote, None)
    }

    /// Uploads save locations to an rclone remote through an injected runner.
    pub fn backup_locations_rclone_with(
        &self,
        entries: &[Value],
        exe: &Path,
        remote_dest: &str,
        now_iso: &str,
        run: &RcloneRunner<'_>,
        log: &dyn Fn(&str),
    ) -> Result<CloudBackupResult, String> {
        self.backup_locations_rclone_with_progress(
            entries,
            exe,
            remote_dest,
            now_iso,
            run,
            &|_| {},
            log,
        )
    }

    /// Uploads rclone backups through an injected runner with per-entry progress.
    #[allow(clippy::too_many_arguments)]
    pub fn backup_locations_rclone_with_progress(
        &self,
        entries: &[Value],
        exe: &Path,
        remote_dest: &str,
        now_iso: &str,
        run: &RcloneRunner<'_>,
        progress: &dyn Fn(CloudBackupProgress),
        log: &dyn Fn(&str),
    ) -> Result<CloudBackupResult, String> {
        if entries.is_empty() {
            return Err("No entries to back up.".to_string());
        }
        let remote_dest = remote_dest.trim();
        if remote_dest.is_empty() {
            return Err("rclone remote destination not set.".to_string());
        }
        if !exe.is_file() {
            return Err(format!("rclone executable not found: {}", exe.display()));
        }
        let exe_text = exe.display().to_string();
        let total = entries.len();
        let mut done = 0usize;
        let mut succeeded = 0usize;
        let mut failed = 0usize;
        for entry in entries {
            let label = entry.get("label").and_then(Value::as_str).unwrap_or("?");
            if backup_save_location_rclone(entry, &exe_text, remote_dest, now_iso, run, log) {
                succeeded += 1;
            } else {
                failed += 1;
            }
            done += 1;
            progress(backup_progress(done, total, label, succeeded, failed));
        }
        if succeeded > 0 {
            let remote_root = format!("{}/SteaMidraAllSaves", remote_dest.trim_end_matches('/'));
            let dedupe = vec![
                exe_text,
                "dedupe".to_string(),
                "--dedupe-mode".to_string(),
                "newest".to_string(),
                remote_root,
            ];
            let (code, stderr) = run(&dedupe);
            if code != 0 {
                log(&format!("[WARN] rclone dedupe failed: {stderr}"));
            }
        }
        let message = format!("Backup complete: {succeeded} succeeded, {failed} failed");
        log(&message);
        Ok(CloudBackupResult {
            ok: failed == 0,
            succeeded,
            failed,
            message,
        })
    }

    /// Uploads save locations to rclone with per-entry progress.
    pub fn backup_locations_rclone_progress(
        &self,
        entries: &[Value],
        remote_dest: &str,
        override_exe: Option<&str>,
        progress: &dyn Fn(CloudBackupProgress),
        log: &dyn Fn(&str),
    ) -> Result<CloudBackupResult, String> {
        let exe = self
            .resolve_rclone_executable(override_exe)
            .ok_or_else(|| "rclone executable not found".to_string())?;
        let run = Self::rclone_default_runner(Duration::from_secs(900));
        self.backup_locations_rclone_with_progress(
            entries,
            &exe,
            remote_dest,
            &now_iso(),
            &run,
            progress,
            log,
        )
    }

    /// Uploads save locations to rclone using the configured/bundled/PATH executable.
    pub fn backup_locations_rclone(
        &self,
        entries: &[Value],
        remote_dest: &str,
        log: &dyn Fn(&str),
    ) -> Result<CloudBackupResult, String> {
        self.backup_locations_rclone_progress(entries, remote_dest, None, &|_| {}, log)
    }

    /// Scans an rclone backup root by downloading metadata into a temp folder.
    pub fn scan_backup_root_rclone_with(
        &self,
        exe: &Path,
        remote_dest: &str,
        run: &RcloneRunner<'_>,
        log: &dyn Fn(&str),
    ) -> Result<Value, String> {
        if !exe.is_file() {
            return Err(format!("rclone executable not found: {}", exe.display()));
        }
        let remote_dest = remote_dest.trim();
        if remote_dest.is_empty() {
            return Err("rclone remote destination not set.".to_string());
        }
        static RCLONE_SCAN_COUNTER: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let counter = RCLONE_SCAN_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = std::env::temp_dir().join(format!(
            "steamidra_rclone_scan_{}_{}",
            std::process::id(),
            counter
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).map_err(|err| err.to_string())?;
        log("Downloading backup metadata from rclone...");
        let args = rclone_scan_command(&exe.display().to_string(), remote_dest, &tmp);
        let (code, stderr) = run(&args);
        if code != 0 {
            let _ = fs::remove_dir_all(&tmp);
            return Err(format!("rclone scan failed (exit {code}): {stderr}"));
        }
        let remote_root = format!("{}/SteaMidraAllSaves", remote_dest.trim_end_matches('/'));
        let locations = scan_backup_root_rclone_dir(&tmp, &remote_root);
        let _ = fs::remove_dir_all(&tmp);
        Ok(locations)
    }

    /// Scans an rclone backup root with an explicit/saved/default executable.
    pub fn scan_backup_root_rclone_for(
        &self,
        remote_dest: &str,
        override_exe: Option<&str>,
        log: &dyn Fn(&str),
    ) -> Result<Value, String> {
        let exe = self
            .resolve_rclone_executable(override_exe)
            .ok_or_else(|| "rclone executable not found".to_string())?;
        let run = Self::rclone_default_runner(Duration::from_secs(300));
        self.scan_backup_root_rclone_with(&exe, remote_dest, &run, log)
    }

    /// Scans an rclone backup root with the configured/bundled/PATH executable.
    pub fn scan_backup_root_rclone(
        &self,
        remote_dest: &str,
        log: &dyn Fn(&str),
    ) -> Result<Value, String> {
        self.scan_backup_root_rclone_for(remote_dest, None, log)
    }

    /// Downloads and restores one rclone-backed save entry.
    pub fn restore_entry_rclone_with(
        &self,
        entry: &Value,
        exe: &Path,
        run: &RcloneRunner<'_>,
        log: &dyn Fn(&str),
    ) -> Result<Value, String> {
        if !exe.is_file() {
            return Err(format!("rclone executable not found: {}", exe.display()));
        }
        let rclone_path = entry
            .get("rclone_path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .ok_or_else(|| "No rclone_path in entry.".to_string())?;
        static RCLONE_RESTORE_COUNTER: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let counter = RCLONE_RESTORE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = std::env::temp_dir().join(format!(
            "steamidra_rclone_restore_{}_{}",
            std::process::id(),
            counter
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).map_err(|err| err.to_string())?;
        log("Downloading backup from rclone...");
        let args = rclone_restore_download_command(&exe.display().to_string(), rclone_path, &tmp);
        let (code, stderr) = run(&args);
        if code != 0 {
            let _ = fs::remove_dir_all(&tmp);
            return Err(format!("rclone restore failed (exit {code}): {stderr}"));
        }
        let mut local_entry = entry.clone();
        if let Some(object) = local_entry.as_object_mut() {
            object.insert(
                "folder_path".to_string(),
                Value::String(tmp.display().to_string()),
            );
        }
        let result = restore_save_entry(&local_entry, &self.backup_root(), &now_timestamp(), log);
        let _ = fs::remove_dir_all(&tmp);
        Ok(result)
    }

    /// Downloads and restores one rclone-backed save entry with an explicit executable.
    pub fn restore_entry_rclone_for(
        &self,
        entry: &Value,
        override_exe: Option<&str>,
        log: &dyn Fn(&str),
    ) -> Result<Value, String> {
        let exe = self
            .resolve_rclone_executable(override_exe)
            .ok_or_else(|| "rclone executable not found".to_string())?;
        let run = Self::rclone_default_runner(Duration::from_secs(900));
        self.restore_entry_rclone_with(entry, &exe, &run, log)
    }

    /// Downloads and restores one rclone-backed save entry.
    pub fn restore_entry_rclone(&self, entry: &Value, log: &dyn Fn(&str)) -> Result<Value, String> {
        self.restore_entry_rclone_for(entry, None, log)
    }

    /// Opens `rclone config` with an explicit executable.
    pub fn open_rclone_config_for(&self, override_exe: Option<&str>) -> Result<(), String> {
        let exe = self
            .resolve_rclone_executable(override_exe)
            .ok_or_else(|| "rclone executable not found".to_string())?;
        let exe_text = exe.display().to_string();
        #[cfg(windows)]
        {
            std::process::Command::new("cmd")
                .args(["/c", "start", "", &exe_text, "config"])
                .spawn()
                .map_err(|err| err.to_string())?;
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let terminals: [(&str, &str); 5] = [
                ("x-terminal-emulator", "-e"),
                ("gnome-terminal", "--"),
                ("xterm", "-e"),
                ("konsole", "-e"),
                ("xfce4-terminal", "-e"),
            ];
            for (terminal, flag) in terminals {
                if which_tool(terminal).is_none() {
                    continue;
                }
                std::process::Command::new(terminal)
                    .args([flag, &exe_text, "config"])
                    .spawn()
                    .map_err(|err| err.to_string())?;
                return Ok(());
            }
            Err(format!(
                "No terminal emulator found. Open a terminal and run: {exe_text} config"
            ))
        }
    }

    /// Opens `rclone config` with the configured/bundled/PATH executable.
    pub fn open_rclone_config(&self) -> Result<(), String> {
        self.open_rclone_config_for(None)
    }

    /// Reads auto-backup interval and provider configuration from settings.
    pub fn auto_backup_settings(&self) -> AutoBackupSettings {
        let settings = SettingsService::new(&self.data_dir);
        let interval_minutes = settings
            .get_value("save_watcher_interval")
            .ok()
            .and_then(|value| value.trim().parse::<u32>().ok())
            .unwrap_or(10);
        let config = settings
            .get_value("last_backup_provider_config")
            .ok()
            .and_then(|raw| serde_json::from_str::<AutoBackupConfig>(&raw).ok())
            .map(|mut config| {
                if config.provider.trim().is_empty() {
                    config.provider = "local".to_string();
                }
                config
            })
            .unwrap_or_else(|| AutoBackupConfig {
                provider: "local".to_string(),
                ..Default::default()
            });
        AutoBackupSettings {
            interval_minutes,
            config,
        }
    }

    /// Saves auto-backup interval and provider configuration.
    pub fn save_auto_backup_settings(
        &self,
        interval_minutes: u32,
        config: &AutoBackupConfig,
    ) -> Result<AutoBackupSettings, String> {
        let mut normalized = config.clone();
        let provider = normalized.provider.trim().to_ascii_lowercase();
        normalized.provider = if provider.is_empty() {
            "local".to_string()
        } else {
            provider
        };
        if !matches!(
            normalized.provider.as_str(),
            "local" | "rclone" | "gdrive_api"
        ) {
            return Err(format!(
                "Provider '{}' is not supported for auto backup.",
                normalized.provider
            ));
        }
        normalized.dest_path = normalized.dest_path.trim().to_string();
        normalized.remote_dest = normalized.remote_dest.trim().to_string();
        if normalized.provider == "rclone" && normalized.remote_dest.is_empty() {
            return Err("rclone remote destination is required.".to_string());
        }
        normalized.rclone_exe = if normalized.rclone_exe.trim().is_empty() {
            self.rclone_executable()
                .map(|path| path.display().to_string())
                .unwrap_or_default()
        } else {
            normalized.rclone_exe.trim().to_string()
        };
        let settings = SettingsService::new(&self.data_dir);
        let encoded = serde_json::to_string(&normalized).map_err(|err| err.to_string())?;
        settings.set_value("save_watcher_interval", &interval_minutes.to_string())?;
        settings.set_value("last_backup_provider_config", &encoded)?;
        Ok(AutoBackupSettings {
            interval_minutes,
            config: normalized,
        })
    }

    /// Runs one auto-backup pass over the active Steam account's saves.
    pub fn run_auto_backup_with(
        &self,
        config: &AutoBackupConfig,
        now_iso: &str,
        log: &dyn Fn(&str),
    ) -> Result<AutoBackupResult, String> {
        let settings = SettingsService::new(&self.data_dir);
        let account = settings
            .get_value("steam32_id")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .or_else(|| {
                self.steam_accounts()
                    .into_iter()
                    .next()
                    .map(|account| account.steam32_id)
            });
        let Some(account) = account else {
            return Ok(AutoBackupResult {
                checked: 0,
                succeeded: 0,
                failed: 0,
                message: "Auto backup skipped: no Steam account found.".to_string(),
            });
        };
        let entries = self.scan_locations(Some(&account));
        if entries.is_empty() {
            return Ok(AutoBackupResult {
                checked: 0,
                succeeded: 0,
                failed: 0,
                message: "Auto backup skipped: no save locations found.".to_string(),
            });
        }
        let provider = config.provider.trim().to_ascii_lowercase();
        log(&format!(
            "[auto-backup] Backing up {} save location(s) via {}...",
            entries.len(),
            if provider.is_empty() {
                "local"
            } else {
                &provider
            }
        ));
        let result = match provider.as_str() {
            "" | "local" => {
                let dest = if config.dest_path.trim().is_empty() {
                    self.backup_root()
                } else {
                    PathBuf::from(config.dest_path.trim())
                };
                self.backup_locations_local(&entries, &dest, now_iso, log)?
            }
            "rclone" => {
                let exe = if config.rclone_exe.trim().is_empty() {
                    self.rclone_executable()
                        .ok_or_else(|| "rclone executable not found for auto backup.".to_string())?
                } else {
                    PathBuf::from(config.rclone_exe.trim())
                };
                let run = Self::rclone_default_runner(Duration::from_secs(900));
                self.backup_locations_rclone_with(
                    &entries,
                    &exe,
                    &config.remote_dest,
                    now_iso,
                    &run,
                    log,
                )?
            }
            "gdrive_api" => {
                let (http, token) = self.drive_access_token()?;
                let drive = HttpDriveClient::new(&http, token.access_token);
                self.backup_locations_drive_with(&entries, &drive, now_iso, log)?
            }
            other => return Err(format!("Provider '{other}' not supported for auto backup.")),
        };
        Ok(AutoBackupResult {
            checked: entries.len(),
            succeeded: result.succeeded,
            failed: result.failed,
            message: format!(
                "Auto backup complete: {} backed up, {} failed ({} checked)",
                result.succeeded,
                result.failed,
                entries.len()
            ),
        })
    }

    /// Runs one auto-backup pass using saved settings.
    pub fn run_auto_backup(&self, log: &dyn Fn(&str)) -> Result<AutoBackupResult, String> {
        let settings = self.auto_backup_settings();
        self.run_auto_backup_with(&settings.config, &now_iso(), log)
    }

    /// Status snapshot for the Cloud Saves tab.
    pub fn status(&self) -> CloudStatus {
        CloudStatus {
            steam_path: self.steam_path.display().to_string(),
            backup_root: self.backup_root().display().to_string(),
            drive: self.drive_status(),
        }
    }

    /// Steam userdata account folders, sorted numerically.
    pub fn steam_accounts(&self) -> Vec<SteamAccount> {
        let userdata = self.steam_path.join("userdata");
        let mut ids: Vec<String> = Vec::new();
        if let Ok(entries) = fs::read_dir(&userdata) {
            for entry in entries.flatten() {
                if !entry.path().is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit()) {
                    ids.push(name);
                }
            }
        }
        ids.sort_by(|a, b| {
            a.parse::<u64>()
                .unwrap_or(0)
                .cmp(&b.parse::<u64>().unwrap_or(0))
                .then_with(|| a.cmp(b))
        });
        ids.into_iter()
            .map(|id| SteamAccount {
                label: format!("Account {id}"),
                steam32_id: id,
            })
            .collect()
    }

    /// Steam userdata games for an account with remote save sizes.
    pub fn steam_games(&self, steam32_id: &str) -> Vec<CloudGame> {
        let games = list_steam_games(&self.steam_path, steam32_id, &|_| None, &|_| None, &|_| {
            None
        });
        games
            .into_iter()
            .map(|(app_id, name)| {
                let remote = self
                    .steam_path
                    .join("userdata")
                    .join(steam32_id)
                    .join(app_id.to_string())
                    .join("remote");
                let size_bytes = dir_file_size(&remote);
                CloudGame {
                    app_id: app_id.to_string(),
                    name,
                    size: format_size(size_bytes),
                    size_bytes,
                }
            })
            .collect()
    }

    /// Production save-location scan using settings, bundled Ludusavi manifest
    /// and platform emulator locations.
    pub fn scan_locations(&self, steam32_id: Option<&str>) -> Vec<Value> {
        let custom_paths = self.custom_save_paths();
        let manifest_text = self.manifest_text();
        let emu_locations = platform_emu_locations();
        let home = home_dir()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let env = |name: &str| std::env::var(name).ok();
        let glob = |pattern: &str| glob_paths(pattern);
        let options = SaveScanOptions {
            steam32_id,
            manifest_text: manifest_text.as_deref(),
            custom_paths: &custom_paths,
            emu_locations: &emu_locations,
            is_windows: cfg!(windows),
            home: &home,
            env: &env,
            glob: &glob,
        };
        self.scan_locations_with(&options)
    }

    /// Offline-testable save-location scan over injected environment values.
    pub fn scan_locations_with(&self, options: &SaveScanOptions<'_>) -> Vec<Value> {
        let name_map = steam_acf_names(&self.steam_path);
        let mut results: Vec<Value> = Vec::new();

        if let (Some(steam32_id), false) =
            (options.steam32_id, self.steam_path.as_os_str().is_empty())
        {
            let userdata_dir = self.steam_path.join("userdata").join(steam32_id);
            if userdata_dir.is_dir() {
                let mut items: Vec<PathBuf> = fs::read_dir(&userdata_dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| path.is_dir())
                    .collect();
                items.sort();
                for item in items {
                    let folder_name = item
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("")
                        .to_string();
                    if folder_name.is_empty()
                        || !folder_name.bytes().all(|byte| byte.is_ascii_digit())
                    {
                        continue;
                    }
                    if folder_name == "0" {
                        continue;
                    }
                    let remote = item.join("remote");
                    let base = if remote.exists() {
                        remote
                    } else {
                        item.clone()
                    };
                    let file_count = dir_file_count(&base);
                    if file_count == 0 {
                        continue;
                    }
                    let (app_id, game_name, label) = resolve_game_name(&folder_name, &name_map);
                    results.push(json!({
                        "location": "Steam Userdata",
                        "folder_name": folder_name,
                        "app_id": app_id,
                        "game_name": game_name,
                        "label": label,
                        "source_path": item.display().to_string(),
                        "file_count": file_count,
                    }));
                }
            }
        }

        if let (Some(manifest_text), false) = (
            options.manifest_text,
            self.steam_path.as_os_str().is_empty(),
        ) {
            let index = ManifestIndex::from_text(manifest_text);
            let mut libs = steam_libs(&self.steam_path).unwrap_or_default();
            if !libs.iter().any(|lib| lib == &self.steam_path) {
                libs.insert(0, self.steam_path.clone());
            }
            let mut seen_labels: BTreeSet<String> = BTreeSet::new();
            for lib in libs {
                let steamapps = lib.join("steamapps");
                let Ok(entries) = fs::read_dir(&steamapps) else {
                    continue;
                };
                let mut acfs: Vec<PathBuf> = entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| {
                                name.starts_with("appmanifest_") && name.ends_with(".acf")
                            })
                    })
                    .collect();
                acfs.sort();
                for acf_path in acfs {
                    let Some(file_name) = acf_path.file_name().and_then(|name| name.to_str())
                    else {
                        continue;
                    };
                    let appid_str = file_name
                        .trim_start_matches("appmanifest_")
                        .trim_end_matches(".acf");
                    let Ok(app_id) = appid_str.parse::<u64>() else {
                        continue;
                    };
                    if app_id == 0 {
                        continue;
                    }
                    let Ok(text) = fs::read_to_string(&acf_path) else {
                        continue;
                    };
                    let Ok(acf) = Acf::parse(&text) else {
                        continue;
                    };
                    let game_name = acf.name().unwrap_or("").trim();
                    let install_dir = acf.install_dir().trim();
                    if game_name.is_empty() || install_dir.is_empty() {
                        continue;
                    }
                    let safe_game = sanitize_label(game_name);
                    let label = format!("{app_id} - {safe_game}");
                    if !seen_labels.insert(label.clone()) {
                        continue;
                    }
                    let Some(block) = index.game_block(app_id) else {
                        continue;
                    };
                    let parsed = parse_game_block(&block);
                    let base_dir = steamapps
                        .join("common")
                        .join(install_dir)
                        .display()
                        .to_string();
                    let paths = get_save_paths(
                        &parsed,
                        &base_dir,
                        options.is_windows,
                        options.home,
                        options.env,
                        options.glob,
                    );
                    for raw_path in paths {
                        let path = PathBuf::from(&raw_path);
                        if !path.exists() {
                            continue;
                        }
                        let file_count = dir_file_count(&path);
                        if file_count == 0 {
                            continue;
                        }
                        let folder_name = path
                            .file_name()
                            .and_then(|name| name.to_str())
                            .unwrap_or("")
                            .to_string();
                        results.push(json!({
                            "location": "Ludusavi Manifest",
                            "folder_name": folder_name,
                            "app_id": app_id,
                            "game_name": game_name,
                            "label": label,
                            "source_path": path.display().to_string(),
                            "file_count": file_count,
                        }));
                    }
                }
            }
        }

        for (location, base_path) in options.emu_locations {
            if !base_path.is_dir() {
                continue;
            }
            let Ok(entries) = fs::read_dir(base_path) else {
                continue;
            };
            let mut items: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect();
            items.sort();
            for item in items {
                let file_count = dir_file_count(&item);
                if file_count == 0 {
                    continue;
                }
                let Some(folder_name) = item.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                let (app_id, game_name, label) = resolve_game_name(folder_name, &name_map);
                results.push(json!({
                    "location": location,
                    "folder_name": folder_name,
                    "app_id": app_id,
                    "game_name": game_name,
                    "label": label,
                    "source_path": item.display().to_string(),
                    "file_count": file_count,
                }));
            }
        }

        for (app_id_str, raw_path) in options.custom_paths {
            if raw_path.trim().is_empty() {
                continue;
            }
            let Some(src) = normalize_path(raw_path) else {
                continue;
            };
            if !src.is_dir() {
                continue;
            }
            let file_count = dir_file_count(&src);
            if file_count == 0 {
                continue;
            }
            let app_id_int = app_id_str.trim().parse::<u64>().ok();
            let game_name = app_id_int
                .and_then(|id| name_map.get(&id).cloned())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| {
                    src.file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("Save")
                        .to_string()
                });
            let safe_name = sanitize_label(&game_name);
            let label = match app_id_int {
                Some(id) => format!("{id} - {safe_name}"),
                None => safe_name,
            };
            let folder_name = src
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("")
                .to_string();
            results.push(json!({
                "location": "Custom Path",
                "folder_name": folder_name,
                "app_id": app_id_int,
                "game_name": game_name,
                "label": label,
                "source_path": src.display().to_string(),
                "file_count": file_count,
            }));
        }

        group_save_entries(&results)
    }

    fn manifest_text(&self) -> Option<String> {
        let candidates = [
            self.root.join("data").join("manifest.yaml"),
            self.root.join("sff").join("data").join("manifest.yaml"),
            self.root
                .join("resources")
                .join("data")
                .join("manifest.yaml"),
        ];
        for candidate in candidates {
            if let Ok(text) = fs::read_to_string(candidate) {
                return Some(text);
            }
        }
        None
    }
}

fn sanitize_label(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                ch
            }
        })
        .collect()
}

fn resolve_game_name(
    folder_name: &str,
    name_map: &BTreeMap<u64, String>,
) -> (Value, String, String) {
    if !folder_name.is_empty() && folder_name.bytes().all(|byte| byte.is_ascii_digit()) {
        let app_id = folder_name.parse::<u64>().ok();
        let game_name = app_id
            .and_then(|id| name_map.get(&id).cloned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("App {folder_name}"));
        let label = format!("{folder_name} - {}", sanitize_label(&game_name));
        (json!(app_id), game_name, label)
    } else {
        (
            Value::Null,
            folder_name.to_string(),
            sanitize_label(folder_name),
        )
    }
}

fn steam_acf_names(steam_path: &Path) -> BTreeMap<u64, String> {
    let mut names = BTreeMap::new();
    if steam_path.as_os_str().is_empty() {
        return names;
    }
    let mut libs = steam_libs(steam_path).unwrap_or_default();
    if !libs.iter().any(|lib| lib == steam_path) {
        libs.insert(0, steam_path.to_path_buf());
    }
    for lib in libs {
        let Ok(entries) = fs::read_dir(lib.join("steamapps")) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
                continue;
            }
            let appid = name
                .trim_start_matches("appmanifest_")
                .trim_end_matches(".acf");
            let Ok(appid) = appid.parse::<u64>() else {
                continue;
            };
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(acf) = Acf::parse(&text) else {
                continue;
            };
            if let Some(game_name) = acf.name()
                && !game_name.is_empty()
            {
                names.insert(appid, game_name.to_string());
            }
        }
    }
    names
}

fn dir_file_count(path: &Path) -> usize {
    let mut files = Vec::new();
    collect_files(path, &mut files);
    files.len()
}

fn dir_file_size(path: &Path) -> u64 {
    let mut files = Vec::new();
    collect_files(path, &mut files);
    files
        .iter()
        .filter_map(|file| fs::metadata(file).ok().map(|meta| meta.len()))
        .sum()
}

fn collect_files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_file() {
        out.push(path.to_path_buf());
        return;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let child = entry.path();
        if child.is_dir() {
            collect_files(&child, out);
        } else if child.is_file() {
            out.push(child);
        }
    }
}

fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

fn now_iso() -> String {
    format_iso_utc(now_seconds().max(0.0) as i64)
}

fn now_timestamp() -> String {
    format!("{}", now_seconds().max(0.0) as u64)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn platform_emu_locations() -> Vec<(String, PathBuf)> {
    let mut locations: Vec<(String, PathBuf)> = Vec::new();
    #[cfg(windows)]
    {
        let public = std::env::var_os("PUBLIC")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"));
        let docs = public.join("Documents");
        for (name, rel) in [
            ("Public RUNE", "RUNE"),
            ("Public OnlineFix", "OnlineFix"),
            ("Public Steam EMPRESS", "Steam/EMPRESS"),
            ("Public Steam CODEX", "Steam/CODEX"),
            ("Public CODEX", "CODEX"),
            ("Public EMPRESS", "EMPRESS"),
            ("Public Steam RUNE", "Steam/RUNE"),
            ("Public Steam OnlineFix", "Steam/OnlineFix"),
        ] {
            locations.push((name.to_string(), docs.join(rel)));
        }
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let appdata = PathBuf::from(appdata);
            for name in [
                "GSE Saves",
                "Goldberg SteamEmu Saves",
                "Goldberg SocialClub Emu Saves",
            ] {
                locations.push((name.to_string(), appdata.join(name)));
            }
        }
    }
    #[cfg(not(windows))]
    {
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|home| home.join(".local").join("share")))
            .unwrap_or_default();
        if !data_home.as_os_str().is_empty() {
            for name in [
                "GSE Saves",
                "Goldberg SteamEmu Saves",
                "Goldberg SocialClub Emu Saves",
            ] {
                locations.push((name.to_string(), data_home.join(name)));
            }
        }
    }
    locations
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut match_at) = (None, 0usize);
    while ti < text.len() {
        if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == text[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star = Some(pi);
            match_at = ti;
            pi += 1;
        } else if let Some(star_index) = star {
            pi = star_index + 1;
            match_at += 1;
            ti = match_at;
        } else {
            return false;
        }
    }
    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}

fn glob_paths(pattern: &str) -> Vec<String> {
    let normalized = pattern.replace('\\', "/");
    let is_absolute = normalized.starts_with('/');
    let parts: Vec<&str> = normalized
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let prefix_len = parts
        .iter()
        .take_while(|part| !part.contains(['*', '?', '[']))
        .count();
    let mut root = if is_absolute {
        PathBuf::from("/")
    } else {
        PathBuf::new()
    };
    for part in &parts[..prefix_len] {
        root.push(part);
    }
    if root.as_os_str().is_empty() {
        root = PathBuf::from(".");
    }
    let remaining = &parts[prefix_len..];
    let mut out = Vec::new();
    walk_glob(&root, remaining, &mut out);
    out.sort();
    out.into_iter()
        .map(|path| path.display().to_string())
        .collect()
}

fn walk_glob(dir: &Path, segments: &[&str], out: &mut Vec<PathBuf>) {
    if segments.is_empty() {
        if dir.exists() {
            out.push(dir.to_path_buf());
        }
        return;
    }
    let segment = segments[0];
    if !segment.contains(['*', '?', '[']) {
        walk_glob(&dir.join(segment), &segments[1..], out);
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if wildcard_match(segment, &name) {
            walk_glob(&entry.path(), &segments[1..], out);
        }
    }
}

impl CloudSavesService {
    /// Backs up save-location entries into a local backup root.
    pub fn backup_locations_local(
        &self,
        entries: &[Value],
        dest_root: &Path,
        now_iso: &str,
        log: &dyn Fn(&str),
    ) -> Result<CloudBackupResult, String> {
        self.backup_locations_local_with_progress(entries, dest_root, now_iso, &|_| {}, log)
    }

    /// Backs up local save locations and reports per-entry progress.
    pub fn backup_locations_local_with_progress(
        &self,
        entries: &[Value],
        dest_root: &Path,
        now_iso: &str,
        progress: &dyn Fn(CloudBackupProgress),
        log: &dyn Fn(&str),
    ) -> Result<CloudBackupResult, String> {
        if entries.is_empty() {
            return Err("No entries to back up.".to_string());
        }
        let total = entries.len();
        let mut done = 0usize;
        let mut succeeded = 0usize;
        let mut failed = 0usize;
        for entry in entries {
            let label = entry.get("label").and_then(Value::as_str).unwrap_or("?");
            if backup_save_location_local(entry, dest_root, now_iso, log).is_some() {
                succeeded += 1;
            } else {
                failed += 1;
            }
            done += 1;
            progress(backup_progress(done, total, label, succeeded, failed));
        }
        let message = format!("Backup complete: {succeeded} succeeded, {failed} failed");
        log(&message);
        Ok(CloudBackupResult {
            ok: failed == 0,
            succeeded,
            failed,
            message,
        })
    }

    /// Uploads save-location entries through an injected Google Drive client.
    pub fn backup_locations_drive_with(
        &self,
        entries: &[Value],
        client: &dyn DriveClient,
        now_iso: &str,
        log: &dyn Fn(&str),
    ) -> Result<CloudBackupResult, String> {
        self.backup_locations_drive_with_progress(entries, client, now_iso, &|_| {}, log)
    }

    /// Uploads Drive backups through an injected client with per-entry progress.
    pub fn backup_locations_drive_with_progress(
        &self,
        entries: &[Value],
        client: &dyn DriveClient,
        now_iso: &str,
        progress: &dyn Fn(CloudBackupProgress),
        log: &dyn Fn(&str),
    ) -> Result<CloudBackupResult, String> {
        if entries.is_empty() {
            return Err("No entries to back up.".to_string());
        }
        let root_id = get_backup_root(client)
            .ok_or_else(|| "Could not create backup root on Google Drive.".to_string())?;
        let total = entries.len();
        let mut done = 0usize;
        let mut cache = BTreeMap::new();
        let mut succeeded = 0usize;
        let mut failed = 0usize;
        for entry in entries {
            let label = entry.get("label").and_then(Value::as_str).unwrap_or("?");
            if !entry_has_existing_source(entry) {
                log(&format!("[SKIP] Source not found: {label}"));
                failed += 1;
            } else if backup_save_location_gdrive(
                entry,
                client,
                &root_id,
                now_iso,
                log,
                Some(&mut cache),
            ) {
                succeeded += 1;
            } else {
                failed += 1;
            }
            done += 1;
            progress(backup_progress(done, total, label, succeeded, failed));
        }
        let message = format!("Backup complete: {succeeded} succeeded, {failed} failed");
        log(&message);
        Ok(CloudBackupResult {
            ok: failed == 0,
            succeeded,
            failed,
            message,
        })
    }

    /// Backs up entries with the configured provider (`local` or `gdrive_api`).
    pub fn backup_locations(
        &self,
        entries: &[Value],
        provider: &str,
        dest_root: Option<&Path>,
        log: &dyn Fn(&str),
    ) -> Result<CloudBackupResult, String> {
        self.backup_locations_with_progress(entries, provider, dest_root, &|_| {}, log)
    }

    /// Backs up entries with per-entry progress for the configured provider.
    pub fn backup_locations_with_progress(
        &self,
        entries: &[Value],
        provider: &str,
        dest_root: Option<&Path>,
        progress: &dyn Fn(CloudBackupProgress),
        log: &dyn Fn(&str),
    ) -> Result<CloudBackupResult, String> {
        if entries.is_empty() {
            return Err("No entries to back up.".to_string());
        }
        let provider = provider.trim().to_ascii_lowercase();
        match provider.as_str() {
            "" | "local" | "gdrive_sync" => {
                let dest = dest_root
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| self.backup_root());
                self.backup_locations_local_with_progress(entries, &dest, &now_iso(), progress, log)
            }
            "gdrive_api" => {
                let (http, token) = self.drive_access_token()?;
                let drive = HttpDriveClient::new(&http, token.access_token);
                self.backup_locations_drive_with_progress(
                    entries,
                    &drive,
                    &now_iso(),
                    progress,
                    log,
                )
            }
            other => Err(format!(
                "Provider '{other}' not supported for all-saves backup."
            )),
        }
    }

    /// Scans a local or Google Drive backup root.
    pub fn scan_backup_root(
        &self,
        provider: &str,
        backup_root: Option<&Path>,
        log: &dyn Fn(&str),
    ) -> Result<Value, String> {
        let provider = provider.trim().to_ascii_lowercase();
        match provider.as_str() {
            "" | "local" | "gdrive_sync" => {
                let root = backup_root
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| self.backup_root());
                Ok(scan_backup_root_local(&root))
            }
            "gdrive_api" => {
                let (http, token) = self.drive_access_token()?;
                let drive = HttpDriveClient::new(&http, token.access_token);
                Ok(list_backup_locations(&drive))
            }
            other => {
                log(&format!(
                    "Provider '{other}' not supported for backup scan."
                ));
                Err(format!("Provider '{other}' not supported for backup scan."))
            }
        }
    }

    /// Lists backup locations through an injected Google Drive client.
    pub fn scan_backup_root_drive_with(&self, client: &dyn DriveClient) -> Value {
        list_backup_locations(client)
    }

    /// Restores one locally backed-up game entry.
    pub fn restore_entry_local(&self, entry: &Value, timestamp: &str, log: &dyn Fn(&str)) -> Value {
        restore_save_entry(entry, &self.backup_root(), timestamp, log)
    }

    /// Restores one Drive-backed game entry through an injected client.
    pub fn restore_entry_drive_with(
        &self,
        entry: &Value,
        client: &dyn DriveClient,
        timestamp: &str,
        log: &dyn Fn(&str),
    ) -> Value {
        restore_drive_entry(
            entry,
            client,
            &std::env::temp_dir(),
            &self.backup_root(),
            timestamp,
            log,
        )
    }

    /// Restores one game entry using the configured provider.
    pub fn restore_entry(
        &self,
        entry: &Value,
        provider: &str,
        log: &dyn Fn(&str),
    ) -> Result<Value, String> {
        let provider = provider.trim().to_ascii_lowercase();
        match provider.as_str() {
            "" | "local" | "gdrive_sync" => {
                Ok(self.restore_entry_local(entry, &now_timestamp(), log))
            }
            "gdrive_api" => {
                let (http, token) = self.drive_access_token()?;
                let drive = HttpDriveClient::new(&http, token.access_token);
                Ok(self.restore_entry_drive_with(entry, &drive, &now_timestamp(), log))
            }
            other => Err(format!(
                "Provider '{other}' not supported for save restore."
            )),
        }
    }

    /// Google Drive status with injected environment and clock.
    pub fn drive_status_with(&self, env: &dyn Fn(&str) -> Option<String>, now: f64) -> DriveStatus {
        let configured = resolve_client_config(&self.data_dir, env).is_some();
        let token = load_token(&token_path(&self.data_dir));
        let connected = token
            .as_ref()
            .is_some_and(|token| !token.refresh_token.is_empty() || is_token_valid(token, now));
        let message = if !configured {
            "Google Drive OAuth client configuration not found".to_string()
        } else if connected {
            "Google Drive connected".to_string()
        } else {
            "Google Drive not connected".to_string()
        };
        DriveStatus {
            configured,
            connected,
            message,
        }
    }

    /// Google Drive status using the real environment and clock.
    pub fn drive_status(&self) -> DriveStatus {
        let env = |name: &str| std::env::var(name).ok();
        self.drive_status_with(&env, now_seconds())
    }

    /// Runs the OAuth loopback flow with injected HTTP, browser and clock.
    #[allow(clippy::too_many_arguments)]
    pub fn authorize_drive_with(
        &self,
        http: &dyn HttpClient,
        env: &dyn Fn(&str) -> Option<String>,
        open_browser: &dyn Fn(&str) -> Result<(), String>,
        now: f64,
        timeout: Duration,
        log: &dyn Fn(&str),
    ) -> bool {
        let ctx = AuthorizeDriveContext {
            http,
            data_dir: &self.data_dir,
            env,
            open_browser,
            log,
            now,
            timeout,
        };
        authorize_drive(&ctx)
    }

    /// Runs the production Google Drive OAuth loopback flow.
    pub fn authorize_drive(&self, log: &dyn Fn(&str)) -> bool {
        let http = match ReqwestClient::new() {
            Ok(client) => client,
            Err(err) => {
                log(&format!("[FAIL] Google Drive auth failed: {err}"));
                return false;
            }
        };
        let env = |name: &str| std::env::var(name).ok();
        let open_browser = |url: &str| crate::open_in_browser(url);
        self.authorize_drive_with(
            &http,
            &env,
            &open_browser,
            now_seconds(),
            Duration::from_secs(180),
            log,
        )
    }

    /// Removes the cached Google Drive token.
    pub fn drive_disconnect(&self) -> Result<(), String> {
        let path = token_path(&self.data_dir);
        if path.exists() {
            fs::remove_file(&path).map_err(|err| format!("could not remove Drive token: {err}"))?;
        }
        Ok(())
    }

    fn drive_access_token(&self) -> Result<(ReqwestClient, DriveToken), String> {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let env = |name: &str| std::env::var(name).ok();
        let client = resolve_client_config(&self.data_dir, &env)
            .ok_or_else(|| "Google Drive OAuth client configuration not found".to_string())?;
        let token = ensure_access_token(&http, &self.data_dir, &client, now_seconds())
            .map_err(|err| format!("Google Drive token unavailable: {err}"))?;
        Ok((http, token))
    }
}

fn entry_has_existing_source(entry: &Value) -> bool {
    entry_sources(entry).iter().any(|source| {
        let raw = source
            .get("source_path")
            .and_then(Value::as_str)
            .unwrap_or("");
        normalize_path(raw).is_some_and(|path| path.exists())
    })
}
