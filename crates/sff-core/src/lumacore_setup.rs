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

//! LumaCore setup helpers ported from `sff/lumacore/lumacore_setup.py`.
//! Process killing and settings storage are injected through closures.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::hashing::sha256_hex;
use crate::http::{HttpClient, HttpRequest};

/// GitHub latest-release API for LumaCore.
pub const LUMACORE_RELEASE_API: &str =
    "https://api.github.com/repos/drappula/LumaCore/releases/latest";
/// Installed DLL names.
pub const LC_DLLS: [&str; 3] = ["xinput1_4.dll", "LumaCore.dll", "LumaCorePayload.dll"];
/// Root marker written after GreenLuma cleanup.
pub const GL_MARKER: &str = ".steamidra_gl_cleaned";
/// Legacy marker directory.
pub const LEGACY_MARKER_DIR: &str = "lumacore";
/// Legacy marker file.
pub const LEGACY_MARKER_NAME: &str = ".gl_cleaned";
/// GreenLuma root files removed once.
pub const GL_ROOT_FILES: [&str; 9] = [
    "GreenLuma_2024_x64.dll",
    "GreenLuma_2024_x86.dll",
    "GreenLuma_2025_x64.dll",
    "GreenLuma_2025_x86.dll",
    "GreenLuma.dll",
    "GreenLumaSettings_2025.exe",
    "DLLInjector.exe",
    "DLLInjector.ini",
    "SteamKillInject.exe",
];
/// GreenLuma binaries under `bin/`.
pub const GL_BIN_FILES: [&str; 1] = ["x86launcher.exe"];
/// GreenLuma root directories removed once.
pub const GL_ROOT_DIRS: [&str; 2] = ["AppList", "GreenLuma2025_Files"];
/// LumaCore files removed during reset/deactivation.
pub const LC_RESET_FILES: [(&str, &str); 5] = [
    ("", "dwmapi.dll"),
    ("", "xinput1_4.dll"),
    ("", "LumaCore.dll"),
    ("", "LumaCorePayload.dll"),
    ("bin", "lcoverlay.dll"),
];
/// Raw pattern repository base URL.
pub const PATTERN_REPO_RAW: &str =
    "https://raw.githubusercontent.com/michelegoku3/MigoReleases/pattern";
/// Cooldown between remote version probes.
pub const LC_VERSION_CHECK_INTERVAL: f64 = 6.0 * 60.0 * 60.0;
/// Settings keys used by the version checker.
pub const KEY_INSTALLED_VERSION: &str = "lumacore_installed_version";
/// Latest known remote version setting key.
pub const KEY_LATEST_VERSION: &str = "lumacore_latest_version";
/// Last remote probe timestamp setting key.
pub const KEY_LAST_CHECK: &str = "lumacore_last_check";

fn progress(message: &str, callback: Option<&dyn Fn(&str)>) {
    if let Some(callback) = callback {
        callback(message);
    }
}

fn legacy_marker_path(steam_path: &Path) -> PathBuf {
    steam_path.join(LEGACY_MARKER_DIR).join(LEGACY_MARKER_NAME)
}

/// Canonical GreenLuma-cleanup marker at the Steam root.
pub fn gl_marker_path(steam_path: &Path) -> PathBuf {
    steam_path.join(GL_MARKER)
}

/// Migrates a legacy marker out of `<steam>/lumacore/`.
pub fn migrate_legacy_marker(steam_path: &Path, callback: Option<&dyn Fn(&str)>) -> bool {
    let legacy = legacy_marker_path(steam_path);
    if !legacy.is_file() {
        return false;
    }
    let new_marker = gl_marker_path(steam_path);
    if let Err(err) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&new_marker)
        .and_then(|_| fs::remove_file(&legacy))
    {
        progress(&format!("Could not migrate legacy marker: {err}"), callback);
        return false;
    }
    progress(
        "Migrated legacy GL-cleanup marker out of lumacore/.",
        callback,
    );
    let legacy_dir = legacy.parent().unwrap_or(steam_path);
    if legacy_dir.is_dir()
        && let Ok(mut entries) = fs::read_dir(legacy_dir)
        && entries.next().is_none()
        && fs::remove_dir(legacy_dir).is_ok()
    {
        progress("Removed empty legacy lumacore/ folder.", callback);
    }
    true
}

