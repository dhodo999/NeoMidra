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

//! Fix Game orchestrator helpers.
//!
//! Port of `sff/game/fix_game/service.py`: DRM detection through the Steam
//! Store API, PICS launch-config extraction, `Launch.bat` / `launch.sh` /
//! `launch_wine.sh` generation plus `LUTRIS_SETUP.txt`, running-process
//! closing, restore reporting, GSE tool lookup/staging and the
//! `saves_folder_name` post-processing. Process execution of Steamless, the
//! GSE tool and the inner Goldberg apply flow stay with the CLI layer.

use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use crate::config_generator::{
    ConfigGenerator, DlcFetcher, GenerateOptions, write_global_settings,
};
use crate::fix_game_cache::FixGameCache;
use crate::goldberg_applier::GoldbergApplier;
use crate::goldberg_updater::GoldbergUpdater;
use crate::http::{HttpClient, HttpRequest};
use crate::process_runner::{ProcessOutput, ProcessRequest, run_process};

/// Steam Store API base.
pub const STEAM_STORE_API: &str = "https://store.steampowered.com/api";

/// Goldberg emulation mode selected for a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmuMode {
    /// Replace Steam API DLLs (or `.so` on native Linux).
    Regular,
    /// ColdClient loader (kept for backward compatibility).
    ColdclientLoader,
    /// ColdClient loader with Python-generated config.
    ColdclientSimple,
    /// ColdClient loader driven by the GSE Fork tool.
    ColdclientAdvanced,
    /// ColdLoader DLL proxy mode.
    ColdloaderDll,
}

impl EmuMode {
    /// Predecessor enum value string.
    pub fn as_str(self) -> &'static str {
        match self {
            EmuMode::Regular => "regular",
            EmuMode::ColdclientLoader => "coldclient_loader",
            EmuMode::ColdclientSimple => "coldclient_simple",
            EmuMode::ColdclientAdvanced => "coldclient_advanced",
            EmuMode::ColdloaderDll => "coldloader_dll",
        }
    }

    /// Parses a predecessor enum value string.
    pub fn parse(value: &str) -> Option<EmuMode> {
        match value {
            "regular" => Some(EmuMode::Regular),
            "coldclient_loader" => Some(EmuMode::ColdclientLoader),
            "coldclient_simple" => Some(EmuMode::ColdclientSimple),
            "coldclient_advanced" => Some(EmuMode::ColdclientAdvanced),
            "coldloader_dll" => Some(EmuMode::ColdloaderDll),
            _ => None,
        }
    }

    fn is_coldclient(self) -> bool {
        matches!(
            self,
            EmuMode::ColdclientLoader | EmuMode::ColdclientSimple | EmuMode::ColdclientAdvanced
        )
    }
}

/// Result of the store DRM check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrmCheckResult {
    /// No DRM reported.
    Clean,
    /// Some DRM reported (forces ColdClient).
    DrmDetected,
    /// Denuvo detected (abort).
    Denuvo,
    /// Third-party account required (abort).
    ThirdParty,
    /// Store lookup failed.
    Error,
}

impl DrmCheckResult {
    /// Predecessor enum value string.
    pub fn as_str(self) -> &'static str {
        match self {
            DrmCheckResult::Clean => "clean",
            DrmCheckResult::DrmDetected => "drm_detected",
            DrmCheckResult::Denuvo => "denuvo",
            DrmCheckResult::ThirdParty => "third_party",
            DrmCheckResult::Error => "error",
        }
    }
}

/// Platform family used when generating launch scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchPlatform {
    /// Native Windows game.
    Windows,
    /// Linux native build.
    LinuxNative,
    /// Windows build running through Proton/Wine on Linux.
    LinuxWine,
}

impl LaunchPlatform {
    /// Picks the platform family from the host and linux-native flags.
    pub fn from_flags(is_linux: bool, linux_native: bool) -> LaunchPlatform {
        if !is_linux {
            LaunchPlatform::Windows
        } else if linux_native {
            LaunchPlatform::LinuxNative
        } else {
            LaunchPlatform::LinuxWine
        }
    }

    fn is_linux(self) -> bool {
        !matches!(self, LaunchPlatform::Windows)
    }

    fn is_wine(self) -> bool {
        matches!(self, LaunchPlatform::LinuxWine)
    }
}

/// One launch configuration extracted from PICS data.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchConfig {
    /// Executable path/name.
    pub executable: String,
    /// Command line arguments.
    pub arguments: String,
    /// Working directory.
    pub workingdir: String,
    /// Human description.
    pub description: String,
}

