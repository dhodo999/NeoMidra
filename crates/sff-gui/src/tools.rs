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

//! Desktop tools service: DLC unlocker management (CreamAPI/SmokeAPI and
//! Uplay R1/R2) plus Linux setup and maintenance helpers.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sff_core::dlc_releases::download_latest;
use sff_core::dlc_unlockers::{
    UnlockerType, compatible_unlockers, creamapi_install, creamapi_is_installed,
    creamapi_uninstall, detect_platform, get_active_unlocker, set_active_unlocker,
    smokeapi_install, smokeapi_is_installed, smokeapi_uninstall, validate_app_id, validate_dlc_ids,
    validate_game_directory,
};
use sff_core::dotnet_utils::ScriptRun;
use sff_core::http::{HttpClient, ReqwestClient};
use sff_core::linux_tools::{
    RepairSummary, block_updates, find_dotnet_with, probe_has_dotnet9, repair_flat_files,
    set_executable_permissions, steam_cfg_state, unblock_updates, user_dotnet_path,
};
use sff_core::process_runner::{ProcessRequest, run_process};
use sff_core::processes::is_proc_running;
use sff_core::settings::SettingsStore;
use sff_core::slssteam::{
    HashFixContext, HeadcrabContext, JupiterContext, bashrc_has_broken_prompt_guard,
    detect_steam_type, fix_hash_mismatch_with, flatpak_steam_dir, get_installed_version,
    get_slssteam_config_dir, is_installed, is_steamos, migrate_existing_games, patch_steam_jupiter,
    setup_via_headcrab, steam_is_running_with,
};
use sff_core::uplay_unlockers::{self, UplayVariant};
use sff_core::yaml_config::update_yaml_boolean_value;

use crate::SettingsService;

/// DLC unlocker install/uninstall request from the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DlcUnlockerRequest {
    /// Steam app id.
    pub app_id: String,
    /// Game install folder.
    pub game_dir: String,
    /// Comma/space separated DLC ids (Steam unlockers only).
    #[serde(default)]
    pub dlc_ids: String,
    /// Unlocker key: `creamapi`, `smokeapi`, `uplay_r1` or `uplay_r2`.
    pub unlocker: String,
}

/// Detected DLC unlocker state for a game folder.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DlcStatus {
    /// Detected store platform (`steam` or `ubisoft`).
    pub platform: String,
    /// Unlockers compatible with the detected platform.
    pub compatible: Vec<String>,
    /// CreamAPI installed flag.
    pub creamapi_installed: bool,
    /// SmokeAPI installed flag.
    pub smokeapi_installed: bool,
    /// Uplay R1 installed flag.
    pub uplay_r1_installed: bool,
    /// Uplay R2 installed flag.
    pub uplay_r2_installed: bool,
    /// Unlocker remembered for the app id, or empty.
    pub active_unlocker: String,
}

/// Linux setup/tools status snapshot.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LinuxStatus {
    /// Whether the host is Linux.
    pub is_linux: bool,
    /// Detected Steam type (`native` or `flatpak`).
    pub steam_type: String,
    /// True when SLSsteam is installed for the detected Steam type.
    pub slssteam_installed: bool,
    /// Installed SLSsteam version, or empty.
    pub slssteam_version: String,
    /// True when Steam is currently running.
    pub steam_running: bool,
    /// `steam.cfg` update-block state (`blocked`, `unblocked`, `unknown`).
    pub updates_state: String,
}

/// Injectable environment for [`ToolsService::linux_status_with`].
pub struct LinuxStatusOptions<'a> {
    /// Whether the host counts as Linux.
    pub is_linux: bool,
    /// User home directory.
    pub home: &'a Path,
    /// Whether Steam is currently running.
    pub steam_running: bool,
}

/// Desktop tools service for DLC unlockers and Linux maintenance.
#[derive(Debug, Clone)]
pub struct ToolsService {
    /// Steam root.
    pub steam_path: PathBuf,
    /// SteaMidra data directory.
    pub data_dir: PathBuf,
    /// Application root holding bundled resources.
    pub root: PathBuf,
}

