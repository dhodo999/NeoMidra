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

//! Desktop LumaCore setup, version and Online Fix service.

use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::time::Duration;

use sff_core::http::HttpClient;
use sff_core::launch_options::{
    ONLINE_FIX_FLAG, get_launch_options, online_fix_enabled, set_launch_options_with,
};
use sff_core::lumacore::{BannerState, evaluate_status};
use sff_core::lumacore_setup::{
    InstallCloseSteamFn, KEY_INSTALLED_VERSION, check_for_lumacore_update,
    deactivate_lumacore_with, fetch_latest_release_tag, install_lumacore_with,
};
#[cfg(windows)]
use sff_core::processes::{is_proc_running, kill_process_by_name};

use crate::SettingsService;

/// LumaCore installation and update status.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LumacoreStatus {
    /// Version currently on disk, or empty when not installed.
    pub installed_version: String,
    /// Latest known GitHub release version, or empty when unknown.
    pub latest_version: String,
    /// True when the installed version is older than the latest.
    pub update_available: bool,
    /// True when all LumaCore DLLs are present.
    pub installed: bool,
    /// `remote` or `cache`.
    pub source: String,
}

/// Result of a LumaCore setup or deactivate action.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LumacoreResult {
    /// True when the action succeeded.
    pub ok: bool,
    /// Human-readable status message.
    pub message: String,
}

/// Result of toggling the `-onlinefix` launch option.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OnlineFixResult {
    /// True when the launch option was updated.
    pub ok: bool,
    /// State of `-onlinefix` after the action.
    pub enabled: bool,
    /// Human-readable status message.
    pub message: String,
}

/// Desktop service for LumaCore setup, updates and Online Fix launch options.
#[derive(Debug, Clone)]
pub struct LumaCoreService {
    /// Steam root folder.
    pub steam_path: PathBuf,
    /// SteaMidra data directory.
    pub data_dir: PathBuf,
}

impl LumaCoreService {
    /// Creates a service bound to the Steam root and data directory.
    pub fn new(steam_path: impl Into<PathBuf>, data_dir: impl Into<PathBuf>) -> LumaCoreService {
        LumaCoreService {
            steam_path: steam_path.into(),
            data_dir: data_dir.into(),
        }
    }

    fn settings(&self) -> SettingsService {
        SettingsService::new(&self.data_dir)
    }

    /// Checks installed and latest LumaCore versions, honouring the 6-hour cache.
    pub fn status(&self, http: &dyn HttpClient, force: bool, now: f64) -> LumacoreStatus {
        let settings = self.settings();
        let get = |key: &str| settings.get_value(key).unwrap_or_default();
        let set = |key: &str, value: &str| {
            let _ = settings.set_value(key, value);
        };
        let fetch_tag = || fetch_latest_release_tag(http);
        let update =
            check_for_lumacore_update(&self.steam_path, force, now, &get, &set, &fetch_tag);
        LumacoreStatus {
            installed: !update.installed.is_empty(),
            installed_version: update.installed,
            latest_version: update.latest,
            update_available: update.update_available,
            source: update.source.to_string(),
        }
    }

    /// Installs LumaCore with an injected Steam-closing hook.
    pub fn install_lumacore_with(
        &self,
        variant: &str,
        http: &dyn HttpClient,
        close_steam: &InstallCloseSteamFn<'_>,
        log: &dyn Fn(&str),
    ) -> LumacoreResult {
        let settings = self.settings();
        let set = |key: &str, value: &str| {
            let _ = settings.set_value(key, value);
        };
        let (ok, message) =
            install_lumacore_with(&self.steam_path, variant, http, close_steam, log, &set);
        LumacoreResult { ok, message }
    }