/// Removes GreenLuma files and folders from the Steam root.
pub fn run_gl_cleanup(steam_path: &Path, callback: Option<&dyn Fn(&str)>) {
    progress("Removing GreenLuma files...", callback);
    for name in GL_ROOT_FILES {
        let target = steam_path.join(name);
        if target.exists() {
            match fs::remove_file(&target) {
                Ok(()) => progress(&format!("Removed {name}"), callback),
                Err(err) => progress(&format!("Could not remove {name}: {err}"), callback),
            }
        }
    }
    let bin_dir = steam_path.join("bin");
    for name in GL_BIN_FILES {
        let target = bin_dir.join(name);
        if target.exists() {
            match fs::remove_file(&target) {
                Ok(()) => progress(&format!("Removed bin/{name}"), callback),
                Err(err) => progress(&format!("Could not remove bin/{name}: {err}"), callback),
            }
        }
    }
    for name in GL_ROOT_DIRS {
        let target = steam_path.join(name);
        if target.is_dir() {
            match fs::remove_dir_all(&target) {
                Ok(()) => progress(&format!("Removed folder {name}/"), callback),
                Err(err) => progress(&format!("Could not remove folder {name}/: {err}"), callback),
            }
        }
    }
}

/// Removes previously installed LumaCore DLLs before a clean install.
pub fn reset_lumacore_files(steam_path: &Path, callback: Option<&dyn Fn(&str)>) {
    for (subdir, name) in LC_RESET_FILES {
        let target = if subdir.is_empty() {
            steam_path.join(name)
        } else {
            steam_path.join(subdir).join(name)
        };
        let label = if subdir.is_empty() {
            name.to_string()
        } else {
            format!("{subdir}/{name}")
        };
        if target.exists() {
            match fs::remove_file(&target) {
                Ok(()) => progress(&format!("Removed old {label}"), callback),
                Err(err) => progress(&format!("Could not remove {label}: {err}"), callback),
            }
        }
    }
}

/// SHA-256 hex digest of a file.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path)?;
    Ok(sha256_hex(&bytes))
}

/// Joins GitFlic `blobLines` into a text body.
pub fn stitch_gitflic_body(value: &Value) -> String {
    let Some(lines) = value.get("blobLines").and_then(Value::as_array) else {
        return String::new();
    };
    let mut body: Vec<&str> = Vec::new();
    for item in lines {
        if let Some(obj) = item.as_object() {
            let line = obj.get("body").and_then(Value::as_str).unwrap_or("");
            body.push(line);
        }
    }
    body.join("\n")
}

/// Cheap sanity check for a downloaded pattern TOML body.
pub fn looks_like_pattern_toml(body: &str, subdir: &str) -> bool {
    let len = body.chars().count();
    if !(16..=1024 * 1024).contains(&len) {
        return false;
    }
    if subdir == "steamclientipc" {
        body.contains("interface_id") && body.contains("funcHash")
    } else {
        body.contains("rva") && body.contains("sig")
    }
}

/// Downloads one pattern TOML, returning `(body, reason)`.
pub fn download_pattern_body(
    http: &dyn HttpClient,
    subdir: &str,
    sha: &str,
    remote_dir: &str,
) -> (Option<String>, &'static str) {
    if remote_dir.is_empty() {
        return (None, "error");
    }
    let url = format!("{PATTERN_REPO_RAW}/{remote_dir}/{sha}.toml");
    let request = HttpRequest::get(url)
        .header("Cache-Control", "no-cache")
        .header("Accept", "text/plain,*/*")
        .timeout_ms(10_000);
    let Ok(response) = http.send(&request) else {
        return (None, "error");
    };
    if response.status == 404 {
        return (None, "absent");
    }
    if response.status == 200 {
        let text = String::from_utf8_lossy(&response.body).into_owned();
        if looks_like_pattern_toml(&text, subdir) {
            return (Some(text), "ok");
        }
    }
    (None, "error")
}

/// Atomically writes a cached pattern TOML.
pub fn write_pattern_cache(target: &Path, body: &str) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("pattern.toml");
    let tmp = target.with_file_name(format!("{file_name}.tmp"));
    fs::write(&tmp, body)?;
    if fs::rename(&tmp, target).is_err() {
        let _ = fs::remove_file(target);
        fs::rename(&tmp, target)?;
    }
    Ok(())
}

