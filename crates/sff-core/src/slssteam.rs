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

//! SLSsteam install/config/patch helpers ported from
//! `sff/linux/slssteam.py`. Process spawning and sudo are injected.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use regex::Regex;

use crate::dotnet_utils::ScriptRun;
use crate::http::{HttpClient, HttpRequest};
use crate::yaml_config::{add_additional_app, patch_missing_slssteam_fields};

/// headcrab installer script URL.
pub const HEADCRAB_URL: &str =
    "https://raw.githubusercontent.com/Deadboy666/h3adcr-b/refs/heads/main/headcrab.sh";
/// headcrab reset URL.
pub const HEADCRAB_RESET_URL: &str = "https://headcrab.pages.dev/reset";
/// headcrab repatch URL.
pub const HEADCRAB_PATCH_URL: &str = "https://headcrab.pages.dev";
/// GitHub latest SLSsteam release endpoint.
pub const SLSTEAM_UPDATE_URL: &str = "https://api.github.com/repos/AceSLS/SLSsteam/releases/latest";

/// Callback running a command through sudo.
pub type RunSudoFn<'a> = dyn Fn(&[String]) -> Result<(), String> + 'a;
/// Callback running the headcrab shell script and capturing output.
pub type RunBashFn<'a> = dyn Fn(&Path, &[(String, String)]) -> Result<ScriptRun, String> + 'a;

/// Path of the version marker file.
pub fn version_file(home: &Path) -> PathBuf {
    home.join(".local")
        .join("share")
        .join("SteaMidra")
        .join("SLSsteam")
        .join("VERSION")
}

/// Flatpak Steam root folder.
pub fn flatpak_steam_dir(home: &Path) -> PathBuf {
    home.join(".var")
        .join("app")
        .join("com.valvesoftware.Steam")
        .join(".steam")
        .join("steam")
}

/// Returns `flatpak` when Flatpak Steam is detected, else `native`.
pub fn detect_steam_type(home: &Path) -> &'static str {
    if flatpak_steam_dir(home).exists() {
        "flatpak"
    } else {
        "native"
    }
}

/// SLSsteam `.so` install directory for a Steam type.
pub fn get_slssteam_install_dir(home: &Path, steam_type: &str) -> PathBuf {
    if steam_type == "flatpak" {
        home.join(".var")
            .join("app")
            .join("com.valvesoftware.Steam")
            .join(".local")
            .join("share")
            .join("SLSsteam")
    } else {
        home.join(".local").join("share").join("SLSsteam")
    }
}

/// SLSsteam config directory for a Steam type.
pub fn get_slssteam_config_dir(home: &Path, steam_type: &str) -> PathBuf {
    if steam_type == "flatpak" {
        home.join(".var")
            .join("app")
            .join("com.valvesoftware.Steam")
            .join(".config")
            .join("SLSsteam")
    } else {
        home.join(".config").join("SLSsteam")
    }
}

/// True when SLSsteam's `.so` exists under the detected Steam type.
pub fn is_installed(is_linux: bool, home: &Path) -> bool {
    if !is_linux {
        return false;
    }
    let steam_type = detect_steam_type(home);
    get_slssteam_install_dir(home, steam_type)
        .join("SLSsteam.so")
        .exists()
}

/// Returns the running status when on Linux, else false.
pub fn steam_is_running_with(is_linux: bool, running: &dyn Fn() -> bool) -> bool {
    is_linux && running()
}

/// Copies the environment without runtime-injection variables.
pub fn clean_system_tool_env(env: &[(String, String)]) -> Vec<(String, String)> {
    crate::linux_steam_process::clean_env_pairs(env)
}

fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(path)?.permissions();
        permissions.set_mode(mode);
        std::fs::set_permissions(path, permissions)?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
    Ok(())
}