impl ToolsService {
    /// Creates a service bound to Steam, data and application root folders.
    pub fn new(
        steam_path: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
        root: impl Into<PathBuf>,
    ) -> ToolsService {
        ToolsService {
            steam_path: steam_path.into(),
            data_dir: data_dir.into(),
            root: root.into(),
        }
    }

    fn core_settings(&self) -> SettingsStore {
        SettingsStore::new(
            self.data_dir.join("settings.bin"),
            self.data_dir.join(".sff_encryption_key"),
        )
    }

    fn dlc_cache_dir(&self) -> PathBuf {
        let settings = SettingsService::new(&self.data_dir);
        if let Ok(raw) = settings.get_value("dlc_unlocker_cache") {
            let trimmed = raw.trim();
            if !trimmed.is_empty() && trimmed != "(unset)" {
                return PathBuf::from(trimmed);
            }
        }
        self.root.join("dlc_unlocker_cache")
    }

    /// Detects installed DLC unlockers and compatibility for a game folder.
    pub fn dlc_status(&self, app_id: &str, game_dir: &Path) -> DlcStatus {
        let platform = detect_platform(game_dir);
        let compatible = compatible_unlockers(platform)
            .into_iter()
            .map(|unlocker| unlocker.as_str().to_string())
            .collect();
        let app_id = app_id.trim().parse::<i64>().ok();
        let settings = self.core_settings();
        let active_unlocker = app_id
            .and_then(|id| get_active_unlocker(&settings, id))
            .map(|unlocker| unlocker.as_str().to_string())
            .unwrap_or_default();
        DlcStatus {
            platform: platform.as_str().to_string(),
            compatible,
            creamapi_installed: creamapi_is_installed(game_dir),
            smokeapi_installed: smokeapi_is_installed(game_dir),
            uplay_r1_installed: uplay_unlockers::is_installed(UplayVariant::R1, game_dir),
            uplay_r2_installed: uplay_unlockers::is_installed(UplayVariant::R2, game_dir),
            active_unlocker,
        }
    }

    /// Installs a DLC unlocker using DLLs from an explicit source folder.
    pub fn install_dlc_unlocker_with(
        &self,
        request: &DlcUnlockerRequest,
        source_dir: Option<&Path>,
        log: &dyn Fn(&str),
    ) -> Result<DlcStatus, String> {
        let app_id = parse_app_id(&request.app_id)?;
        let game_dir = Path::new(request.game_dir.trim());
        validate_game_directory(game_dir)?;
        let unlocker = parse_unlocker(&request.unlocker)?;
        match unlocker {
            UnlockerType::CreamApi => {
                let dlc_ids = parse_dlc_ids(&request.dlc_ids)?;
                let provider = |arch: &str| -> Option<PathBuf> {
                    let dir = source_dir?;
                    let candidates: &[&str] = if arch == "64" {
                        &["steam_api64.dll", "CreamAPI64.dll", "CreamAPI.dll"]
                    } else {
                        &["steam_api.dll", "CreamAPI32.dll", "CreamAPI.dll"]
                    };
                    candidates
                        .iter()
                        .map(|name| dir.join(name))
                        .find(|path| path.exists())
                };
                creamapi_install(game_dir, &dlc_ids, app_id, &provider)?;
                self.remember_active(app_id, unlocker, log);
            }
            UnlockerType::SmokeApi => {
                let dlc_ids = parse_dlc_ids(&request.dlc_ids)?;
                smokeapi_install(game_dir, &dlc_ids, app_id, source_dir)?;
                self.remember_active(app_id, unlocker, log);
            }
            UnlockerType::UplayR1 | UnlockerType::UplayR2 => {
                let variant = if unlocker == UnlockerType::UplayR1 {
                    UplayVariant::R1
                } else {
                    UplayVariant::R2
                };
                uplay_unlockers::install(variant, game_dir, source_dir)?;
                self.remember_active(app_id, unlocker, log);
            }
            UnlockerType::GreenLuma => {
                return Err("Unsupported unlocker: greenluma".to_string());
            }
        }
        log(&format!("Installed {} for app {app_id}", unlocker.as_str()));
        Ok(self.dlc_status(&request.app_id, game_dir))
    }