/// Kills top-level game executables; returns `true` if anything was killed.
#[cfg(windows)]
fn default_killer(name: &str) -> bool {
    let mut command = std::process::Command::new("taskkill");
    command.args(["/F", "/IM", name]);
    crate::process_runner::hide_console_window(&mut command);
    command
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Kills top-level game executables; returns `true` if anything was killed.
#[cfg(not(windows))]
fn default_killer(name: &str) -> bool {
    std::process::Command::new("pkill")
        .args(["-x", name])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// Closes running top-level `.exe` processes in `game_dir` before touching
/// game files, using `killer` to terminate each name. Sleeps briefly when
/// `sleep_after` is true and something was killed.
pub fn close_game_processes_with(
    game_dir: &Path,
    log: &dyn Fn(&str),
    killer: &dyn Fn(&str) -> bool,
    sleep_after: bool,
) {
    if !game_dir.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(game_dir) else {
        return;
    };
    let mut exe_names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .filter(|name| name.to_lowercase().ends_with(".exe"))
        .collect();
    exe_names.sort();
    if exe_names.is_empty() {
        return;
    }
    let mut killed_any = false;
    for name in &exe_names {
        if killer(name) {
            killed_any = true;
        }
    }
    if killed_any {
        log(&format!(
            "Closed running game process(es) before fixing: {}",
            exe_names.join(", ")
        ));
        if sleep_after {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
}

/// Closes running game processes using the platform killer.
pub fn close_game_processes(game_dir: &Path, log: &dyn Fn(&str)) {
    close_game_processes_with(game_dir, log, &default_killer, true);
}

/// Extracts launch configurations from PICS data for `target_os`
/// (`"windows"` or `"linux"`).
pub fn extract_launch_configs(pics_data: &Value, target_os: &str) -> Vec<LaunchConfig> {
    let Some(launch) = pics_data
        .get("config")
        .and_then(|config| config.get("launch"))
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    let mut configs = Vec::new();
    for value in launch.values() {
        let oslist = value
            .get("config")
            .and_then(|config| config.get("oslist"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        if !oslist.is_empty() && !oslist.contains(target_os) {
            continue;
        }
        let field = |name: &str| {
            value
                .get(name)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        configs.push(LaunchConfig {
            executable: field("executable"),
            arguments: field("arguments"),
            workingdir: field("workingdir"),
            description: field("description"),
        });
    }
    configs
}

/// Renders `LUTRIS_SETUP.txt`.
pub fn render_lutris_setup(exe_name: &str) -> String {
    format!(
        "To launch this game on Linux with Lutris:\n\n1. Open Lutris, click \"+\" (top-left), choose Wine as runner.\n2. Game Options:\n   - Executable: {exe_name}\n   - Wine prefix: Create a folder called 'prefix' in this game directory and select it.\n3. Runner Options:\n   - Wine version: select the latest 'lutris-*' Wine build.\n   - Optionally enable fsync / esync if your kernel supports it.\n4. Save and launch.\n\nNote: On first launch, saves will be in:\n  prefix/drive_c/users/<name>/AppData/Roaming/GSE Saves/\n\nFor LAN multiplayer, use ZeroTier or similar VPN.\nDefault Goldberg port: 47584 — make sure it is open in your firewall.\n"
    )
}

/// Writes `LUTRIS_SETUP.txt` next to the game.
pub fn write_lutris_setup(game_path: &Path, exe_name: &str, log: &dyn Fn(&str)) {
    if std::fs::write(
        game_path.join("LUTRIS_SETUP.txt"),
        render_lutris_setup(exe_name),
    )
    .is_ok()
    {
        log("✓ Created LUTRIS_SETUP.txt with Lutris/Wine instructions");
    }
}

fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn relative_path(base: &Path, target: &Path) -> String {
    let base_components: Vec<Component> = base.components().collect();
    let target_components: Vec<Component> = target.components().collect();
    let mut common = 0;
    while common < base_components.len()
        && common < target_components.len()
        && base_components[common] == target_components[common]
    {
        common += 1;
    }
    let mut parts: Vec<String> = Vec::new();
    for _ in common..base_components.len() {
        parts.push("..".to_string());
    }
    for component in &target_components[common..] {
        parts.push(component.as_os_str().to_string_lossy().into_owned());
    }
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join(std::path::MAIN_SEPARATOR_STR)
    }
}

/// Generates launch scripts (`Launch*.bat`, `launch*.sh`, `launch_wine*.sh`,
/// `LUTRIS_SETUP.txt`) from cached PICS launch configs or the main exe /
/// ColdClient loader.
pub fn generate_launch_scripts(
    cache: &FixGameCache,
    _applier: &GoldbergApplier,
    app_id: i64,
    game_dir: &Path,
    emu_mode: &str,
    platform: LaunchPlatform,
    log: &dyn Fn(&str),
) {
    let is_linux = platform.is_linux();
    let is_wine = platform.is_wine();
    if let Some(pics_data) = cache.load_pics_data(app_id) {
        let target_os = if is_linux { "linux" } else { "windows" };
        let launch_configs = extract_launch_configs(&pics_data, target_os);
        if !launch_configs.is_empty() {
            for (index, config) in launch_configs.iter().enumerate() {
                let exe = &config.executable;
                let args = &config.arguments;
                let workdir = &config.workingdir;
                let desc_suffix = if index > 0 {
                    format!("_{}", config.description.replace(' ', "_"))
                } else {
                    String::new()
                };
                if is_linux {
                    let sh_suffix = if is_wine { "_wine" } else { "" };
                    let sh_name = format!("launch{sh_suffix}{desc_suffix}.sh");
                    let exec_cmd = if is_wine {
                        format!("wine \"{exe}\" {args}")
                    } else {
                        format!("\"{exe}\" {args}")
                    };
                    let workdir_part = if workdir.is_empty() {
                        String::new()
                    } else {
                        format!("/{workdir}")
                    };
                    let content = format!(
                        "#!/bin/sh\ncd \"$(dirname \"$0\"){workdir_part}\"\nexec {exec_cmd}\n"
                    );
                    let script_path = game_dir.join(&sh_name);
                    let _ = std::fs::write(&script_path, content);
                    make_executable(&script_path);
                    log(&format!("✓ Created {sh_name} ({exe})"));
                } else {
                    let bat_name = format!("Launch{desc_suffix}.bat");
                    let content = format!(
                        "@echo off\ncd /d \"%~dp0{workdir}\"\nstart \"\" \"{exe}\" {args}\n"
                    );
                    let _ = std::fs::write(game_dir.join(&bat_name), content);
                    log(&format!("✓ Created {bat_name} ({exe})"));
                }
            }
            if is_wine {
                let first = &launch_configs[0];
                let exe_name = if first.executable.is_empty() {
                    "game.exe"
                } else {
                    first.executable.as_str()
                };
                write_lutris_setup(game_dir, exe_name, log);
            }
            return;
        }
    }
    let mode = EmuMode::parse(emu_mode);
    if mode.is_some_and(EmuMode::is_coldclient) {
        for loader in [
            "steamclient_loader_x64.exe",
            "steamclient_loader_x86.exe",
            "steamclient_loader_x32.exe",
        ] {
            if (game_dir.join(loader)).exists() {
                if is_wine {
                    let content =
                        format!("#!/bin/sh\ncd \"$(dirname \"$0\")\"\nexec wine \"{loader}\"\n");
                    let script_path = game_dir.join("launch_wine.sh");
                    let _ = std::fs::write(&script_path, content);
                    make_executable(&script_path);
                    log(&format!("✓ Created launch_wine.sh (wine {loader})"));
                    write_lutris_setup(game_dir, loader, log);
                } else if !is_linux {
                    let content = format!("@echo off\ncd /d \"%~dp0\"\nstart \"\" \"{loader}\"\n");
                    let _ = std::fs::write(game_dir.join("Launch.bat"), content);
                    log(&format!("✓ Created Launch.bat (via {loader})"));
                }
                return;
            }
        }
    }
    if is_wine {
        if let Some(main_exe) = crate::goldberg_applier::find_main_exe(game_dir) {
            let exe_name = main_exe
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let content =
                format!("#!/bin/sh\ncd \"$(dirname \"$0\")\"\nexec wine \"{exe_name}\"\n");
            let script_path = game_dir.join("launch_wine.sh");
            let _ = std::fs::write(&script_path, content);
            make_executable(&script_path);
            log(&format!("✓ Created launch_wine.sh (wine {exe_name})"));
            write_lutris_setup(game_dir, &exe_name, log);
        }
    } else if is_linux {
        if let Some(main_bin) = crate::goldberg_applier::find_main_binary_linux(game_dir) {
            let bin_rel = relative_path(game_dir, &main_bin);
            let content = format!("#!/bin/sh\ncd \"$(dirname \"$0\")\"\nexec \"{bin_rel}\"\n");
            let script_path = game_dir.join("launch.sh");
            let _ = std::fs::write(&script_path, content);
            make_executable(&script_path);
            log(&format!("✓ Created launch.sh ({bin_rel})"));
        }
    } else if let Some(main_exe) = crate::goldberg_applier::find_main_exe(game_dir) {
        let exe_rel = relative_path(game_dir, &main_exe);
        let content = format!("@echo off\ncd /d \"%~dp0\"\nstart \"\" \"{exe_rel}\"\n");
        let _ = std::fs::write(game_dir.join("Launch.bat"), content);
        log(&format!("✓ Created Launch.bat ({exe_rel})"));
    }
}

/// Checks the Steam Store API for DRM notices.
pub fn check_drm(http: &dyn HttpClient, app_id: i64, log: &dyn Fn(&str)) -> DrmCheckResult {
    let url = format!("{STEAM_STORE_API}/appdetails?appids={app_id}");
    let request = HttpRequest::get(url).timeout_ms(15_000);
    let response = match http.send(&request) {
        Ok(response) if response.is_success() => response,
        Ok(response) => {
            log(&format!(
                "DRM check failed: HTTP status {}",
                response.status
            ));
            return DrmCheckResult::Error;
        }
        Err(err) => {
            log(&format!("DRM check failed: {err}"));
            return DrmCheckResult::Error;
        }
    };
    let Some(data) = response.json() else {
        log("DRM check failed: invalid JSON response");
        return DrmCheckResult::Error;
    };
    let app_data = data.get(app_id.to_string()).unwrap_or(&Value::Null);
    let truthy = |value: Option<&Value>| match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        _ => false,
    };
    if !truthy(app_data.get("success")) {
        log("Could not fetch store data");
        return DrmCheckResult::Error;
    }
    let details = app_data.get("data").unwrap_or(&Value::Null);
    let drm_notice = details
        .get("drm_notice")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if drm_notice.to_lowercase().contains("denuvo") {
        log(&format!("DRM: Denuvo detected ({drm_notice})"));
        return DrmCheckResult::Denuvo;
    }
    let ext_account = details
        .get("ext_user_account_notice")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if !ext_account.is_empty() {
        log(&format!("Third-party account required: {ext_account}"));
        return DrmCheckResult::ThirdParty;
    }
    if !drm_notice.is_empty() {
        log(&format!("DRM notice: {drm_notice}"));
        return DrmCheckResult::DrmDetected;
    }
    log("No DRM detected");
    DrmCheckResult::Clean
}

/// Bundled GSE tool lookup: bundle dir, project root, then the staged APPDATA
/// copy (Windows only).
pub fn find_gse_exe_with(
    meipass: Option<&Path>,
    root: &Path,
    appdata: Option<&Path>,
    is_windows: bool,
) -> Option<PathBuf> {
    if !is_windows {
        return None;
    }
    const REL: &str = "third_party/gbe_fork_tools/generate_emu_config/generate_emu_config.exe";
    if let Some(bundle) = meipass {
        let candidate = bundle.join(REL);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    let rooted = root.join(REL);
    if rooted.exists() {
        return Some(rooted);
    }
    let staged = appdata?
        .join("SteaMidra")
        .join("gse_tool")
        .join("generate_emu_config.exe");
    staged.exists().then_some(staged)
}

fn copy_dir_recursive(source: &Path, destination: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Stages the GSE tool folder into a writable run directory: copies the exe,
/// its `_internal/` folder and sibling support files (skipping `output/`).
pub fn stage_gse_tool(config_exe: &Path, run_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(run_dir).map_err(|err| err.to_string())?;
    let run_exe = run_dir.join("generate_emu_config.exe");
    std::fs::copy(config_exe, &run_exe).map_err(|err| err.to_string())?;
    let Some(source_dir) = config_exe.parent() else {
        return Ok(());
    };
    let internal = source_dir.join("_internal");
    if internal.is_dir() {
        copy_dir_recursive(&internal, &run_dir.join("_internal")).map_err(|err| err.to_string())?;
    }
    let entries = std::fs::read_dir(source_dir).map_err(|err| err.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if entry.file_name() == "generate_emu_config.exe" {
            continue;
        }
        std::fs::copy(&path, run_dir.join(entry.file_name())).map_err(|err| err.to_string())?;
    }
    Ok(())
}

/// Ensures a GSE-generated `configs.user.ini` carries `saves_folder_name`.
pub fn ensure_gse_user_ini(user_ini: &Path) {
    let existing = std::fs::read_to_string(user_ini).ok();
    match existing {
        Some(content) => {
            if !content.contains("saves_folder_name") {
                let updated = format!("{content}\n[user::saves]\nsaves_folder_name=GSE Saves\n");
                let _ = std::fs::write(user_ini, updated);
            }
        }
        None => {
            if let Some(parent) = user_ini.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(user_ini, "[user::saves]\nsaves_folder_name=GSE Saves\n");
        }
    }
}

/// Restores SteamStub/Goldberg changes, deletes `Launch*.bat` scripts and
/// reports what was reverted. `killer` closes running game processes.
pub fn restore_game_with(
    _cache: &FixGameCache,
    applier: &GoldbergApplier,
    game_dir: &Path,
    log: &dyn Fn(&str),
    killer: &dyn Fn(&str) -> bool,
) -> (bool, String) {
    log("=== Restoring Game ===");
    close_game_processes_with(game_dir, log, killer, true);
    let stub_restored = crate::steamstub::SteamStubUnpacker::restore_directory_in(game_dir, log);
    let (_gb_ok, gb_msg) = applier.restore(game_dir, log);
    let mut bat_count = 0;
    if let Ok(entries) = std::fs::read_dir(game_dir) {
        let mut bats: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("Launch") && name.ends_with(".bat"))
            })
            .collect();
        bats.sort();
        for bat in bats {
            let name = bat
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            match std::fs::remove_file(&bat) {
                Ok(()) => {
                    log(&format!("Deleted {name}"));
                    bat_count += 1;
                }
                Err(err) => log(&format!("Failed to delete {name}: {err}")),
            }
        }
    }
    log("=== Restore Complete ===");
    let nothing_done = stub_restored == 0 && gb_msg.starts_with("No backups") && bat_count == 0;
    if nothing_done {
        return (
            false,
            "Nothing to revert in this folder — no Fix Game backups, no steam_settings/, no launch scripts. Either Fix Game was never applied here or the changes are already reverted."
                .to_string(),
        );
    }
    let mut parts: Vec<String> = Vec::new();
    if stub_restored > 0 {
        parts.push(format!("{stub_restored} SteamStub backup(s)"));
    }
    if !gb_msg.is_empty() && !gb_msg.starts_with("No backups") {
        parts.push(gb_msg.to_lowercase());
    }
    if bat_count > 0 {
        parts.push(format!("{bat_count} launch script(s)"));
    }
    let summary = if parts.is_empty() {
        "Revert complete".to_string()
    } else {
        format!("Reverted: {}", parts.join(", "))
    };
    (true, summary)
}

/// Restores a game using the platform process killer.
pub fn restore_game(
    cache: &FixGameCache,
    applier: &GoldbergApplier,
    game_dir: &Path,
    log: &dyn Fn(&str),
) -> (bool, String) {
    restore_game_with(cache, applier, game_dir, log, &default_killer)
}

/// Parses Lua content for DLC pairs, caches it for `app_id` and logs nothing.
pub fn cache_from_lua(cache: &FixGameCache, lua_content: &str, app_id: i64) {
    let info = crate::fix_game_cache::parse_lua_for_cache(lua_content, app_id);
    cache.save_app_info(&info);
}

/// Request passed to a GSE tool process runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GseRunRequest<'a> {
    /// Steam app id argument.
    pub app_id: i64,
    /// Executable to launch (staged copy when staging succeeded).
    pub exe: &'a Path,
    /// Working directory for the child process.
    pub run_dir: &'a Path,
    /// Extra environment variables (`GSE_CFG_USERNAME`/`PASSWORD`).
    pub env: Vec<(String, String)>,
}

/// Injected GSE tool process hook.
pub type GseRunner<'a> = dyn Fn(&GseRunRequest<'_>) -> Result<ProcessOutput, String> + 'a;

/// Default GSE process runner using [`run_process`] with a 120 s timeout and
/// `PYTHONHOME`/`PYTHONPATH` stripped like the predecessor.
pub fn run_process_gse(request: &GseRunRequest<'_>) -> Result<ProcessOutput, String> {
    let mut process = ProcessRequest::new(request.exe.display().to_string())
        .arg(request.app_id.to_string())
        .current_dir(request.run_dir)
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH")
        .timeout(std::time::Duration::from_secs(120));
    for (name, value) in &request.env {
        process = process.env(name, value);
    }
    run_process(&process).map_err(|err| err.to_string())
}

fn log_tail(text: &str, limit: usize, prefix: &str, log: &dyn Fn(&str)) {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(limit);
    for line in &lines[start..] {
        log(&format!("{prefix}{line}"));
    }
}

/// Injectable environment for [`run_gse_config_with`].
pub struct GseConfigContext<'a> {
    /// Located `generate_emu_config.exe`.
    pub config_exe: &'a Path,
    /// Target game directory.
    pub game_dir: &'a Path,
    /// Writable staging/run directory.
    pub run_dir: &'a Path,
    /// Steam app id argument.
    pub app_id: i64,
    /// `anonymous` or `login`.
    pub auth_mode: &'a str,
    /// Login username.
    pub username: &'a str,
    /// Login password.
    pub password: &'a str,
    /// Process runner hook.
    pub runner: &'a GseRunner<'a>,
    /// Output sink.
    pub log: &'a dyn Fn(&str),
}

/// Runs `generate_emu_config.exe` (GSE Fork) with staging, output capture and
/// `steam_settings/` copy-back. Returns `true` when config generation and copy
/// succeeded.
pub fn run_gse_config_with(ctx: &GseConfigContext<'_>) -> bool {
    let config_exe = ctx.config_exe;
    let game_dir = ctx.game_dir;
    let run_dir = ctx.run_dir;
    let app_id = ctx.app_id;
    let auth_mode = ctx.auth_mode;
    let username = ctx.username;
    let password = ctx.password;
    let runner = ctx.runner;
    let log = ctx.log;
    let (effective_dir, run_exe) = match stage_gse_tool(config_exe, run_dir) {
        Ok(()) => {
            log(&format!("✓ GSE tool staged to {}", run_dir.display()));
            (
                run_dir.to_path_buf(),
                run_dir.join("generate_emu_config.exe"),
            )
        }
        Err(err) => {
            log(&format!(
                "Warning: could not stage GSE tool to APPDATA ({err}) — running in-place"
            ));
            let dir = config_exe
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default();
            (dir, config_exe.to_path_buf())
        }
    };
    let mut env = Vec::new();
    if auth_mode == "login" && !username.is_empty() && !password.is_empty() {
        env.push(("GSE_CFG_USERNAME".to_string(), username.to_string()));
        env.push(("GSE_CFG_PASSWORD".to_string(), password.to_string()));
        log(&format!("GSE Fork: login as {username}"));
    } else {
        log("GSE Fork: anonymous mode");
    }
    let request = GseRunRequest {
        app_id,
        exe: &run_exe,
        run_dir: &effective_dir,
        env,
    };
    log(&format!(
        "Running generate_emu_config.exe for app {app_id}..."
    ));
    let output = match runner(&request) {
        Ok(output) => output,
        Err(err) => {
            log(&format!("Error running generate_emu_config.exe: {err}"));
            return false;
        }
    };
    if output.timed_out {
        log("generate_emu_config.exe timed out after 120 s");
        return false;
    }
    log_tail(&output.stdout, 15, "  [gse] ", log);
    log_tail(&output.stderr, 5, "  [gse-err] ", log);
    let code = output.exit_code.unwrap_or(-1);
    if code != 0 {
        log(&format!("generate_emu_config.exe exited with code {code}"));
        return false;
    }
    log("✓ GSE Fork config generation complete");
    let src_settings = effective_dir
        .join("output")
        .join(app_id.to_string())
        .join("steam_settings");
    if !src_settings.exists() {
        log(&format!(
            "GSE Fork output not found — expected {}",
            src_settings.display()
        ));
        log("  Config generation may have failed silently; check [gse] lines above");
        return false;
    }
    let dst_settings = game_dir.join("steam_settings");
    if let Err(err) = copy_dir_recursive(&src_settings, &dst_settings) {
        log(&format!(
            "Error copying GSE steam_settings to {}: {err}",
            dst_settings.display()
        ));
        return false;
    }
    log("✓ Copied steam_settings from GSE Fork output");
    ensure_gse_user_ini(&dst_settings.join("configs.user.ini"));
    true
}

/// Options for [`FixGameService::fix_game_with`], defaulting to the
/// predecessor values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixGameOptions {
    /// Steam app id.
    pub app_id: i64,
    /// Game folder to fix.
    pub game_dir: PathBuf,
    /// Root for global/per-game `GSE Saves` data.
    pub gbe_saves_root: PathBuf,
    /// Optional Steam Web API key (empty/missing uses the bundled key).
    pub steam_web_api_key: Option<String>,
    /// Game language for configs.
    pub language: String,
    /// Steam64 id for configs.
    pub steam_id: String,
    /// Player display name.
    pub player_name: String,
    /// Emulation mode string (`regular`, `coldclient_simple`, ...).
    pub emu_mode: String,
    /// Skip Steam Store DRM detection.
    pub skip_drm_check: bool,
    /// Skip SteamStub unpacking.
    pub skip_steamstub: bool,
    /// Use Steamless experimental mode.
    pub steamless_experimental: bool,
    /// Skip Goldberg auto-update.
    pub skip_goldberg_update: bool,
    /// Generate launch scripts in step 5.
    pub create_launch_bat: bool,
    /// Optional custom avatar image.
    pub avatar_path: Option<PathBuf>,
    /// Skip API calls in the config generator.
    pub simple_settings: bool,
    /// GSE auth mode (`anonymous` or `login`).
    pub gse_auth_mode: String,
    /// GSE login username.
    pub gse_username: String,
    /// GSE login password.
    pub gse_password: String,
    /// Native Linux build flag (false means Proton/Wine on Linux).
    pub linux_native: bool,
    /// Host platform flag used for auto-detection/logging.
    pub is_linux: bool,
    /// Optional bundled default avatar (`SFF.png`).
    pub default_avatar_path: Option<PathBuf>,
}

