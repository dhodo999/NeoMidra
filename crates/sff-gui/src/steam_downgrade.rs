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

//! Desktop service for downgrading the Steam client and blocking updates.

use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::time::Duration;

use sff_core::http::HttpClient;
#[cfg(windows)]
use sff_core::process_runner::{ProcessRequest, run_process};
use sff_core::processes::resolve_steam_exe;
#[cfg(windows)]
use sff_core::processes::{is_proc_running, kill_process_by_name, launch_steam_unelevated};
use sff_core::steam_downgrade::{
    SteamClientVersion, downgrade_args, fetch_downgrade_versions, load_versions_cache,
    override_url, read_current_build, remove_update_block, reset_installed_manifest_version,
    save_versions_cache, update_block_enabled, versions_cache_path, write_update_block,
};

use crate::utility::ActionOutcome;

/// Combined Steam downgrade state shown on Home.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SteamDowngradeStatus {
    /// Available archived client versions, newest first.
    pub versions: Vec<SteamClientVersion>,
    /// Currently installed Steam build, when detectable.
    pub current_build: String,
    /// True when `steam.cfg` currently blocks client updates.
    pub update_blocked: bool,
    /// True when the versions came from the local cache.
    pub cached: bool,
}

/// Runs the Steam updater with the given executable and arguments.
pub type SteamDowngradeCommand<'a> = &'a dyn Fn(&Path, &[String]) -> (bool, String);

/// Launches Steam with the executable path and Steam root.
pub type SteamDowngradeLaunch<'a> = &'a dyn Fn(&Path, &Path) -> (bool, String);

/// Injectable hooks for downgrading/restoring Steam in tests.
pub struct SteamDowngradeHooks<'a> {
    /// Returns true when Steam is running.
    pub is_running: &'a dyn Fn() -> bool,
    /// Requests Steam to stop.
    pub kill: &'a dyn Fn(),
    /// Waits for Steam to exit and returns whether it stopped.
    pub wait_stopped: &'a dyn Fn() -> bool,
    /// Runs the Steam updater with the given arguments.
    pub run_command: SteamDowngradeCommand<'a>,
    /// Launches Steam after the action.
    pub launch: SteamDowngradeLaunch<'a>,
    /// Progress log callback.
    pub log: &'a dyn Fn(&str),
}

/// Desktop service for Steam client downgrade and update-block management.
#[derive(Debug, Clone)]
pub struct SteamDowngradeService {
    /// Steam root folder.
    pub steam_path: PathBuf,
    /// SteaMidra data directory.
    pub data_dir: PathBuf,
}