/// Best-effort cache fill for LumaCore pattern TOMLs.
pub fn prewarm_lumacore_patterns(
    steam_path: &Path,
    callback: Option<&dyn Fn(&str)>,
    http: &dyn HttpClient,
) -> (bool, usize, BTreeSet<String>) {
    let jobs = [
        (
            "steamclient",
            steam_path.join("steamclient64.dll"),
            "",
            "steamclient",
        ),
        ("steamui", steam_path.join("steamui.dll"), "", "steamui"),
        (
            "steamclient IPC",
            steam_path.join("steamclient64.dll"),
            "steamclientipc",
            "steamclientipc",
        ),
    ];
    let cache_root = steam_path.join("lumacore").join("pattern");
    let mut all_ready = true;
    let mut wrote = 0usize;
    let mut absent: BTreeSet<String> = BTreeSet::new();
    for (label, binary_path, subdir, remote_dir) in jobs {
        if !binary_path.is_file() {
            progress(
                &format!("Pattern cache skipped for {label}: Steam DLL not found."),
                callback,
            );
            all_ready = false;
            continue;
        }
        let sha = match sha256_file(&binary_path) {
            Ok(sha) => sha,
            Err(err) => {
                progress(
                    &format!("Pattern cache skipped for {label}: {err}"),
                    callback,
                );
                all_ready = false;
                continue;
            }
        };
        let target_dir = if subdir.is_empty() {
            cache_root.clone()
        } else {
            cache_root.join(subdir)
        };
        let target = target_dir.join(format!("{sha}.toml"));
        if target.is_file() && fs::metadata(&target).is_ok_and(|meta| meta.len() > 0) {
            progress(&format!("Pattern cache ready for {label}."), callback);
            continue;
        }
        let (body, reason) = download_pattern_body(http, subdir, &sha, remote_dir);
        let Some(body) = body else {
            if reason == "absent" {
                absent.insert(label.to_string());
            }
            progress(
                &format!("Pattern cache prewarm missed for {label}."),
                callback,
            );
            all_ready = false;
            continue;
        };
        match write_pattern_cache(&target, &body) {
            Ok(()) => {
                wrote += 1;
                progress(&format!("Pattern cache prewarmed for {label}."), callback);
            }
            Err(err) => {
                progress(
                    &format!("Pattern cache write failed for {label}: {err}"),
                    callback,
                );
                all_ready = false;
            }
        }
    }
    (all_ready, wrote, absent)
}

/// Startup pattern prewarm, no-op when LumaCore is not installed.
pub fn prewarm_pattern_cache_if_missing(
    steam_path: Option<&Path>,
    http: &dyn HttpClient,
) -> (bool, usize, BTreeSet<String>) {
    let Some(steam_path) = steam_path else {
        return (true, 0, BTreeSet::new());
    };
    if steam_path.as_os_str().is_empty() {
        return (true, 0, BTreeSet::new());
    }
    if !steam_path.join("LumaCore.dll").is_file() && !steam_path.join("xinput1_4.dll").is_file() {
        return (true, 0, BTreeSet::new());
    }
    prewarm_lumacore_patterns(steam_path, None, http)
}

fn asset_pair(asset: &Value) -> Option<(&str, &str)> {
    let name = asset.get("name").and_then(Value::as_str)?;
    let url = asset.get("browser_download_url").and_then(Value::as_str)?;
    Some((name, url))
}