impl FixGameOptions {
    /// Creates options with predecessor defaults for `app_id` and `game_dir`.
    pub fn new(
        app_id: i64,
        game_dir: impl AsRef<Path>,
        gbe_saves_root: impl AsRef<Path>,
    ) -> FixGameOptions {
        FixGameOptions {
            app_id,
            game_dir: game_dir.as_ref().to_path_buf(),
            gbe_saves_root: gbe_saves_root.as_ref().to_path_buf(),
            steam_web_api_key: None,
            language: "english".to_string(),
            steam_id: "76561198001737783".to_string(),
            player_name: "Player".to_string(),
            emu_mode: "regular".to_string(),
            skip_drm_check: false,
            skip_steamstub: false,
            steamless_experimental: true,
            skip_goldberg_update: false,
            create_launch_bat: true,
            avatar_path: None,
            simple_settings: false,
            gse_auth_mode: "anonymous".to_string(),
            gse_username: String::new(),
            gse_password: String::new(),
            linux_native: false,
            is_linux: !cfg!(windows),
            default_avatar_path: None,
        }
    }
}

/// External-process and platform seams for the Fix Game pipeline.
pub trait FixGameBackend {
    /// Ensures cached Goldberg files are available.
    fn update_goldberg(
        &self,
        updater: &GoldbergUpdater,
        http: &dyn HttpClient,
        third_party_root: &Path,
        linux_native: bool,
        log: &dyn Fn(&str),
    ) -> bool;
    /// Runs the GSE config tool.
    fn generate_gse_config(
        &self,
        app_id: i64,
        game_dir: &Path,
        auth_mode: &str,
        username: &str,
        password: &str,
        log: &dyn Fn(&str),
    ) -> bool;
    /// Unpacks SteamStub executables; `None` when Steamless is unavailable.
    fn unpack_steamstub(
        &self,
        cache: &FixGameCache,
        game_dir: &Path,
        experimental: bool,
        log: &dyn Fn(&str),
    ) -> Option<usize>;
    /// Closes running game processes before touching files.
    fn close_processes(&self, game_dir: &Path, log: &dyn Fn(&str));
    /// Applies Goldberg/ColdClient files, returning `(success, message)`.
    fn apply_emulator(
        &self,
        applier: &GoldbergApplier,
        game_dir: &Path,
        app_id: i64,
        mode: EmuMode,
        linux_native: bool,
        log: &dyn Fn(&str),
    ) -> (bool, String);
}