/// Patches `steam.sh` to export `LD_AUDIT` pointing at both SLSsteam libraries.
pub fn patch_steam_sh(steam_path: &Path, home: &Path, print_fn: &dyn Fn(&str)) -> bool {
    let steam_sh = steam_path.join("steam.sh");
    if !steam_sh.exists() {
        print_fn(&format!("steam.sh not found at {}", steam_sh.display()));
        return false;
    }
    let install_dir = get_slssteam_install_dir(home, detect_steam_type(home));
    let ld_audit = format!(
        "{}/library-inject.so:{}/SLSsteam.so",
        install_dir.display(),
        install_dir.display()
    );
    let ld_line = format!("export LD_AUDIT={ld_audit}");
    if let Err(err) = set_mode(&steam_sh, 0o644) {
        print_fn(&format!("Failed to patch steam.sh: {err}"));
        return false;
    }
    let text = match std::fs::read_to_string(&steam_sh) {
        Ok(text) => text,
        Err(err) => {
            print_fn(&format!("Failed to patch steam.sh: {err}"));
            return false;
        }
    };
    let mut lines: Vec<String> = text
        .lines()
        .filter(|line| !line.contains("LD_AUDIT"))
        .map(str::to_string)
        .collect();
    let insert_idx = 10.min(lines.len());
    lines.insert(insert_idx, ld_line);
    let new_text = format!("{}\n", lines.join("\n"));
    if let Err(err) = std::fs::write(&steam_sh, new_text) {
        print_fn(&format!("Failed to patch steam.sh: {err}"));
        return false;
    }
    print_fn("Patched steam.sh with LD_AUDIT");
    true
}

/// True on SteamOS / Steam Deck (jupiter script exists and os-release says so).
pub fn is_steamos(is_linux: bool, jupiter_path: &Path, os_release_path: &Path) -> bool {
    if !is_linux || !jupiter_path.exists() {
        return false;
    }
    match std::fs::read(os_release_path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes)
            .to_lowercase()
            .contains("steamos"),
        Err(_) => false,
    }
}

/// True when `~/.bashrc` still contains the broken early-return prompt guard.
pub fn bashrc_has_broken_prompt_guard(bashrc: &Path) -> bool {
    let Ok(bytes) = std::fs::read(bashrc) else {
        return false;
    };
    String::from_utf8_lossy(&bytes)
        .lines()
        .any(|line| line.trim() == "[[ $- != *i* ]] && return")
}

/// Injectable environment for [`patch_steam_jupiter`].
pub struct JupiterContext<'a> {
    /// Whether the host is Linux.
    pub is_linux: bool,
    /// User home directory.
    pub home: &'a Path,
    /// Path of the `steam-jupiter` script.
    pub jupiter_path: &'a Path,
    /// Temporary directory for the patched copy.
    pub temp_dir: &'a Path,
    /// Runs sudo commands.
    pub run_sudo: &'a RunSudoFn<'a>,
    /// User-facing output.
    pub print_fn: &'a dyn Fn(&str),
}

/// Injects the SLSsteam `LD_AUDIT` export into `steam-jupiter`.
pub fn patch_steam_jupiter(ctx: &JupiterContext<'_>) -> bool {
    if !ctx.is_linux {
        return false;
    }
    if !ctx.jupiter_path.exists() {
        (ctx.print_fn)("steam-jupiter not found. Not a Steam Deck?");
        return false;
    }
    let install_dir = get_slssteam_install_dir(ctx.home, detect_steam_type(ctx.home));
    let ld_line = format!(
        "export LD_AUDIT={}/library-inject.so:{}/SLSsteam.so",
        install_dir.display(),
        install_dir.display()
    );
    let raw = match std::fs::read(ctx.jupiter_path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(err) => {
            (ctx.print_fn)(&format!("Cannot read steam-jupiter: {err}"));
            return false;
        }
    };
    let lines: Vec<&str> = raw.lines().collect();
    if lines
        .iter()
        .any(|line| line.contains("LD_AUDIT") && line.contains("SLSsteam"))
    {
        (ctx.print_fn)("Gaming Mode already patched. Nothing to do.");
        return true;
    }
    let Some(exec_idx) = lines
        .iter()
        .rposition(|line| line.trim_start().starts_with("exec "))
    else {
        (ctx.print_fn)("No exec line found in steam-jupiter; refusing to patch.");
        return false;
    };
    let mut patched: Vec<String> = lines[..exec_idx]
        .iter()
        .map(|line| (*line).to_string())
        .collect();
    patched.push(ld_line);
    patched.extend(lines[exec_idx..].iter().map(|line| (*line).to_string()));
    let patched_text = format!("{}\n", patched.join("\n"));
    let tmp = ctx.temp_dir.join("steam-jupiter.patched");
    if let Err(err) = std::fs::write(&tmp, &patched_text) {
        (ctx.print_fn)(&format!("Failed to patch steam-jupiter: {err}"));
        return false;
    }
    let backup = ctx
        .jupiter_path
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join("steam-jupiter.bak");
    let result = (|| -> Result<(), String> {
        if !backup.exists() {
            (ctx.print_fn)("[jupiter] Backing up original to steam-jupiter.bak...");
            (ctx.run_sudo)(&[
                "cp".to_string(),
                ctx.jupiter_path.display().to_string(),
                backup.display().to_string(),
            ])?;
        }
        (ctx.print_fn)("[jupiter] Writing patched steam-jupiter (sudo)...");
        (ctx.run_sudo)(&[
            "cp".to_string(),
            tmp.display().to_string(),
            ctx.jupiter_path.display().to_string(),
        ])?;
        (ctx.run_sudo)(&[
            "chmod".to_string(),
            "755".to_string(),
            ctx.jupiter_path.display().to_string(),
        ])?;
        Ok(())
    })();
    let _ = std::fs::remove_file(&tmp);
    if let Err(err) = result {
        (ctx.print_fn)(&format!(
            "sudo write failed ({err}). In Konsole: sudo steamos-readonly disable"
        ));
        return false;
    }
    (ctx.print_fn)("Gaming Mode patched. Reboot into Gaming Mode to test.");
    true
}