    /// Installs LumaCore after closing Steam when it is running.
    pub fn install_lumacore(
        &self,
        variant: &str,
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> LumacoreResult {
        let steam_path = &self.steam_path;
        let close = |log: &dyn Fn(&str)| close_steam_for_lumacore(steam_path, 30, 3, log);
        self.install_lumacore_with(variant, http, &close, log)
    }

    /// Removes installed LumaCore files with an injected Steam-closing hook.
    pub fn deactivate_lumacore_with(
        &self,
        close_steam: &InstallCloseSteamFn<'_>,
        log: &dyn Fn(&str),
    ) -> LumacoreResult {
        if let Err(message) = close_steam(log) {
            return LumacoreResult { ok: false, message };
        }
        let settings = self.settings();
        let clear = || {
            let _ = settings.set_value(KEY_INSTALLED_VERSION, "");
        };
        let (ok, message) = deactivate_lumacore_with(&self.steam_path, &|_| {}, &clear, log);
        LumacoreResult { ok, message }
    }

    /// Removes installed LumaCore files after closing Steam when it is running.
    pub fn deactivate_lumacore(&self, log: &dyn Fn(&str)) -> LumacoreResult {
        let steam_path = &self.steam_path;
        let close = |log: &dyn Fn(&str)| close_steam_for_lumacore(steam_path, 30, 0, log);
        self.deactivate_lumacore_with(&close, log)
    }

    /// Toggles the `-onlinefix` launch option with an injected Steam-closing hook.
    pub fn toggle_online_fix_with(
        &self,
        app_id: &str,
        close_steam: &InstallCloseSteamFn<'_>,
        log: &dyn Fn(&str),
    ) -> OnlineFixResult {
        let trimmed = app_id.trim();
        if trimmed.is_empty() || !trimmed.chars().all(|ch| ch.is_ascii_digit()) {
            return OnlineFixResult {
                ok: false,
                enabled: false,
                message: "App ID must be numeric".to_string(),
            };
        }
        if let Err(message) = close_steam(log) {
            return OnlineFixResult {
                ok: false,
                enabled: online_fix_enabled(&self.steam_path, trimmed),
                message,
            };
        }
        let message = toggle_online_fix_unlocked(&self.steam_path, trimmed);
        match message {
            Ok((ok, text)) => OnlineFixResult {
                ok,
                enabled: online_fix_enabled(&self.steam_path, trimmed),
                message: text,
            },
            Err(text) => OnlineFixResult {
                ok: false,
                enabled: online_fix_enabled(&self.steam_path, trimmed),
                message: text,
            },
        }
    }

    /// Toggles `-onlinefix` for an app, closing Steam first when running.
    pub fn toggle_online_fix(&self, app_id: &str, log: &dyn Fn(&str)) -> OnlineFixResult {
        let steam_path = &self.steam_path;
        let close = |log: &dyn Fn(&str)| close_steam_for_lumacore(steam_path, 10, 0, log);
        self.toggle_online_fix_with(app_id, &close, log)
    }

    /// True when `-onlinefix` is set for the app.
    pub fn online_fix_enabled(&self, app_id: &str) -> bool {
        online_fix_enabled(&self.steam_path, app_id.trim())
    }

    /// Returns the LumaCore status banner message when the running Steam build
    /// has no cached support data.
    pub fn status_banner(&self) -> Option<String> {
        let status_path = self.steam_path.join("lumacore").join("status.json");
        let text = std::fs::read_to_string(status_path).ok()?;
        let payload = serde_json::from_str::<serde_json::Value>(&text).ok()?;
        match evaluate_status(&payload)? {
            BannerState::Unavailable(message) => Some(message),
            BannerState::Cleared => None,
        }
    }
}

fn toggle_online_fix_unlocked(steam_path: &Path, app_id: &str) -> Result<(bool, String), String> {
    let options = get_launch_options(steam_path, app_id);
    let mut tokens: Vec<&str> = options.split_whitespace().collect();
    let enabled = if tokens.contains(&ONLINE_FIX_FLAG) {
        tokens.retain(|token| *token != ONLINE_FIX_FLAG);
        false
    } else {
        tokens.push(ONLINE_FIX_FLAG);
        true
    };
    if !set_launch_options_with(steam_path, app_id, &tokens.join(" "), false) {
        return Err("Failed to write localconfig.vdf — see log".to_string());
    }
    let state = if enabled { "enabled" } else { "disabled" };
    Ok((
        true,
        format!("LC Online Fix {state} for App {app_id}. Start Steam to apply."),
    ))
}

#[cfg(windows)]
fn close_steam_for_lumacore(
    _steam_path: &Path,
    wait_secs: u64,
    settle_secs: u64,
    log: &dyn Fn(&str),
) -> Result<(), String> {
    if !is_proc_running("steam.exe") {
        return Ok(());
    }
    log("Closing Steam...");
    let _ = kill_process_by_name("steam.exe");
    let mut waited = 0.0;
    while is_proc_running("steam.exe") && waited < wait_secs as f64 {
        std::thread::sleep(Duration::from_millis(500));
        waited += 0.5;
    }
    if is_proc_running("steam.exe") {
        return Err(format!(
            "Steam is still running after {wait_secs} seconds. Close it manually and try again."
        ));
    }
    if settle_secs > 0 {
        std::thread::sleep(Duration::from_secs(settle_secs));
    }
    log("Steam closed.");
    Ok(())
}

#[cfg(not(windows))]
fn close_steam_for_lumacore(
    _steam_path: &Path,
    _wait_secs: u64,
    _settle_secs: u64,
    _log: &dyn Fn(&str),
) -> Result<(), String> {
    Ok(())
}