/// Concrete backend wired to the existing Goldberg/applier helpers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultFixGameBackend {
    /// Located GSE `generate_emu_config.exe`.
    pub gse_config_exe: Option<PathBuf>,
    /// Writable staging directory for the GSE tool.
    pub gse_run_dir: Option<PathBuf>,
    /// Explicit Steamless binary path (otherwise discovered under `root`).
    pub steamless_path: Option<PathBuf>,
    /// Application root containing `third_party/`.
    pub root: Option<PathBuf>,
    /// Optional APPDATA root for the Steamless tool fallback lookup.
    pub appdata: Option<PathBuf>,
    /// Resolved .NET 9 executable for Linux Steamless DLL runs.
    pub dotnet_path: Option<PathBuf>,
    /// Resolved `wine` executable for the Linux EXE fallback.
    pub wine_program: Option<PathBuf>,
    /// Host platform flag (true on Windows).
    pub is_windows: bool,
}

// On non-Windows every field defaults to `None`/`false`, which looks derivable to
// clippy, but `is_windows` must stay platform-dependent.
#[allow(clippy::derivable_impls)]
impl Default for DefaultFixGameBackend {
    fn default() -> DefaultFixGameBackend {
        DefaultFixGameBackend {
            gse_config_exe: None,
            gse_run_dir: None,
            steamless_path: None,
            root: None,
            appdata: None,
            dotnet_path: None,
            wine_program: None,
            is_windows: cfg!(windows),
        }
    }
}