/// Creates `steam.cfg` when absent, never clobbering an existing file.
pub fn create_steam_cfg(steam_path: &Path, print_fn: &dyn Fn(&str)) -> bool {
    let cfg_path = steam_path.join("steam.cfg");
    if cfg_path.exists() {
        return true;
    }
    let content = "BootStrapperInhibitAll=enable\nBootStrapperForceSelfUpdate=disable\n";
    if let Err(err) = std::fs::write(&cfg_path, content) {
        print_fn(&format!("Failed to create steam.cfg: {err}"));
        return false;
    }
    print_fn(&format!("Created steam.cfg at {}", cfg_path.display()));
    true
}

fn write_temp_and_replace(target: &Path, content: &str) -> std::io::Result<()> {
    let mut name = target
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(".tmp");
    let tmp = target.with_file_name(name);
    std::fs::write(&tmp, content)?;
    if let Err(err) = std::fs::rename(&tmp, target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

/// Applies correct defaults and required fields to an SLSsteam config file.
pub fn patch_slssteam_config(config_dir: &Path, print_fn: &dyn Fn(&str)) -> bool {
    let config_path = config_dir.join("config.yaml");
    let marker = config_dir.join(".headcrabd");
    if marker.exists() {
        return false;
    }
    if !config_path.exists() {
        return false;
    }
    let original = match std::fs::read_to_string(&config_path) {
        Ok(text) => text,
        Err(err) => {
            print_fn(&format!("Could not patch SLSsteam config.yaml: {err}"));
            return false;
        }
    };
    let mut text = original.clone();
    let patches: [(&str, &str); 7] = [
        (r"^SafeMode:.*", "SafeMode: no"),
        (r"^WarnHashMissmatch:.*", "WarnHashMissmatch: no"),
        (r"^NotifyInit:.*", "NotifyInit: yes"),
        (r"^Notifications:.*", "Notifications: yes"),
        (r"^DisableUpdates:.*", "DisableUpdates: yes"),
        (r"^DisableCloud:.*", "DisableCloud: yes"),
        (r"^DisableFamilyShareLock:.*", "DisableFamilyShareLock: yes"),
    ];
    for (pattern, replacement) in patches {
        let full = format!("(?m){pattern}");
        if let Ok(regex) = Regex::new(&full) {
            text = regex.replace_all(&text, replacement).into_owned();
        }
    }
    let final_text = patch_missing_slssteam_fields(&config_path, &text);
    if final_text != original {
        let backup = config_path.with_extension("bak");
        if !backup.exists() {
            let _ = std::fs::copy(&config_path, &backup);
        }
        if let Err(err) = write_temp_and_replace(&config_path, &final_text) {
            print_fn(&format!("Could not patch SLSsteam config.yaml: {err}"));
            return false;
        }
    }
    if let Err(err) = std::fs::write(&marker, "patched by SteaMidra\n") {
        print_fn(&format!("Could not patch SLSsteam config.yaml: {err}"));
        return false;
    }
    print_fn(
        "SLSsteam config.yaml patched (SafeMode, WarnHashMissmatch, Notifications, DisableUpdates, DisableCloud, DisableFamilyShareLock, missing fields filled).",
    );
    true
}

/// Installed SLSsteam version from our VERSION file, `unknown` for a foreign
/// install, or `None` when not installed.
pub fn get_installed_version(home: &Path) -> Option<String> {
    let vfile = version_file(home);
    if let Ok(text) = std::fs::read_to_string(&vfile) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    for steam_type in ["flatpak", "native"] {
        if get_slssteam_install_dir(home, steam_type)
            .join("SLSsteam.so")
            .exists()
        {
            return Some("unknown".to_string());
        }
    }
    None
}

/// Result of checking GitHub for the latest SLSsteam release.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateInfo {
    /// Installed version marker.
    pub installed: Option<String>,
    /// Latest release tag when the request succeeded.
    pub latest: Option<String>,
    /// True when a different release is available.
    pub update_available: bool,
}

/// Checks GitHub for an SLSsteam update.
pub fn check_update_available(
    is_linux: bool,
    home: &Path,
    http: &dyn HttpClient,
    print_fn: &dyn Fn(&str),
) -> UpdateInfo {
    if !is_linux {
        return UpdateInfo::default();
    }
    let installed = get_installed_version(home);
    let mut result = UpdateInfo {
        installed,
        latest: None,
        update_available: false,
    };
    let response = match http.send(&HttpRequest::get(SLSTEAM_UPDATE_URL).timeout_ms(10_000)) {
        Ok(response) => response,
        Err(err) => {
            print_fn(&format!("Could not check for SLSsteam updates: {err}"));
            return result;
        }
    };
    if !response.is_success() {
        print_fn(&format!(
            "Could not check for SLSsteam updates: HTTP {}",
            response.status
        ));
        return result;
    }
    let Some(data) = response.json() else {
        print_fn("Could not check for SLSsteam updates: invalid JSON");
        return result;
    };
    let latest = data
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    if !latest.is_empty()
        && let Some(installed) = &result.installed
        && !installed.is_empty()
        && installed != &latest
    {
        result.update_available = true;
    }
    result.latest = Some(latest);
    result
}

/// Strips CloudRedirect code from headcrab.sh before executing it.
pub fn cr_filter(lines: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        let lower = line.to_lowercase();
        if lower.contains("cloudredirect") && (line.contains("=\"") || line.contains("='")) {
            if lower.contains("cloudredirectdir") || lower.contains("flatpakcloudredirectdir") {
                out.push(line.clone());
                continue;
            }
            out.push("# [SteaMidra] CloudRedirect line removed\n".to_string());
            continue;
        }
        if (lower.contains("wget") || lower.contains("curl"))
            && (lower.contains("cloud_redirect") || lower.contains("cloudredirect"))
        {
            out.push("# [SteaMidra] CloudRedirect download blocked\n".to_string());
            continue;
        }
        if lower.contains("flatpak")
            && (lower.contains("cloudredirect") || lower.contains("cloud_redirect"))
            && lower.contains("install")
        {
            out.push("# [SteaMidra] CloudRedirect flatpak blocked\n".to_string());
            continue;
        }
        let trimmed = lower.trim();
        if matches!(
            trimmed,
            "crinstall" | "crinstall;" | "wherecr_install" | "crconfigcheck"
        ) {
            out.push("# [SteaMidra] CloudRedirect call blocked\n".to_string());
            continue;
        }
        out.push(line.clone());
    }
    out
}