    /// Installs a DLC unlocker, resolving or downloading its DLLs as needed.
    pub fn install_dlc_unlocker(
        &self,
        request: &DlcUnlockerRequest,
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> Result<DlcStatus, String> {
        parse_app_id(&request.app_id)?;
        let game_dir = Path::new(request.game_dir.trim());
        validate_game_directory(game_dir)?;
        let unlocker = parse_unlocker(&request.unlocker)?;
        if unlocker == UnlockerType::GreenLuma {
            return Err("Unsupported unlocker: greenluma".to_string());
        }
        log(&format!("Resolving {} resources...", unlocker.as_str()));
        let source_dir = download_latest(
            http,
            &self.dlc_cache_dir(),
            &self.root,
            unlocker,
            Duration::from_millis(150),
        )
        .ok_or_else(|| format!("Could not locate or download {} DLLs", unlocker.as_str()))?;
        self.install_dlc_unlocker_with(request, Some(&source_dir), log)
    }

    /// Restores backups and removes the selected DLC unlocker.
    pub fn uninstall_dlc_unlocker(
        &self,
        request: &DlcUnlockerRequest,
    ) -> Result<DlcStatus, String> {
        parse_app_id(&request.app_id)?;
        let game_dir = Path::new(request.game_dir.trim());
        validate_game_directory(game_dir)?;
        let unlocker = parse_unlocker(&request.unlocker)?;
        match unlocker {
            UnlockerType::CreamApi => creamapi_uninstall(game_dir)?,
            UnlockerType::SmokeApi => smokeapi_uninstall(game_dir)?,
            UnlockerType::UplayR1 => uplay_unlockers::uninstall(UplayVariant::R1, game_dir)?,
            UnlockerType::UplayR2 => uplay_unlockers::uninstall(UplayVariant::R2, game_dir)?,
            UnlockerType::GreenLuma => {
                return Err("Unsupported unlocker: greenluma".to_string());
            }
        }
        Ok(self.dlc_status(&request.app_id, game_dir))
    }

    fn remember_active(&self, app_id: i64, unlocker: UnlockerType, log: &dyn Fn(&str)) {
        let settings = self.core_settings();
        if let Err(err) = set_active_unlocker(&settings, app_id, unlocker) {
            log(&format!("Could not save active unlocker: {err}"));
        }
    }

    /// Linux status with injected platform, home and process flags.
    pub fn linux_status_with(&self, options: &LinuxStatusOptions<'_>) -> LinuxStatus {
        let steam_type = detect_steam_type(options.home).to_string();
        let slssteam_installed = is_installed(options.is_linux, options.home);
        let version = get_installed_version(options.home).unwrap_or_default();
        let running = steam_is_running_with(options.is_linux, &|| options.steam_running);
        LinuxStatus {
            is_linux: options.is_linux,
            steam_type,
            slssteam_installed,
            slssteam_version: version,
            steam_running: running,
            updates_state: steam_cfg_state(&self.steam_path).to_string(),
        }
    }

    /// Production Linux status snapshot.
    pub fn linux_status(&self) -> LinuxStatus {
        let home = home_dir();
        let is_linux = cfg!(target_os = "linux");
        let running = is_linux && is_proc_running("steam");
        let options = LinuxStatusOptions {
            is_linux,
            home: &home,
            steam_running: running,
        };
        self.linux_status_with(&options)
    }

    /// Blocks or unblocks Steam client updates and returns the new state.
    pub fn linux_set_updates_blocked(&self, blocked: bool) -> Result<String, String> {
        if blocked {
            block_updates(&self.steam_path);
        } else {
            unblock_updates(&self.steam_path);
        }
        Ok(steam_cfg_state(&self.steam_path).to_string())
    }

    /// Adds execute bits to Linux game executables under `game_dir`.
    pub fn linux_fix_permissions(&self, game_dir: &Path, log: &dyn Fn(&str)) -> usize {
        set_executable_permissions(game_dir, log)
    }

    /// Repairs backslash-named flat files below the Steam root; injectable
    /// Windows/clock flags for offline tests.
    pub fn linux_repair_flat_files_with(
        &self,
        now: u64,
        is_windows: bool,
        log: &dyn Fn(&str),
    ) -> RepairSummary {
        repair_flat_files(
            &self.steam_path,
            &self.data_dir.join("flat_repair.stamp"),
            now,
            is_windows,
            log,
        )
    }

    /// Repairs backslash-named flat files below the Steam root.
    pub fn linux_repair_flat_files(&self, log: &dyn Fn(&str)) -> RepairSummary {
        self.linux_repair_flat_files_with(now_seconds(), cfg!(windows), log)
    }

    /// Patches steam-jupiter for SteamOS Gaming Mode via SLSsteam.
    pub fn linux_patch_gaming_mode(&self, log: &dyn Fn(&str)) -> Result<(), String> {
        if !cfg!(target_os = "linux") {
            return Err("Gaming Mode patch is only available on Linux.".to_string());
        }
        let home = home_dir();
        let jupiter = Path::new("/usr/bin/steam-jupiter");
        if !is_steamos(true, jupiter, Path::new("/etc/os-release")) {
            return Err("This tool is only for SteamOS / Steam Deck.".to_string());
        }
        let temp_dir =
            std::env::temp_dir().join(format!("steamidra_gamemode_{}", std::process::id()));
        std::fs::create_dir_all(&temp_dir).map_err(|err| err.to_string())?;
        let run_sudo = |args: &[String]| -> Result<(), String> {
            let request = ProcessRequest::new("sudo").args(args);
            let output = run_process(&request).map_err(|err| err.to_string())?;
            if output.timed_out || output.exit_code != Some(0) {
                return Err(output.stderr.trim().to_string());
            }
            Ok(())
        };
        let ctx = JupiterContext {
            is_linux: true,
            home: &home,
            jupiter_path: jupiter,
            temp_dir: &temp_dir,
            run_sudo: &run_sudo,
            print_fn: log,
        };
        let ok = patch_steam_jupiter(&ctx);
        let _ = std::fs::remove_dir_all(&temp_dir);
        if !ok {
            return Err("Could not patch SteamOS Gaming Mode.".to_string());
        }
        let steam_type = detect_steam_type(&home);
        let config_path = get_slssteam_config_dir(&home, steam_type).join("config.yaml");
        if config_path.exists() && update_yaml_boolean_value(&config_path, "SafeMode", true) {
            log("SafeMode enabled in SLSsteam config.");
        }
        Ok(())
    }

    /// Enables SafeMode in the SLSsteam config so SteamOS Gaming Mode does
    /// not crash after a Steam client update.
    pub fn linux_enable_deck_safe_mode(&self) -> Result<bool, String> {
        if !cfg!(target_os = "linux") {
            return Err("SafeMode toggle is only available on Linux.".to_string());
        }
        let home = home_dir();
        let steam_type = detect_steam_type(&home);
        let config_path = get_slssteam_config_dir(&home, steam_type).join("config.yaml");
        if !config_path.exists() {
            return Err("SLSsteam config.yaml not found.".to_string());
        }
        Ok(update_yaml_boolean_value(&config_path, "SafeMode", true))
    }

    /// Runs SLSsteam setup through headcrab, migrates existing games and
    /// ensures the .NET 9 runtime.
    pub fn linux_setup(&self, log: &dyn Fn(&str)) -> Result<(), String> {
        if !cfg!(target_os = "linux") {
            return Err("Linux setup is only available on Linux.".to_string());
        }
        let home = home_dir();
        let jupiter = Path::new("/usr/bin/steam-jupiter");
        let os_release = Path::new("/etc/os-release");
        if is_steamos(true, jupiter, os_release)
            && bashrc_has_broken_prompt_guard(&home.join(".bashrc"))
        {
            return Err(
                "Konsole's prompt looks broken on this Deck (shows `(1)deck@steamdeck` instead of `deck@steamdeck`). Fix that first, then rerun Linux Setup."
                    .to_string(),
            );
        }
        let steam_type = detect_steam_type(&home);
        let steam_path = if steam_type == "flatpak" {
            flatpak_steam_dir(&home)
        } else if !self.steam_path.as_os_str().is_empty() {
            self.steam_path.clone()
        } else {
            home.join(".steam").join("steam")
        };
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let temp_dir = std::env::temp_dir().join(format!("steamidra_setup_{}", std::process::id()));
        std::fs::create_dir_all(&temp_dir).map_err(|err| err.to_string())?;
        let base_env: Vec<(String, String)> = std::env::vars().collect();
        let run_bash = |path: &Path, env: &[(String, String)]| -> Result<ScriptRun, String> {
            run_bash_script(path, env, Duration::from_secs(1800))
        };
        let cleanup_zombies = || {};
        let ctx = HeadcrabContext {
            is_linux: true,
            home: &home,
            steam_path: &steam_path,
            temp_dir: &temp_dir,
            base_env: &base_env,
            http: &http,
            run_bash: &run_bash,
            cleanup_zombies: &cleanup_zombies,
            print_fn: log,
        };
        let ok = setup_via_headcrab(&ctx);
        let _ = std::fs::remove_dir_all(&temp_dir);
        if !ok {
            return Err("SLSsteam install failed".to_string());
        }
        let migrated = migrate_existing_games(true, &home, log);
        if migrated > 0 {
            log(&format!(
                "Migrated {migrated} existing game(s) to SLSsteam config."
            ));
        }
        ensure_dotnet_9(&home, &http, &base_env, log);
        Ok(())
    }

    /// Fixes the SLSsteam "Unknown steamclient.so hash" error through headcrab
    /// reset and repatch.
    pub fn linux_fix_slssteam_hash(&self, log: &dyn Fn(&str)) -> Result<(), String> {
        if !cfg!(target_os = "linux") {
            return Err("Hash fix is only available on Linux.".to_string());
        }
        let home = home_dir();
        let steam_path = if self.steam_path.as_os_str().is_empty() {
            home.join(".steam").join("steam")
        } else {
            self.steam_path.clone()
        };
        let base_env: Vec<(String, String)> = std::env::vars().collect();
        let kill_steam = || -> Result<(), String> {
            let _ = std::process::Command::new("pkill")
                .args(["-TERM", "-x", "steam"])
                .status();
            Ok(())
        };
        let start_steam = || -> Result<(), String> {
            std::process::Command::new("steam")
                .spawn()
                .map(|_| ())
                .map_err(|err| err.to_string())
        };
        let run_url = |url: &str, env: &[(String, String)]| -> Result<ScriptRun, String> {
            let script = format!("curl -fsSL '{}' | bash", url.replace('\'', "'\\''"));
            let mut request = ProcessRequest::new("bash")
                .arg("-c")
                .arg(script)
                .timeout(Duration::from_secs(1800));
            for (key, value) in env {
                request = request.env(key.clone(), value.clone());
            }
            let output = run_process(&request).map_err(|err| err.to_string())?;
            let mut lines: Vec<String> = output.stdout.lines().map(str::to_string).collect();
            lines.extend(output.stderr.lines().map(str::to_string));
            Ok(ScriptRun {
                lines,
                returncode: output.exit_code.unwrap_or(-1),
            })
        };
        let sleep_seconds = |seconds: u64| std::thread::sleep(Duration::from_secs(seconds));
        let cleanup_zombies = || {};
        let ctx = HashFixContext {
            is_linux: true,
            home: &home,
            steam_path: &steam_path,
            base_env: &base_env,
            kill_steam: &kill_steam,
            start_steam: &start_steam,
            run_url: &run_url,
            sleep_seconds: &sleep_seconds,
            cleanup_zombies: &cleanup_zombies,
            print_fn: log,
        };
        if fix_hash_mismatch_with(&ctx) {
            Ok(())
        } else {
            Err("SLSsteam hash fix failed".to_string())
        }
    }
}

fn parse_app_id(raw: &str) -> Result<i64, String> {
    let trimmed = raw.trim();
    let Ok(app_id) = trimmed.parse::<i64>() else {
        return Err(format!("Invalid App ID: '{trimmed}'"));
    };
    validate_app_id(app_id)?;
    Ok(app_id)
}

fn parse_dlc_ids(raw: &str) -> Result<Vec<i64>, String> {
    let mut ids = Vec::new();
    for token in raw.split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace()) {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let Ok(id) = token.parse::<i64>() else {
            return Err(format!("Invalid DLC ID: {token}"));
        };
        ids.push(id);
    }
    validate_dlc_ids(&ids)?;
    Ok(ids)
}

