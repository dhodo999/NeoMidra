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

//! Linux Steam process management with SLSteam injection support, ported from
//! `sff/linux/steam_process.py`.

use std::path::{Path, PathBuf};

/// Environment variables stripped from child processes to avoid leaking an
/// AppImage/system-tool runtime into Steam.
pub const SYSTEM_TOOL_ENV_KEYS: [&str; 12] = [
    "LD_LIBRARY_PATH",
    "LD_PRELOAD",
    "LD_AUDIT",
    "PYTHONHOME",
    "PYTHONPATH",
    "QT_PLUGIN_PATH",
    "QML2_IMPORT_PATH",
    "APPIMAGE",
    "APPDIR",
    "OWD",
    "ARGV0",
    "APPIMAGE_UUID",
];

/// Default SLSteam library paths for a home directory.
pub fn default_slssteam_paths(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".local/share/SLSsteam/SLSsteam.so"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/SLSsteam/SLSsteam.so"),
    ]
}

/// Default library-inject paths for a home directory.
pub fn default_library_inject_paths(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".local/share/SLSsteam/library-inject.so"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/SLSsteam/library-inject.so"),
    ]
}

/// Candidate Steam roots in lookup order (deduplicated).
pub fn manual_steam_roots(home: &Path, steam_path: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(path) = steam_path {
        roots.push(path.to_path_buf());
    }
    roots.extend([
        home.join(".steam/steam"),
        home.join(".local/share/Steam"),
        home.join(".var/app/com.valvesoftware.Steam/.steam/steam"),
    ]);
    let mut unique: Vec<PathBuf> = Vec::new();
    for root in roots {
        if !unique.contains(&root) {
            unique.push(root);
        }
    }
    unique
}

/// Finds a `.so` beside one of the manual Steam roots.
pub fn find_manual_steam_so(
    filename: &str,
    home: &Path,
    steam_path: Option<&Path>,
) -> Option<PathBuf> {
    for root in manual_steam_roots(home, steam_path) {
        let candidate = root.join(filename);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

/// Cached live `.so` paths found in `/proc/<pid>/maps`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapsPaths {
    /// Live path of `SLSsteam.so`.
    pub slssteam_so: Option<String>,
    /// Live path of `library-inject.so` / `libSLS-library-inject.so`.
    pub library_inject_so: Option<String>,
}

/// Scans proc maps text and returns the last existing path for each library.
pub fn parse_proc_maps(text: &str) -> MapsPaths {
    let mut paths = MapsPaths::default();
    for line in text.lines() {
        let is_sls = line.contains("SLSsteam.so");
        let is_lib = !is_sls
            && (line.contains("library-inject.so") || line.contains("libSLS-library-inject.so"));
        if !is_sls && !is_lib {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() <= 5 {
            continue;
        }
        let Some(last) = parts.last() else {
            continue;
        };
        if !Path::new(last).exists() {
            continue;
        }
        if is_sls {
            paths.slssteam_so = Some((*last).to_string());
        } else {
            paths.library_inject_so = Some((*last).to_string());
        }
    }
    paths
}

/// Why reading `/proc/<pid>/maps` failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapReadError {
    /// Permission denied opening the maps file.
    PermissionDenied,
    /// Any other read failure.
    Other(String),
}

/// Function spawning a program with an environment.
pub type SpawnFn<'a> = dyn Fn(&str, &[(String, String)]) -> Result<(), SpawnError> + 'a;

/// Failure from launching a process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpawnError {
    /// The executable was not found.
    NotFound,
    /// Any other spawn failure.
    Other(String),
}

/// Result of attempting to kill Steam.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KillResult {
    /// True when a process was found and killed.
    pub killed: bool,
    /// Cached SLSteam path from proc maps.
    pub slssteam_so: Option<String>,
    /// Cached library-inject path from proc maps.
    pub library_inject_so: Option<String>,
}

/// Injectable environment for [`kill_steam`].
pub struct KillContext<'a> {
    /// Whether the host is Linux.
    pub is_linux: bool,
    /// Finds the Steam process id.
    pub find_steam_pid: &'a dyn Fn() -> Option<u32>,
    /// Reads `/proc/<pid>/maps`.
    pub read_maps: &'a dyn Fn(u32) -> Result<String, MapReadError>,
    /// Kills and waits for a pid.
    pub kill: &'a dyn Fn(u32) -> Result<(), String>,
    /// User-facing output.
    pub print_fn: &'a dyn Fn(&str),
    /// Diagnostic log.
    pub log: &'a dyn Fn(&str),
}