fn split_lines_keepends(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    text.split_inclusive('\n')
        .map(str::to_string)
        .collect::<Vec<_>>()
}

/// Injectable environment for [`setup_via_headcrab`].
pub struct HeadcrabContext<'a> {
    /// Whether the host is Linux.
    pub is_linux: bool,
    /// User home directory.
    pub home: &'a Path,
    /// Steam root folder.
    pub steam_path: &'a Path,
    /// Temporary directory for the downloaded script.
    pub temp_dir: &'a Path,
    /// Base environment inherited by the installer.
    pub base_env: &'a [(String, String)],
    /// HTTP client for downloading the script.
    pub http: &'a dyn HttpClient,
    /// Runs the downloaded script.
    pub run_bash: &'a RunBashFn<'a>,
    /// Kills leftover headcrab child processes.
    pub cleanup_zombies: &'a dyn Fn(),
    /// User-facing output.
    pub print_fn: &'a dyn Fn(&str),
}

/// Downloads and runs headcrab.sh to install SLSsteam, then applies patches.
pub fn setup_via_headcrab(ctx: &HeadcrabContext<'_>) -> bool {
    if !ctx.is_linux {
        return false;
    }
    (ctx.print_fn)("\n[headcrab] Downloading headcrab installer...");
    let script_path = ctx.temp_dir.join("headcrab_install.sh");
    let response = match ctx
        .http
        .send(&HttpRequest::get(HEADCRAB_URL).timeout_ms(60_000))
    {
        Ok(response) => response,
        Err(err) => {
            (ctx.print_fn)(&format!("headcrab download failed: {err}"));
            return false;
        }
    };
    if !response.is_success() {
        (ctx.print_fn)(&format!(
            "headcrab download failed: HTTP {}",
            response.status
        ));
        return false;
    }
    let text = String::from_utf8_lossy(&response.body).into_owned();
    let filtered = cr_filter(&split_lines_keepends(&text));
    if let Err(err) = std::fs::write(&script_path, filtered.concat()) {
        (ctx.print_fn)(&format!("headcrab download failed: {err}"));
        return false;
    }
    let env: Vec<(String, String)> = ctx
        .base_env
        .iter()
        .filter(|(key, _)| key != "LD_LIBRARY_PATH" && key != "LD_PRELOAD")
        .cloned()
        .collect();
    (ctx.print_fn)("[headcrab] Running installer (this may take a few minutes)...");
    let outcome = if let Err(err) = set_mode(&script_path, 0o755) {
        (ctx.print_fn)(&format!("headcrab failed: {err}"));
        false
    } else {
        match (ctx.run_bash)(&script_path, &env) {
            Ok(run) => {
                for line in &run.lines {
                    let trimmed = line.trim_end();
                    if !trimmed.is_empty() {
                        (ctx.print_fn)(trimmed);
                    }
                }
                (ctx.cleanup_zombies)();
                if run.returncode == 0 {
                    (ctx.print_fn)("\n[headcrab] SLSsteam installation completed.");
                    let steam_type = detect_steam_type(ctx.home);
                    let config_dir = get_slssteam_config_dir(ctx.home, steam_type);
                    let _ = patch_slssteam_config(&config_dir, ctx.print_fn);
                    let _ = patch_steam_sh(ctx.steam_path, ctx.home, ctx.print_fn);
                    let _ = create_steam_cfg(ctx.steam_path, ctx.print_fn);
                    true
                } else {
                    (ctx.print_fn)(&format!(
                        "\n[headcrab] Installer exited with code {}",
                        run.returncode
                    ));
                    false
                }
            }
            Err(err) => {
                (ctx.cleanup_zombies)();
                (ctx.print_fn)(&format!("headcrab failed: {err}"));
                false
            }
        }
    };
    let _ = std::fs::remove_file(&script_path);
    outcome
}