impl FixGameBackend for DefaultFixGameBackend {
    fn update_goldberg(
        &self,
        updater: &GoldbergUpdater,
        http: &dyn HttpClient,
        third_party_root: &Path,
        linux_native: bool,
        log: &dyn Fn(&str),
    ) -> bool {
        updater.ensure_goldberg(http, third_party_root, false, linux_native, None, log)
    }

    fn generate_gse_config(
        &self,
        app_id: i64,
        game_dir: &Path,
        auth_mode: &str,
        username: &str,
        password: &str,
        log: &dyn Fn(&str),
    ) -> bool {
        let (Some(exe), Some(run_dir)) = (&self.gse_config_exe, &self.gse_run_dir) else {
            log("generate_emu_config.exe not found in any search location");
            return false;
        };
        let runner: &GseRunner<'_> = &run_process_gse;
        let ctx = GseConfigContext {
            config_exe: exe,
            game_dir,
            run_dir,
            app_id,
            auth_mode,
            username,
            password,
            runner,
            log,
        };
        run_gse_config_with(&ctx)
    }

    fn unpack_steamstub(
        &self,
        _cache: &FixGameCache,
        game_dir: &Path,
        experimental: bool,
        log: &dyn Fn(&str),
    ) -> Option<usize> {
        let steamless = self.steamless_path.clone().or_else(|| {
            self.root.as_deref().and_then(|root| {
                crate::steamstub::find_steamless_with(
                    root,
                    self.is_windows,
                    self.appdata.as_deref(),
                )
            })
        });
        let unpacker = crate::steamstub::SteamStubUnpacker::new(steamless);
        if !unpacker.is_available_with(
            self.is_windows,
            self.dotnet_path.is_some(),
            self.wine_program.is_some(),
        ) {
            return None;
        }
        let runner: &crate::steamstub::SteamStubRunner<'_> = &crate::process_runner::run_steamstub;
        let ctx = crate::steamstub::SteamStubRunContext {
            is_windows: self.is_windows,
            dotnet_path: self.dotnet_path.as_deref(),
            wine_program: self.wine_program.as_deref(),
            runner: &runner,
            log,
        };
        Some(unpacker.unpack_directory_with(game_dir, experimental, &ctx))
    }