/// Kills the running Steam process, caching `.so` paths from proc maps first.
pub fn kill_steam(ctx: &KillContext<'_>) -> KillResult {
    if !ctx.is_linux {
        (ctx.print_fn)("kill_steam() is only supported on Linux.");
        return KillResult::default();
    }
    let Some(pid) = (ctx.find_steam_pid)() else {
        (ctx.print_fn)("Steam process not found (may already be stopped).");
        return KillResult::default();
    };
    let maps_file = format!("/proc/{pid}/maps");
    let paths = match (ctx.read_maps)(pid) {
        Ok(text) => {
            let paths = parse_proc_maps(&text);
            if let Some(path) = &paths.slssteam_so {
                (ctx.log)(&format!("Cached SLSsteam.so path from maps: {path}"));
            }
            if let Some(path) = &paths.library_inject_so {
                (ctx.log)(&format!("Cached library-inject.so path from maps: {path}"));
            }
            paths
        }
        Err(MapReadError::PermissionDenied) => {
            (ctx.log)(&format!(
                "Permission denied reading {maps_file} — .so paths not cached."
            ));
            MapsPaths::default()
        }
        Err(MapReadError::Other(err)) => {
            (ctx.log)(&format!("Could not read {maps_file}: {err}"));
            MapsPaths::default()
        }
    };
    let killed = match (ctx.kill)(pid) {
        Ok(()) => {
            (ctx.print_fn)(&format!("Steam process killed (PID {pid})."));
            true
        }
        Err(err) => {
            (ctx.print_fn)(&format!("Failed to kill Steam: {err}"));
            (ctx.log)(&format!("kill_steam error: {err}"));
            false
        }
    };
    KillResult {
        killed,
        slssteam_so: paths.slssteam_so,
        library_inject_so: paths.library_inject_so,
    }
}

/// Outcome of starting Steam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartStatus {
    /// Steam launched successfully.
    Success,
    /// Launch failed.
    Failed,
    /// SLSteam libraries were missing.
    NeedsUserPath,
}

impl StartStatus {
    /// Python-compatible status string.
    pub fn as_str(&self) -> &'static str {
        match self {
            StartStatus::Success => "SUCCESS",
            StartStatus::Failed => "FAILED",
            StartStatus::NeedsUserPath => "NEEDS_USER_PATH",
        }
    }
}

/// Removes runtime-related variables from an environment pair list.
pub fn clean_env_pairs(env: &[(String, String)]) -> Vec<(String, String)> {
    env.iter()
        .filter(|(key, _)| !SYSTEM_TOOL_ENV_KEYS.contains(&key.as_str()))
        .cloned()
        .collect()
}

fn set_env(pairs: &mut Vec<(String, String)>, key: &str, value: String) {
    if let Some(entry) = pairs.iter_mut().find(|(existing, _)| existing == key) {
        entry.1 = value;
    } else {
        pairs.push((key.to_string(), value));
    }
}

/// Injectable environment for [`start_steam_with_slssteam`].
pub struct SlsLaunchContext<'a> {
    /// Whether the host is Linux.
    pub is_linux: bool,
    /// Base environment inherited by Steam.
    pub env: &'a [(String, String)],
    /// Spawns `steam` with the prepared environment.
    pub spawn: &'a SpawnFn<'a>,
    /// User-facing output.
    pub print_fn: &'a dyn Fn(&str),
    /// Diagnostic log.
    pub log: &'a dyn Fn(&str),
}

/// Launches Steam with `LD_AUDIT` pointing at both SLSteam libraries.
pub fn start_steam_with_slssteam(
    slssteam_path: &str,
    library_inject_path: &str,
    ctx: &SlsLaunchContext<'_>,
) -> StartStatus {
    if !ctx.is_linux {
        return StartStatus::Failed;
    }
    if slssteam_path.is_empty() || !Path::new(slssteam_path).exists() {
        (ctx.print_fn)(&format!("SLSteam.so not found: {slssteam_path}"));
        return StartStatus::NeedsUserPath;
    }
    if library_inject_path.is_empty() || !Path::new(library_inject_path).exists() {
        (ctx.print_fn)(&format!(
            "library-inject.so not found: {library_inject_path}"
        ));
        return StartStatus::NeedsUserPath;
    }
    let mut env = clean_env_pairs(ctx.env);
    let audit = format!("{library_inject_path}:{slssteam_path}");
    set_env(&mut env, "LD_AUDIT", audit.clone());
    (ctx.log)(&format!("Starting Steam with LD_AUDIT={audit}"));
    match (ctx.spawn)("steam", &env) {
        Ok(()) => {
            (ctx.print_fn)("Steam started with SLSteam injection.");
            StartStatus::Success
        }
        Err(SpawnError::NotFound) => {
            (ctx.print_fn)("steam command not found in PATH.");
            StartStatus::Failed
        }
        Err(SpawnError::Other(err)) => {
            (ctx.print_fn)(&format!("Failed to start Steam with SLSteam: {err}"));
            (ctx.log)(&format!("start_steam_with_slssteam error: {err}"));
            StartStatus::Failed
        }
    }
}