fn digit_stem(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    if !stem.is_empty() && stem.bytes().all(|b| b.is_ascii_digit()) && stem != "0" {
        Some(stem.to_string())
    } else {
        None
    }
}

/// Migrates existing Lua files and ACFs into the SLSsteam config once.
pub fn migrate_existing_games(is_linux: bool, home: &Path, print_fn: &dyn Fn(&str)) -> usize {
    if !is_linux {
        return 0;
    }
    let steam_type = detect_steam_type(home);
    let config_dir = get_slssteam_config_dir(home, steam_type);
    let config_path = config_dir.join("config.yaml");
    let marker = config_dir.join(".sm_migrated");
    if marker.exists() || !config_path.exists() {
        return 0;
    }
    let steam_path = if steam_type == "flatpak" {
        flatpak_steam_dir(home)
    } else {
        home.join(".steam").join("steam")
    };
    let mut found: BTreeSet<String> = BTreeSet::new();
    let stplugin = steam_path.join("config").join("stplug-in");
    if let Ok(entries) = std::fs::read_dir(&stplugin) {
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("lua")
                && let Some(stem) = digit_stem(&path)
            {
                found.insert(stem);
            }
        }
    }
    let libs = crate::library::steam_libs(&steam_path).unwrap_or_default();
    for library in libs {
        let acf_dir = library.join("steamapps");
        let Ok(entries) = std::fs::read_dir(&acf_dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !name.starts_with("appmanifest_") || !name.ends_with(".acf") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let aid = stem.replacen("appmanifest_", "", 1);
            if !aid.is_empty() && aid.bytes().all(|b| b.is_ascii_digit()) && aid != "0" {
                found.insert(aid);
            }
        }
    }
    if found.is_empty() {
        let _ = std::fs::write(&marker, "ok\n");
        return 0;
    }
    let mut imported = 0usize;
    for app_id in &found {
        if add_additional_app(&config_path, app_id, "migrated from existing install") {
            imported += 1;
        }
    }
    if imported > 0
        && let Ok(text) = std::fs::read_to_string(&config_path)
    {
        let _ = patch_missing_slssteam_fields(&config_path, &text);
    }
    print_fn(&format!(
        "[migrate] Added {imported} existing game(s) to SLSsteam config."
    ));
    let _ = std::fs::write(&marker, "ok\n");
    found.len()
}