impl SteamDowngradeService {
    /// Creates a service bound to a Steam root and data directory.
    pub fn new(steam_path: impl Into<PathBuf>, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            steam_path: steam_path.into(),
            data_dir: data_dir.into(),
        }
    }

    /// Loads available versions (cache first unless forced) with current status.
    pub fn status(
        &self,
        http: &dyn HttpClient,
        force: bool,
    ) -> Result<SteamDowngradeStatus, String> {
        let cache_path = versions_cache_path(&self.data_dir);
        let (versions, cached) = if !force {
            let cached_versions = load_versions_cache(&cache_path);
            if !cached_versions.is_empty() {
                (cached_versions, true)
            } else {
                let fetched = fetch_downgrade_versions(http, 15_000)?;
                let _ = save_versions_cache(&cache_path, &fetched);
                (fetched, false)
            }
        } else {
            let fetched = fetch_downgrade_versions(http, 15_000)?;
            let _ = save_versions_cache(&cache_path, &fetched);
            (fetched, false)
        };
        Ok(SteamDowngradeStatus {
            versions,
            current_build: read_current_build(&self.steam_path),
            update_blocked: update_block_enabled(&self.steam_path),
            cached,
        })
    }

    /// Downgrades Steam to an archived version using injected hooks.
    pub fn downgrade_with(&self, date: &str, hooks: &SteamDowngradeHooks<'_>) -> ActionOutcome {
        let Some(url) = override_url(date) else {
            return ActionOutcome {
                ok: false,
                message: "Invalid Steam downgrade date.".to_string(),
            };
        };
        let Some(args) = downgrade_args(date) else {
            return ActionOutcome {
                ok: false,
                message: "Invalid Steam downgrade date.".to_string(),
            };
        };
        let Some(exe) = resolve_steam_exe(&self.steam_path) else {
            return ActionOutcome {
                ok: false,
                message: "steam.exe not found in Steam folder".to_string(),
            };
        };
        (hooks.log)(&format!("Preparing Steam downgrade ({date})..."));
        (hooks.log)(&format!("Package source: {url}"));
        if (hooks.is_running)() {
            (hooks.log)("Closing Steam...");
            (hooks.kill)();
            if !(hooks.wait_stopped)() {
                return ActionOutcome {
                    ok: false,
                    message: "Steam did not close in time — close it manually and try again"
                        .to_string(),
                };
            }
        }
        (hooks.log)("Running Steam updater for the archived client build...");
        let (ok, detail) = (hooks.run_command)(&exe, &args);
        if !ok {
            return ActionOutcome {
                ok: false,
                message: format!("Steam updater failed: {detail}"),
            };
        }
        (hooks.log)("Writing steam.cfg update block...");
        if let Err(err) = write_update_block(&self.steam_path) {
            return ActionOutcome {
                ok: false,
                message: format!("Steam updated but could not write steam.cfg: {err}"),
            };
        }
        let message = "Steam downgraded and automatic updates blocked.";
        (hooks.log)(message);
        let (launched, launch_detail) = (hooks.launch)(&exe, &self.steam_path);
        if launched {
            ActionOutcome {
                ok: true,
                message: message.to_string(),
            }
        } else {
            ActionOutcome {
                ok: true,
                message: format!(
                    "Steam downgraded and updates blocked, but Steam could not reopen: {launch_detail}"
                ),
            }
        }
    }

    /// Removes the update block, resets the installed manifest version and
    /// relaunches Steam so it can update to the latest client.
    pub fn restore_updates_with(&self, hooks: &SteamDowngradeHooks<'_>) -> ActionOutcome {
        let Some(exe) = resolve_steam_exe(&self.steam_path) else {
            return ActionOutcome {
                ok: false,
                message: "steam.exe not found in Steam folder".to_string(),
            };
        };
        if (hooks.is_running)() {
            (hooks.log)("Closing Steam...");
            (hooks.kill)();
            if !(hooks.wait_stopped)() {
                return ActionOutcome {
                    ok: false,
                    message: "Steam did not close in time — close it manually and try again"
                        .to_string(),
                };
            }
        }
        let unblocked = match remove_update_block(&self.steam_path) {
            Ok(changed) => changed,
            Err(err) => {
                return ActionOutcome {
                    ok: false,
                    message: format!("Could not update steam.cfg: {err}"),
                };
            }
        };
        if unblocked {
            (hooks.log)("Removed Steam update block from steam.cfg.");
        }
        let reset = match reset_installed_manifest_version(&self.steam_path) {
            Ok(changed) => changed,
            Err(err) => {
                return ActionOutcome {
                    ok: false,
                    message: format!("Could not reset Steam client manifest: {err}"),
                };
            }
        };
        if reset {
            (hooks.log)("Reset Steam client manifest version for updating.");
        }
        let message = "Automatic Steam updates restored. Steam will update to the latest client on next launch.";
        (hooks.log)(message);
        let (launched, launch_detail) = (hooks.launch)(&exe, &self.steam_path);
        if launched {
            ActionOutcome {
                ok: true,
                message: message.to_string(),
            }
        } else {
            ActionOutcome {
                ok: true,
                message: format!(
                    "Automatic updates restored, but Steam could not reopen: {launch_detail}"
                ),
            }
        }
    }

    #[cfg(windows)]
    fn run_down_updater(exe: &Path, args: &[String], work_dir: &Path) -> (bool, String) {
        let request = ProcessRequest::new(exe.to_string_lossy().into_owned())
            .args(args)
            .current_dir(work_dir.to_path_buf())
            .timeout(Duration::from_secs(20 * 60));
        match run_process(&request) {
            Ok(output) if output.success() => (true, String::new()),
            Ok(output) if output.timed_out => (false, "Steam updater timed out".to_string()),
            Ok(output) => {
                let detail = output
                    .stderr
                    .lines()
                    .rev()
                    .find(|line| !line.trim().is_empty())
                    .or_else(|| {
                        output
                            .stdout
                            .lines()
                            .rev()
                            .find(|line| !line.trim().is_empty())
                    })
                    .unwrap_or("unknown error");
                (
                    false,
                    format!("exit code {} ({detail})", output.exit_code.unwrap_or(-1)),
                )
            }
            Err(err) => (false, err.to_string()),
        }
    }

    /// Downgrades Steam on the current host.
    pub fn downgrade(&self, date: &str, log: &dyn Fn(&str)) -> ActionOutcome {
        #[cfg(windows)]
        {
            let steam_path = &self.steam_path;
            let is_running = || is_proc_running("steam.exe");
            let kill = || {
                let _ = kill_process_by_name("steam.exe");
            };
            let wait_stopped = || {
                let mut waited = 0.0;
                while is_proc_running("steam.exe") && waited < 30.0 {
                    std::thread::sleep(Duration::from_millis(500));
                    waited += 0.5;
                }
                !is_proc_running("steam.exe")
            };
            let work_dir = steam_path.clone();
            let run_command = |exe: &Path, args: &[String]| -> (bool, String) {
                Self::run_down_updater(exe, args, &work_dir)
            };
            let launch = |exe: &Path, steam: &Path| launch_steam_unelevated(exe, Some(steam));
            self.downgrade_with(
                date,
                &SteamDowngradeHooks {
                    is_running: &is_running,
                    kill: &kill,
                    wait_stopped: &wait_stopped,
                    run_command: &run_command,
                    launch: &launch,
                    log,
                },
            )
        }
        #[cfg(not(windows))]
        {
            let _ = (date, log);
            ActionOutcome {
                ok: false,
                message: "Steam client downgrade is only available on Windows builds".to_string(),
            }
        }
    }

    /// Restores automatic Steam updates on the current host.
    pub fn restore_updates(&self, log: &dyn Fn(&str)) -> ActionOutcome {
        #[cfg(windows)]
        {
            let is_running = || is_proc_running("steam.exe");
            let kill = || {
                let _ = kill_process_by_name("steam.exe");
            };
            let wait_stopped = || {
                let mut waited = 0.0;
                while is_proc_running("steam.exe") && waited < 30.0 {
                    std::thread::sleep(Duration::from_millis(500));
                    waited += 0.5;
                }
                !is_proc_running("steam.exe")
            };
            let run_command =
                |_exe: &Path, _args: &[String]| -> (bool, String) { (true, String::new()) };
            let launch = |exe: &Path, steam: &Path| launch_steam_unelevated(exe, Some(steam));
            self.restore_updates_with(&SteamDowngradeHooks {
                is_running: &is_running,
                kill: &kill,
                wait_stopped: &wait_stopped,
                run_command: &run_command,
                launch: &launch,
                log,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = log;
            ActionOutcome {
                ok: false,
                message: "Steam client downgrade is only available on Windows builds".to_string(),
            }
        }
    }
}