    fn close_processes(&self, game_dir: &Path, log: &dyn Fn(&str)) {
        close_game_processes(game_dir, log);
    }

    fn apply_emulator(
        &self,
        applier: &GoldbergApplier,
        game_dir: &Path,
        app_id: i64,
        mode: EmuMode,
        linux_native: bool,
        log: &dyn Fn(&str),
    ) -> (bool, String) {
        if !cfg!(windows) && linux_native {
            return applier.apply_linux(game_dir, log);
        }
        match mode {
            EmuMode::Regular => applier.apply(game_dir, log),
            EmuMode::ColdclientLoader | EmuMode::ColdclientSimple | EmuMode::ColdclientAdvanced => {
                if cfg!(windows) {
                    applier.deploy_coldclient_loader(game_dir, &app_id.to_string(), log)
                } else {
                    log("ColdClient mode is Windows-only — falling back to regular mode on Linux");
                    applier.apply(game_dir, log)
                }
            }
            EmuMode::ColdloaderDll => {
                if cfg!(windows) {
                    applier.apply_coldloader_dll(game_dir, &app_id.to_string(), log)
                } else {
                    log(
                        "ColdLoader DLL mode is Windows-only — falling back to regular mode on Linux",
                    );
                    applier.apply(game_dir, log)
                }
            }
        }
    }
}