/// Callback stopping Steam, surfacing a failure to log.
pub type KillSteamResultFn<'a> = dyn Fn() -> Result<(), String> + 'a;
/// Callback launching Steam.
pub type StartSteamResultFn<'a> = dyn Fn() -> Result<(), String> + 'a;
/// Callback executing a headcrab URL with the cleaned environment.
pub type RunHeadcrabUrlFn<'a> = dyn Fn(&str, &[(String, String)]) -> Result<ScriptRun, String> + 'a;
/// Callback asking the user whether to install/update SLSsteam.
pub type AskSlsUpdateFn<'a> = dyn Fn(Option<&str>, &str) -> bool + 'a;
/// Callback installing SLSsteam via headcrab.
pub type InstallSlsFn<'a> = dyn Fn(&Path, &dyn Fn(&str)) + 'a;

/// Injectable environment for [`fix_hash_mismatch_with`].
pub struct HashFixContext<'a> {
    /// Whether the host is Linux.
    pub is_linux: bool,
    /// User home directory.
    pub home: &'a Path,
    /// Steam root folder.
    pub steam_path: &'a Path,
    /// Base environment inherited by the headcrab commands.
    pub base_env: &'a [(String, String)],
    /// Stops Steam (called twice).
    pub kill_steam: &'a KillSteamResultFn<'a>,
    /// Starts Steam briefly to reconfigure the bootstrap.
    pub start_steam: &'a StartSteamResultFn<'a>,
    /// Runs a headcrab URL (`curl | bash`) and returns its output.
    pub run_url: &'a RunHeadcrabUrlFn<'a>,
    /// Sleep hook receiving seconds.
    pub sleep_seconds: &'a dyn Fn(u64),
    /// Kills leftover headcrab child processes.
    pub cleanup_zombies: &'a dyn Fn(),
    /// User-facing output.
    pub print_fn: &'a dyn Fn(&str),
}

fn headcrab_env(base: &[(String, String)]) -> Vec<(String, String)> {
    base.iter()
        .filter(|(key, _)| key != "LD_LIBRARY_PATH" && key != "LD_PRELOAD")
        .cloned()
        .collect()
}

fn print_script_lines(run: &ScriptRun, print_fn: &dyn Fn(&str)) {
    for line in &run.lines {
        let trimmed = line.trim_end();
        if !trimmed.is_empty() {
            print_fn(trimmed);
        }
    }
}

fn run_headcrab_step(ctx: &HashFixContext<'_>, url: &str, label: &str) -> bool {
    let env = headcrab_env(ctx.base_env);
    match (ctx.run_url)(url, &env) {
        Ok(run) => {
            print_script_lines(&run, ctx.print_fn);
            if run.returncode != 0 {
                (ctx.print_fn)(&format!(
                    "[hashfix] {label} exited with code {}",
                    run.returncode
                ));
            }
            true
        }
        Err(err) => {
            (ctx.print_fn)(&format!("[hashfix] {label} failed: {err}"));
            false
        }
    }
}