fn parse_unlocker(raw: &str) -> Result<UnlockerType, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "creamapi" | "cream" => Ok(UnlockerType::CreamApi),
        "smokeapi" | "smoke_api" | "smoke" => Ok(UnlockerType::SmokeApi),
        "uplay_r1" | "uplayr1" => Ok(UnlockerType::UplayR1),
        "uplay_r2" | "uplayr2" => Ok(UnlockerType::UplayR2),
        _ => Err(format!("Unsupported unlocker: {}", raw.trim())),
    }
}

fn now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn run_bash_script(
    path: &Path,
    env: &[(String, String)],
    timeout: Duration,
) -> Result<ScriptRun, String> {
    let mut request = ProcessRequest::new("bash")
        .arg(path.display().to_string())
        .timeout(timeout);
    for (key, value) in env {
        request = request.env(key.clone(), value.clone());
    }
    let output = run_process(&request).map_err(|err| err.to_string())?;
    let mut lines: Vec<String> = output.stdout.lines().map(str::to_string).collect();
    lines.extend(output.stderr.lines().map(str::to_string));
    Ok(ScriptRun {
        lines,
        returncode: output.exit_code.unwrap_or(-1),
    })
}

fn ensure_dotnet_9(
    home: &Path,
    http: &dyn HttpClient,
    base_env: &[(String, String)],
    log: &dyn Fn(&str),
) {
    let user_dotnet = user_dotnet_path(false, None, home);
    let system_dotnet = PathBuf::from("/usr/bin/dotnet");
    let probe_dotnet = |path: &Path| -> bool {
        let mut command = std::process::Command::new(path);
        command.arg("--list-runtimes");
        sff_core::process_runner::hide_console_window(&mut command);
        command
            .output()
            .ok()
            .is_some_and(|output| probe_has_dotnet9(&String::from_utf8_lossy(&output.stdout)))
    };
    let find_path = || {
        find_dotnet_with(&user_dotnet, Some(&system_dotnet), &probe_dotnet)
            .map(|path| path.display().to_string())
    };
    let no_windows_install = |_: &dyn Fn(&str)| false;
    let install_linux = |print: &dyn Fn(&str)| -> bool {
        let script = std::env::temp_dir().join(format!(
            "steamidra_dotnet_install_{}.sh",
            std::process::id()
        ));
        let run_script = |path: &Path, env: &[(String, String)]| -> Result<ScriptRun, String> {
            run_bash_script(path, env, Duration::from_secs(1800))
        };
        sff_core::dotnet_utils::install_dotnet_9_linux(
            &script,
            home,
            base_env,
            http,
            &run_script,
            print,
        )
    };
    let env_apply = |_: &str, _: &str| {};
    sff_core::dotnet_utils::ensure_dotnet_9_with(
        false,
        &find_path,
        &no_windows_install,
        &install_linux,
        "",
        &env_apply,
        log,
    );
}