fn detect_linux_api_presence(game_dir: &Path) -> (bool, bool) {
    let mut has_so = false;
    let mut has_dll = false;
    let mut stack = vec![game_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                if name.eq_ignore_ascii_case("libsteam_api.so") {
                    has_so = true;
                } else if name.eq_ignore_ascii_case("steam_api.dll") {
                    has_dll = true;
                }
            }
        }
    }
    (has_so, has_dll)
}

/// Orchestrates the full Fix Game pipeline over cached Goldberg files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixGameService {
    cache: FixGameCache,
    updater: GoldbergUpdater,
    applier: GoldbergApplier,
    third_party_root: PathBuf,
}

impl FixGameService {
    /// Creates the service using the fix-game cache and bundled tools root.
    pub fn new(cache_dir: &Path, third_party_root: &Path) -> FixGameService {
        let cache = FixGameCache::new(cache_dir);
        let updater = GoldbergUpdater::new(cache.goldberg_dir());
        let applier = GoldbergApplier::new(cache.goldberg_dir(), third_party_root);
        FixGameService {
            cache,
            updater,
            applier,
            third_party_root: third_party_root.to_path_buf(),
        }
    }

    /// The backing cache.
    pub fn cache(&self) -> &FixGameCache {
        &self.cache
    }