/// Fixes the "Unknown steamclient.so hash" error by resetting and repatching
/// SLSsteam through headcrab.
pub fn fix_hash_mismatch_with(ctx: &HashFixContext<'_>) -> bool {
    if !ctx.is_linux {
        return false;
    }
    let steam_type = detect_steam_type(ctx.home);
    (ctx.print_fn)("\n[hashfix] Stopping Steam...");
    if let Err(err) = (ctx.kill_steam)() {
        (ctx.print_fn)(&format!("  Could not kill Steam: {err}"));
    }

    (ctx.print_fn)("[hashfix] Running headcrab reset (downgrading Steam bootstrap)...");
    if !run_headcrab_step(ctx, HEADCRAB_RESET_URL, "Reset") {
        return false;
    }

    (ctx.print_fn)("[hashfix] Launching Steam briefly to reconfigure bootstrap...");
    match (ctx.start_steam)() {
        Ok(()) => {
            (ctx.print_fn)("  Waiting 30 seconds for Steam to initialise...");
            (ctx.sleep_seconds)(30);
        }
        Err(err) => {
            (ctx.print_fn)(&format!("  Steam launch failed: {err}"));
        }
    }

    (ctx.print_fn)("[hashfix] Stopping Steam again...");
    let _ = (ctx.kill_steam)();

    (ctx.print_fn)("[hashfix] Running headcrab install to repatch SLSsteam...");
    if !run_headcrab_step(ctx, HEADCRAB_PATCH_URL, "Repatch") {
        return false;
    }

    (ctx.print_fn)("[hashfix] Re-patching SLSsteam configuration...");
    (ctx.cleanup_zombies)();
    let config_dir = get_slssteam_config_dir(ctx.home, steam_type);
    let _ = patch_slssteam_config(&config_dir, ctx.print_fn);
    let _ = patch_steam_sh(ctx.steam_path, ctx.home, ctx.print_fn);
    let _ = create_steam_cfg(ctx.steam_path, ctx.print_fn);
    (ctx.print_fn)("[hashfix] SLSsteam hash issue fixed. Launch Steam normally.");
    true
}

/// Injectable environment for [`check_and_notify_update_with`].
pub struct UpdateNotifyContext<'a> {
    /// Whether the host is Linux.
    pub is_linux: bool,
    /// User home directory.
    pub home: &'a Path,
    /// HTTP client used for the release check.
    pub http: &'a dyn HttpClient,
    /// Whether Steam is currently running.
    pub steam_running: &'a dyn Fn() -> bool,
    /// Optional consent prompt; `None` installs immediately.
    pub ask: Option<&'a AskSlsUpdateFn<'a>>,
    /// Installs SLSsteam into the Steam root.
    pub install: &'a InstallSlsFn<'a>,
    /// User-facing output.
    pub print_fn: &'a dyn Fn(&str),
}

/// Startup check that offers/installs SLSsteam updates, staying quiet while
/// Steam runs or when the release endpoint is unreachable.
pub fn check_and_notify_update_with(ctx: &UpdateNotifyContext<'_>) -> bool {
    if !ctx.is_linux {
        return false;
    }
    let info = check_update_available(true, ctx.home, ctx.http, &|_| {});
    let Some(latest) = info.latest.clone().filter(|value| !value.is_empty()) else {
        return false;
    };
    let needs_install = info.installed.is_none() || info.update_available;
    if !needs_install {
        return false;
    }
    if (ctx.steam_running)() {
        return false;
    }
    if let Some(ask) = ctx.ask
        && !ask(info.installed.as_deref(), &latest)
    {
        return false;
    }
    let steam_path = if detect_steam_type(ctx.home) == "flatpak" {
        flatpak_steam_dir(ctx.home)
    } else {
        ctx.home.join(".steam").join("steam")
    };
    match &info.installed {
        Some(installed) => {
            if !info.update_available {
                return false;
            }
            (ctx.print_fn)(&format!(
                "SLSsteam update available: {installed} -> {latest}. Installing..."
            ));
            (ctx.install)(&steam_path, ctx.print_fn);
            true
        }
        None => {
            (ctx.print_fn)(&format!(
                "SLSsteam not installed. Installing latest ({latest})..."
            ));
            (ctx.install)(&steam_path, ctx.print_fn);
            true
        }
    }
}