/// One install that a Steam update would wipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokenInstall {
    /// App id string.
    pub appid: String,
    /// Detected problems.
    pub problems: Vec<String>,
}

/// Injectable environment for [`start_steam`].
pub struct StartContext<'a> {
    /// Whether the host is Linux.
    pub is_linux: bool,
    /// User home directory.
    pub home: &'a Path,
    /// Optional manual Steam install folder.
    pub steam_path: Option<&'a Path>,
    /// Cached SLSteam path from [`kill_steam`].
    pub cached_slssteam: Option<&'a str>,
    /// Cached library-inject path from [`kill_steam`].
    pub cached_library_inject: Option<&'a str>,
    /// Broken-install scan result.
    pub scan_broken: &'a dyn Fn() -> Result<Vec<BrokenInstall>, String>,
    /// Base environment inherited by Steam.
    pub env: &'a [(String, String)],
    /// Spawns `steam` with the prepared environment.
    pub spawn: &'a SpawnFn<'a>,
    /// User-facing output.
    pub print_fn: &'a dyn Fn(&str),
    /// Diagnostic log.
    pub log: &'a dyn Fn(&str),
}

fn resolve_so(
    cached: Option<&str>,
    defaults: &[PathBuf],
    filename: &str,
    ctx: &StartContext<'_>,
) -> Option<String> {
    if let Some(path) = cached
        && !path.is_empty()
        && Path::new(path).exists()
    {
        return Some(path.to_string());
    }
    for candidate in defaults {
        if candidate.exists() {
            (ctx.log)(&format!(
                "Found {filename} at default path: {}",
                candidate.display()
            ));
            return Some(candidate.display().to_string());
        }
    }
    find_manual_steam_so(filename, ctx.home, ctx.steam_path).map(|path| path.display().to_string())
}

/// Starts Steam on Linux, injecting SLSteam when both libraries are found.
pub fn start_steam(ctx: &StartContext<'_>) -> StartStatus {
    if !ctx.is_linux {
        (ctx.print_fn)("start_steam() is only supported on Linux.");
        return StartStatus::Failed;
    }
    match (ctx.scan_broken)() {
        Ok(broken) => {
            for entry in &broken {
                (ctx.print_fn)(&format!(
                    "App {} would be wiped by a Steam Update ({}). Re-download it through SteaMidra and do not press Update in Steam.",
                    entry.appid,
                    entry.problems.join("; ")
                ));
            }
            if !broken.is_empty() {
                (ctx.log)(&format!(
                    "start_steam: {} install(s) would not survive a Steam Update",
                    broken.len()
                ));
            }
        }
        Err(err) => {
            (ctx.log)(&format!("start_steam: broken-install scan failed: {err}"));
        }
    }
    let defaults_sls = default_slssteam_paths(ctx.home);
    let defaults_lib = default_library_inject_paths(ctx.home);
    let slssteam_path = resolve_so(ctx.cached_slssteam, &defaults_sls, "SLSteam.so", ctx);
    let library_inject_path = resolve_so(
        ctx.cached_library_inject,
        &defaults_lib,
        "library-inject.so",
        ctx,
    );
    if let (Some(sls), Some(lib)) = (&slssteam_path, &library_inject_path) {
        let launch_ctx = SlsLaunchContext {
            is_linux: ctx.is_linux,
            env: ctx.env,
            spawn: ctx.spawn,
            print_fn: ctx.print_fn,
            log: ctx.log,
        };
        return start_steam_with_slssteam(sls, lib, &launch_ctx);
    }
    let mut missing: Vec<&str> = Vec::new();
    if slssteam_path.is_none() {
        missing.push("SLSteam.so");
    }
    if library_inject_path.is_none() {
        missing.push("library-inject.so");
    }
    (ctx.print_fn)(&format!(
        "SLSteam libraries not found: {}",
        missing.join(", ")
    ));
    (ctx.print_fn)("Starting Steam without SLSteam injection.");
    let env = clean_env_pairs(ctx.env);
    match (ctx.spawn)("steam", &env) {
        Ok(()) => {
            (ctx.print_fn)("Steam started (without SLSteam).");
            StartStatus::Success
        }
        Err(SpawnError::NotFound) => {
            (ctx.print_fn)("steam command not found in PATH.");
            StartStatus::Failed
        }
        Err(SpawnError::Other(err)) => {
            (ctx.print_fn)(&format!("Failed to start Steam: {err}"));
            StartStatus::Failed
        }
    }
}