    /// Runs the full Fix Game pipeline, returning `true` on success.
    pub fn fix_game_with(
        &self,
        http: &dyn HttpClient,
        backend: &dyn FixGameBackend,
        options: &FixGameOptions,
        dlc_fetcher: Option<&DlcFetcher<'_>>,
        log: &dyn Fn(&str),
    ) -> bool {
        let mut linux_native = options.linux_native;
        if options.is_linux && options.game_dir.is_dir() {
            let (has_so, has_dll) = detect_linux_api_presence(&options.game_dir);
            if has_so && !has_dll {
                linux_native = true;
            } else if has_dll && !has_so {
                linux_native = false;
            }
        }
        log(&format!(
            "=== Fix Game Pipeline: App {} ===",
            options.app_id
        ));
        log(&format!("Game directory: {}", options.game_dir.display()));
        log(&format!("Mode: {}", options.emu_mode));
        if options.is_linux {
            log(&format!(
                "Platform: Linux ({})",
                if linux_native {
                    "native"
                } else {
                    "Proton/Wine"
                }
            ));
        }
        let mut emu_mode = options.emu_mode.clone();
        if !options.skip_drm_check {
            log("\n--- Step 0: DRM Detection ---");
            match check_drm(http, options.app_id, log) {
                DrmCheckResult::Denuvo => {
                    log("ABORT: Denuvo DRM detected — cannot be bypassed by Goldberg");
                    return false;
                }
                DrmCheckResult::ThirdParty => {
                    log("ABORT: Game requires third-party account — may not work with Goldberg");
                    return false;
                }
                DrmCheckResult::DrmDetected => {
                    log("DRM detected — forcing ColdClient mode");
                    if emu_mode == "regular" {
                        emu_mode = EmuMode::ColdclientSimple.as_str().to_string();
                    }
                }
                DrmCheckResult::Clean | DrmCheckResult::Error => {}
            }
        }
        log("\n--- Step 1: Goldberg Update ---");
        if !options.skip_goldberg_update {
            if !backend.update_goldberg(
                &self.updater,
                http,
                &self.third_party_root,
                linux_native,
                log,
            ) {
                log("WARNING: Could not update Goldberg — using cached/bundled version");
                if !self.cache.has_goldberg_dlls(linux_native) {
                    log("ABORT: No Goldberg files available");
                    return false;
                }
            }
        } else {
            log("Goldberg auto-update skipped");
            if !self.cache.has_goldberg_dlls(linux_native) {
                log("No cached files found — copying from bundled third_party...");
                if !self
                    .updater
                    .copy_bundled_fallback(&self.third_party_root, linux_native, log)
                {
                    log(
                        "ABORT: No Goldberg files available (cache empty and bundled fallback failed)",
                    );
                    return false;
                }
            }
        }
        log("\n--- Step 2: Config Generation ---");
        let api_key = options
            .steam_web_api_key
            .clone()
            .filter(|key| !key.is_empty())
            .unwrap_or_else(|| crate::strings::steam_web_api_key().to_string());
        let cached = self.cache.load_app_info(options.app_id);
        let generator = ConfigGenerator::new(Some(api_key));
        let mut gen_options = GenerateOptions::new(
            options.app_id,
            options.game_dir.clone(),
            options.gbe_saves_root.clone(),
        );
        gen_options.language = options.language.clone();
        gen_options.steam_id = options.steam_id.clone();
        gen_options.player_name = options.player_name.clone();
        gen_options.dlc_list = cached.as_ref().map(|info| info.dlc_list.clone());
        gen_options.cloud_save_paths = cached.as_ref().map(|info| info.cloud_save_paths.clone());
        gen_options.avatar_path = options.avatar_path.clone();
        gen_options.simple_mode = options.simple_settings;
        gen_options.default_avatar_path = options.default_avatar_path.clone();
        if EmuMode::parse(&emu_mode) == Some(EmuMode::ColdclientAdvanced) {
            if !backend.generate_gse_config(
                options.app_id,
                &options.game_dir,
                &options.gse_auth_mode,
                &options.gse_username,
                &options.gse_password,
                log,
            ) {
                log("⚠ GSE tool unavailable — falling back to Python config generator");
                generator.generate(http, &gen_options, dlc_fetcher, log);
            }
            let global_dir = options.gbe_saves_root.join("settings");
            if let Err(err) = write_global_settings(
                &global_dir,
                &options.player_name,
                &options.steam_id,
                &options.language,
                options.avatar_path.as_deref(),
                options.default_avatar_path.as_deref(),
                log,
            ) {
                log(&format!("Error: {err}"));
                return false;
            }
        } else {
            generator.generate(http, &gen_options, dlc_fetcher, log);
        }
        let gse_saves = options.gbe_saves_root.join(options.app_id.to_string());
        let _ = std::fs::create_dir_all(&gse_saves);
        log(&format!("Save data: {}", gse_saves.display()));
        if !options.skip_steamstub {
            log("\n--- Step 3: SteamStub Unpacking ---");
            backend.close_processes(&options.game_dir, log);
            match backend.unpack_steamstub(
                &self.cache,
                &options.game_dir,
                options.steamless_experimental,
                log,
            ) {
                Some(count) if count > 0 => {
                    log(&format!("Unpacked {count} SteamStub-protected file(s)"));
                }
                Some(_) => log("No SteamStub protection detected"),
                None => log("Steamless not available — skipping SteamStub check"),
            }
        }
        log("\n--- Step 4: Goldberg Application ---");
        backend.close_processes(&options.game_dir, log);
        let Some(mode) = EmuMode::parse(&emu_mode) else {
            log(&format!("Unknown mode: {emu_mode}"));
            return false;
        };
        let (success, message) = backend.apply_emulator(
            &self.applier,
            &options.game_dir,
            options.app_id,
            mode,
            linux_native,
            log,
        );
        log(&message);
        if !success {
            return false;
        }
        if options.create_launch_bat {
            log("\n--- Step 5: Launch Script ---");
            let platform = LaunchPlatform::from_flags(options.is_linux, linux_native);
            generate_launch_scripts(
                &self.cache,
                &self.applier,
                options.app_id,
                &options.game_dir,
                &emu_mode,
                platform,
                log,
            );
        } else {
            log("\n--- Step 5: Launch Script (skipped) ---");
        }
        log("\n=== Fix Game Complete ===");
        true
    }
}