/// Picks `(download_url, filename)` from release JSON for a variant.
pub fn fetch_release_asset(payload: &Value, variant: &str) -> Option<(String, String)> {
    let mut variant_lower = variant.trim().to_lowercase();
    if variant_lower != "release" && variant_lower != "debug" {
        variant_lower = "release".to_string();
    }
    let assets: Vec<&Value> = payload
        .get("assets")
        .and_then(Value::as_array)
        .map(|items| items.iter().collect())
        .unwrap_or_default();
    let primary_names = [
        format!("{variant_lower}.zip"),
        format!("{variant_lower}.rar"),
    ];
    for priority_name in &primary_names {
        for asset in &assets {
            let Some((name, url)) = asset_pair(asset) else {
                continue;
            };
            if name.to_lowercase() == *priority_name {
                return Some((url.to_string(), name.to_string()));
            }
        }
    }
    for asset in &assets {
        let Some((name, url)) = asset_pair(asset) else {
            continue;
        };
        let name_lower = name.to_lowercase();
        if name_lower.ends_with(".zip") && name_lower.starts_with(&variant_lower) {
            return Some((url.to_string(), name.to_string()));
        }
    }
    for asset in &assets {
        let Some((name, url)) = asset_pair(asset) else {
            continue;
        };
        let name_lower = name.to_lowercase();
        if name_lower.ends_with(".zip") && !name_lower.contains("source code") {
            return Some((url.to_string(), name.to_string()));
        }
    }
    None
}

/// Finds an archive member matching `dll` case-insensitively.
pub fn dll_name_match(names: &[String], dll: &str) -> Option<String> {
    let dll_lower = dll.to_lowercase();
    names
        .iter()
        .find(|name| {
            let lower = name.to_lowercase();
            lower == dll_lower || lower.ends_with(&format!("/{dll_lower}"))
        })
        .cloned()
}

/// Extracts LumaCore DLLs from ZIP bytes into the Steam folder.
pub fn extract_dlls_from_zip_bytes(data: &[u8], steam_path: &Path, log: &dyn Fn(&str)) -> bool {
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(data)) else {
        return false;
    };
    let names: Vec<String> = archive
        .file_names()
        .filter_map(|name| name.ok().map(|name| name.into_owned()))
        .collect();
    for dll in LC_DLLS {
        let Some(member) = dll_name_match(&names, dll) else {
            log(&format!("DLL not found in ZIP: {dll}"));
            return false;
        };
        let Ok(mut file) = archive.by_name(&member) else {
            log(&format!("DLL not found in ZIP: {dll}"));
            return false;
        };
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_err() {
            log(&format!("DLL not found in ZIP: {dll}"));
            return false;
        }
        if let Err(err) = fs::write(steam_path.join(dll), bytes) {
            log(&format!(
                "Permission denied writing {dll} \u{2014} Steam may be running. Close Steam completely and try again. ({err})"
            ));
            return false;
        }
        log(&format!("Installed {dll}"));
    }
    true
}

/// Normalises a LumaCore release tag or name to `V<n>`.
pub fn normalise_lc_version(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let mut token = raw.trim().to_string();
    let lower = token.to_lowercase();
    if lower.starts_with("lumacore") {
        token = token[8..].trim().to_string();
    }
    if token.starts_with('v') || token.starts_with('V') {
        token = format!("V{}", &token[1..]);
    }
    token
}

fn parse_version_parts(version: &str) -> Option<Vec<u64>> {
    let body = version.strip_prefix('V').unwrap_or(version);
    if body.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for part in body.split('.') {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        parts.push(part.parse::<u64>().ok()?);
    }
    Some(parts)
}

/// Numeric parts of a LumaCore version (empty when unrecognised).
pub fn lc_version_parts(raw: &str) -> Vec<u64> {
    let version = normalise_lc_version(raw);
    if version.is_empty() {
        return Vec::new();
    }
    parse_version_parts(&version).unwrap_or_default()
}

/// Fetches and normalises the latest GitHub release tag.
pub fn fetch_latest_release_tag(http: &dyn HttpClient) -> Option<String> {
    let request = HttpRequest::get(LUMACORE_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .timeout_ms(10_000);
    let response = http.send(&request).ok()?;
    if response.status != 200 {
        return None;
    }
    let payload: Value = serde_json::from_slice(&response.body).ok()?;
    let raw = payload
        .get("tag_name")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .or_else(|| payload.get("name").and_then(Value::as_str))
        .unwrap_or("");
    let normalised = normalise_lc_version(raw);
    if normalised.is_empty() {
        None
    } else {
        Some(normalised)
    }
}

/// Version label currently installed on disk.
pub fn get_installed_lumacore_version(steam_path: &Path, saved_version: Option<&str>) -> String {
    for dll in LC_DLLS {
        if !steam_path.join(dll).is_file() {
            return String::new();
        }
    }
    if let Some(saved) = saved_version
        && !saved.is_empty()
    {
        return normalise_lc_version(saved);
    }
    let status_path = steam_path.join("lumacore").join("status.json");
    let Ok(text) = fs::read_to_string(status_path) else {
        return String::new();
    };
    let Ok(payload) = serde_json::from_str::<Value>(&text) else {
        return String::new();
    };
    let version = payload
        .get("lumacore_version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if version.is_empty() {
        String::new()
    } else {
        normalise_lc_version(&version)
    }
}

/// Persists the installed version through an injected settings setter.
pub fn remember_installed_lumacore_version(version: &str, set_setting: &dyn Fn(&str)) {
    set_setting(&normalise_lc_version(version));
}

/// Result of a LumaCore update check.
#[derive(Debug, Clone, PartialEq)]
pub struct LumacoreUpdate {
    /// Installed version.
    pub installed: String,
    /// Latest known version.
    pub latest: String,
    /// True when the latest version is newer.
    pub update_available: bool,
    /// Probe timestamp.
    pub checked_at: f64,
    /// `remote` or `cache`.
    pub source: &'static str,
}

/// Compares installed and latest LumaCore versions with a 6-hour cache.
pub fn check_for_lumacore_update(
    steam_path: &Path,
    force: bool,
    now: f64,
    get_setting: &dyn Fn(&str) -> String,
    set_setting: &dyn Fn(&str, &str),
    fetch_tag: &dyn Fn() -> Option<String>,
) -> LumacoreUpdate {
    let saved_installed = get_setting(KEY_INSTALLED_VERSION);
    let installed = get_installed_lumacore_version(steam_path, Some(&saved_installed));
    let cached_latest = normalise_lc_version(&get_setting(KEY_LATEST_VERSION));
    let last_check = get_setting(KEY_LAST_CHECK).parse::<f64>().unwrap_or(0.0);
    let use_cache =
        !force && !cached_latest.is_empty() && now - last_check < LC_VERSION_CHECK_INTERVAL;
    let (latest, checked_at, source) = if use_cache {
        (cached_latest, last_check, "cache")
    } else {
        match fetch_tag() {
            Some(fetched) => {
                let latest = normalise_lc_version(&fetched);
                set_setting(KEY_LATEST_VERSION, &latest);
                set_setting(KEY_LAST_CHECK, &now.to_string());
                (latest, now, "remote")
            }
            None => (cached_latest, last_check, "cache"),
        }
    };
    let installed_parts = lc_version_parts(&installed);
    let latest_parts = lc_version_parts(&latest);
    let width = installed_parts.len().max(latest_parts.len());
    let mut lhs = installed_parts.clone();
    lhs.resize(width, 0);
    let mut rhs = latest_parts.clone();
    rhs.resize(width, 0);
    let update_available = !installed_parts.is_empty() && !latest_parts.is_empty() && lhs < rhs;
    LumacoreUpdate {
        installed,
        latest,
        update_available,
        checked_at,
        source,
    }
}

/// Injected Steam-process closer.
pub type CloseSteamFn<'a> = dyn Fn(&dyn Fn(&str)) + 'a;

/// Injected Steam-process closer that can fail when Steam refuses to exit.
pub type InstallCloseSteamFn<'a> = dyn Fn(&dyn Fn(&str)) -> Result<(), String> + 'a;

fn fetch_release_payload(http: &dyn HttpClient) -> Option<Value> {
    let request = HttpRequest::get(LUMACORE_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .header("Cache-Control", "no-cache")
        .timeout_ms(10_000);
    let response = http.send(&request).ok()?;
    if response.status != 200 {
        return None;
    }
    response.json()
}

/// Downloads and installs the latest LumaCore release from GitHub.
///
/// Closes Steam through `close_steam`, runs the one-time GreenLuma cleanup,
/// removes old LumaCore DLLs, extracts the release ZIP and records the
/// installed version through `set_setting`.
pub fn install_lumacore_with(
    steam_path: &Path,
    variant: &str,
    http: &dyn HttpClient,
    close_steam: &InstallCloseSteamFn<'_>,
    log: &dyn Fn(&str),
    set_setting: &dyn Fn(&str, &str),
) -> (bool, String) {
    if !steam_path.is_dir() {
        let msg = format!("Steam path not found: {}", steam_path.display());
        progress(&msg, Some(log));
        return (false, msg);
    }
    if let Err(message) = close_steam(log) {
        progress(&message, Some(log));
        return (false, message);
    }
    migrate_legacy_marker(steam_path, Some(log));
    let marker = gl_marker_path(steam_path);
    if !marker.exists() {
        run_gl_cleanup(steam_path, Some(log));
        let _ = fs::write(&marker, b"");
    } else {
        progress("GreenLuma already cleaned up, skipping.", Some(log));
    }
    reset_lumacore_files(steam_path, Some(log));

    let Some(payload) = fetch_release_payload(http) else {
        let msg = "Could not reach GitHub releases. Check your internet connection.".to_string();
        progress(&msg, Some(log));
        return (false, msg);
    };
    let Some((url, filename)) = fetch_release_asset(&payload, variant) else {
        let msg = "Could not reach GitHub releases. Check your internet connection.".to_string();
        progress(&msg, Some(log));
        return (false, msg);
    };
    progress(&format!("Downloading {filename}..."), Some(log));
    let request = HttpRequest::get(&url).timeout_ms(120_000);
    let response = match http.send(&request) {
        Ok(response) if response.is_success() => response,
        Ok(response) => {
            let msg = format!("Download failed: HTTP {}", response.status);
            progress(&msg, Some(log));
            return (false, msg);
        }
        Err(err) => {
            let msg = format!("Download failed: {err}");
            progress(&msg, Some(log));
            return (false, msg);
        }
    };
    progress("Extracting DLLs...", Some(log));
    if !filename.to_lowercase().ends_with(".zip")
        || !extract_dlls_from_zip_bytes(&response.body, steam_path, log)
    {
        let msg = "Failed to extract DLLs from the release archive.".to_string();
        progress(&msg, Some(log));
        return (false, msg);
    }
    for dll in LC_DLLS {
        if !steam_path.join(dll).is_file() {
            let msg = format!("DLL missing after install: {dll}");
            progress(&msg, Some(log));
            return (false, msg);
        }
    }
    progress("Checking LumaCore pattern cache...", Some(log));
    let _ = prewarm_lumacore_patterns(steam_path, Some(log), http);
    let tag = payload
        .get("tag_name")
        .or_else(|| payload.get("name"))
        .and_then(Value::as_str)
        .map(normalise_lc_version)
        .unwrap_or_default();
    if !tag.is_empty() {
        set_setting(KEY_INSTALLED_VERSION, &tag);
        set_setting(KEY_LATEST_VERSION, &tag);
    }
    let msg = "LumaCore installed.".to_string();
    progress(&msg, Some(log));
    (true, msg)
}

/// Deactivates LumaCore using injected Steam-close and settings hooks.
pub fn deactivate_lumacore_with(
    steam_path: &Path,
    close_steam: &CloseSteamFn<'_>,
    clear_setting: &dyn Fn(),
    log: &dyn Fn(&str),
) -> (bool, String) {
    progress("Closing Steam...", Some(log));
    close_steam(log);
    let mut removed = 0usize;
    let mut failures: Vec<String> = Vec::new();
    for (subdir, name) in LC_RESET_FILES {
        let target = if subdir.is_empty() {
            steam_path.join(name)
        } else {
            steam_path.join(subdir).join(name)
        };
        if !target.exists() {
            continue;
        }
        let label = if subdir.is_empty() {
            name.to_string()
        } else {
            format!("{subdir}/{name}")
        };
        match fs::remove_file(&target) {
            Ok(()) => {
                removed += 1;
                progress(&format!("Removed {label}"), Some(log));
            }
            Err(err) => failures.push(format!("{label} ({err})")),
        }
    }
    clear_setting();
    if !failures.is_empty() {
        let msg = format!(
            "Removed {removed} file(s); could not remove: {}. Close Steam fully and try again, or delete the files manually.",
            failures.join(", ")
        );
        progress(&msg, Some(log));
        return (false, msg);
    }
    if removed == 0 {
        let msg = "LumaCore was not installed in this Steam folder; nothing to remove.".to_string();
        progress(&msg, Some(log));
        return (true, msg);
    }
    let msg = format!("LumaCore deactivated. Removed {removed} file(s).");
    progress(&msg, Some(log));
    (true, msg)
}
