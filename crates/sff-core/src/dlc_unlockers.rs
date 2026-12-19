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

//! Shared DLC unlocker helpers.
//!
//! Port of `sff/dlc_unlockers/validation.py` and `steam_dll_utils.py`:
//! directory/write/space/DLL validation, app and DLC id validation, Windows
//! file-in-use probing, and Steam API DLL discovery/architecture detection.
//! Validation functions return `Result<(), String>` with the predecessor's
//! message strings instead of `(bool, message)` tuples; directory walks are
//! sorted so results are deterministic.

use std::path::{Path, PathBuf};

/// 32-bit Steam API DLL name.
pub const DLL_32_NAME: &str = "steam_api.dll";
/// 64-bit Steam API DLL name.
pub const DLL_64_NAME: &str = "steam_api64.dll";

/// One discovered Steam API DLL location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamApiLocation {
    /// Directory containing the DLL.
    pub directory: PathBuf,
    /// DLL file name (`steam_api.dll` or `steam_api64.dll`).
    pub dll_name: String,
    /// `"32"` or `"64"`.
    pub arch: &'static str,
}

/// Validates that a game directory exists, is a directory and is readable.
pub fn validate_game_directory(game_dir: &Path) -> Result<(), String> {
    if !game_dir.exists() {
        return Err(format!(
            "Game directory does not exist: {}",
            game_dir.display()
        ));
    }
    if !game_dir.is_dir() {
        return Err(format!("Path is not a directory: {}", game_dir.display()));
    }
    if std::fs::read_dir(game_dir).is_err() {
        return Err(format!("Directory is not readable: {}", game_dir.display()));
    }
    Ok(())
}

/// Validates that a test file can be created and removed in `directory`.
pub fn validate_write_permissions(directory: &Path) -> Result<(), String> {
    if !directory.exists() {
        return Err(format!("Directory does not exist: {}", directory.display()));
    }
    let test_file = directory.join(".sff_write_test");
    match std::fs::write(&test_file, "test") {
        Ok(()) => {
            let _ = std::fs::remove_file(&test_file);
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => Err(format!(
            "No write permission for directory: {}",
            directory.display()
        )),
        Err(err) => Err(format!("Cannot write to directory: {err}")),
    }
}

/// Fails when free space at `directory` is below `required_bytes`; assumes OK
/// when the free space cannot be determined.
pub fn check_disk_space(directory: &Path, required_bytes: u64) -> Result<(), String> {
    let Some(free) = available_space(directory) else {
        return Ok(());
    };
    if free < required_bytes {
        return Err(format!(
            "Insufficient disk space: {:.1}MB free, {:.1}MB required",
            free as f64 / 1024.0 / 1024.0,
            required_bytes as f64 / 1024.0 / 1024.0
        ));
    }
    Ok(())
}

fn available_space(directory: &Path) -> Option<u64> {
    use sysinfo::Disks;

    let Ok(disks) = Disks::new_with_refreshed_list() else {
        return None;
    };
    let Ok(target) = crate::library::resolve_path(directory) else {
        return None;
    };
    let mut best: Option<(usize, u64)> = None;
    for disk in disks.iter() {
        let mount = disk.mount_point();
        if target.starts_with(mount) {
            let length = mount.as_os_str().len();
            if best.is_none_or(|(best_length, _)| length > best_length) {
                best = Some((length, disk.available_space()));
            }
        }
    }
    best.map(|(_, free)| free)
}

/// Validates that `dll_path` exists, is a file and can be opened.
pub fn validate_dll_file(dll_path: &Path) -> Result<(), String> {
    if !dll_path.exists() {
        return Err(format!("DLL file does not exist: {}", dll_path.display()));
    }
    if !dll_path.is_file() {
        return Err(format!("Path is not a file: {}", dll_path.display()));
    }
    match std::fs::File::open(dll_path) {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => Err(format!(
            "No read permission for DLL: {}",
            dll_path.display()
        )),
        Err(err) => Err(format!("Cannot read DLL file: {err}")),
    }
}

/// Validates an app id (`1..=i32::MAX`).
pub fn validate_app_id(app_id: i64) -> Result<(), String> {
    if app_id <= 0 {
        return Err(format!("Invalid App ID: {app_id} (must be positive)"));
    }
    if app_id > 2_147_483_647 {
        return Err(format!("App ID too large: {app_id}"));
    }
    Ok(())
}

/// Validates a list of DLC ids (`1..=i32::MAX` each).
pub fn validate_dlc_ids(dlc_ids: &[i64]) -> Result<(), String> {
    for dlc_id in dlc_ids {
        if *dlc_id <= 0 {
            return Err(format!("Invalid DLC ID: {dlc_id} (must be positive)"));
        }
        if *dlc_id > 2_147_483_647 {
            return Err(format!("DLC ID too large: {dlc_id}"));
        }
    }
    Ok(())
}

/// `Err` when the file is locked by another process (Windows only; always
/// `Ok` elsewhere or when the file does not exist).
#[cfg(windows)]
pub fn check_file_in_use(file_path: &Path) -> Result<(), String> {
    if !file_path.exists() {
        return Ok(());
    }
    match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(file_path)
    {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => Err(format!(
            "File is locked (may be in use): {}",
            file_path.display()
        )),
        Err(_) => Ok(()),
    }
}

/// `Err` when the file is locked by another process (Windows only; always
/// `Ok` elsewhere or when the file does not exist).
#[cfg(not(windows))]
pub fn check_file_in_use(_file_path: &Path) -> Result<(), String> {
    Ok(())
}

/// Finds `dll_name` at the game root or anywhere below, optionally excluding
/// backup copies whose stem ends with `_o`.
pub fn find_steam_api_dll(
    game_dir: &Path,
    dll_name: &str,
    exclude_backup: bool,
) -> Option<PathBuf> {
    let direct = game_dir.join(dll_name);
    if direct.exists() && (!exclude_backup || !is_backup(&direct, "_o")) {
        return Some(direct);
    }
    let mut found = Vec::new();
    walk_files(game_dir, dll_name, &mut found);
    found
        .into_iter()
        .find(|path| !exclude_backup || !is_backup(path, "_o"))
}

/// Detects `"64"` or `"32"` from Steam API DLLs, checking originals before
/// backups (`steam_api64<backup_suffix>.dll`).
pub fn detect_steam_architecture(game_dir: &Path, backup_suffix: &str) -> Option<&'static str> {
    if game_dir.join(DLL_64_NAME).exists() {
        return Some("64");
    }
    if game_dir.join(DLL_32_NAME).exists() {
        return Some("32");
    }
    if game_dir
        .join(format!("steam_api64{backup_suffix}.dll"))
        .exists()
    {
        return Some("64");
    }
    if game_dir
        .join(format!("steam_api{backup_suffix}.dll"))
        .exists()
    {
        return Some("32");
    }
    let mut found64 = Vec::new();
    walk_files(game_dir, DLL_64_NAME, &mut found64);
    if found64.iter().any(|path| !is_backup(path, backup_suffix)) {
        return Some("64");
    }
    let mut found32 = Vec::new();
    walk_files(game_dir, DLL_32_NAME, &mut found32);
    if found32.iter().any(|path| !is_backup(path, backup_suffix)) {
        return Some("32");
    }
    None
}

/// Finds every Steam API DLL below `game_dir`, excluding backups, sorted root
/// first then by path.
pub fn find_all_steam_api_locations(game_dir: &Path, backup_suffix: &str) -> Vec<SteamApiLocation> {
    let mut seen: Vec<(PathBuf, String)> = Vec::new();
    let mut locations: Vec<SteamApiLocation> = Vec::new();
    for (dll_name, arch) in [(DLL_32_NAME, "32"), (DLL_64_NAME, "64")] {
        let mut found = Vec::new();
        walk_files(game_dir, dll_name, &mut found);
        for path in found {
            if is_backup(&path, backup_suffix) {
                continue;
            }
            let Some(parent) = path.parent() else {
                continue;
            };
            let key = (parent.to_path_buf(), dll_name.to_string());
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            locations.push(SteamApiLocation {
                directory: parent.to_path_buf(),
                dll_name: dll_name.to_string(),
                arch,
            });
        }
    }
    locations.sort_by(|left, right| {
        let depth = |location: &SteamApiLocation| {
            location
                .directory
                .strip_prefix(game_dir)
                .map(|relative| relative.components().count())
                .unwrap_or(999)
        };
        depth(left)
            .cmp(&depth(right))
            .then_with(|| left.directory.cmp(&right.directory))
    });
    locations
}

fn is_backup(path: &Path, suffix: &str) -> bool {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem.ends_with(suffix))
}

fn walk_files(root: &Path, file_name: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk_files(&path, file_name, out);
        } else if path.file_name().and_then(|name| name.to_str()) == Some(file_name) {
            out.push(path);
        }
    }
}

/// DLC unlocker families.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlockerType {
    /// GreenLuma (not handled by the file-based unlockers).
    GreenLuma,
    /// SmokeAPI Steam API wrapper.
    SmokeApi,
    /// CreamAPI Steam API wrapper.
    CreamApi,
    /// Uplay R1 loader replacement.
    UplayR1,
    /// Uplay R2 loader replacement.
    UplayR2,
}

impl UnlockerType {
    /// Predecessor enum value string.
    pub fn as_str(self) -> &'static str {
        match self {
            UnlockerType::GreenLuma => "greenluma",
            UnlockerType::SmokeApi => "smokeapi",
            UnlockerType::CreamApi => "creamapi",
            UnlockerType::UplayR1 => "uplay_r1",
            UnlockerType::UplayR2 => "uplay_r2",
        }
    }

    /// Parses the predecessor enum value string.
    pub fn parse(value: &str) -> Option<UnlockerType> {
        match value {
            "greenluma" => Some(UnlockerType::GreenLuma),
            "smokeapi" => Some(UnlockerType::SmokeApi),
            "creamapi" => Some(UnlockerType::CreamApi),
            "uplay_r1" => Some(UnlockerType::UplayR1),
            "uplay_r2" => Some(UnlockerType::UplayR2),
            _ => None,
        }
    }

    /// Platforms this unlocker can be installed for.
    pub fn supported_platforms(self) -> &'static [Platform] {
        match self {
            UnlockerType::GreenLuma | UnlockerType::SmokeApi | UnlockerType::CreamApi => {
                &[Platform::Steam]
            }
            UnlockerType::UplayR1 | UnlockerType::UplayR2 => &[Platform::Ubisoft],
        }
    }
}

/// Game store platforms the unlocker layer knows about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Steam.
    Steam,
    /// Ubisoft Connect.
    Ubisoft,
}

impl Platform {
    /// Predecessor enum value string.
    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Steam => "steam",
            Platform::Ubisoft => "ubisoft",
        }
    }
}

/// CreamAPI config file name.
pub const CREAMAPI_CONFIG_FILENAME: &str = "cream_api.ini";
/// SmokeAPI config file name.
pub const SMOKEAPI_CONFIG_FILENAME: &str = "SmokeAPI.config.json";
/// SmokeAPI 32-bit release DLL name.
pub const SMOKEAPI_32_DLL: &str = "smoke_api32.dll";
/// SmokeAPI 64-bit release DLL name.
pub const SMOKEAPI_64_DLL: &str = "smoke_api64.dll";
/// Settings key holding the active unlocker per app id.
pub const ACTIVE_UNLOCKER_SETTING: &str = "active_unlocker_per_game";

fn backup_dll_name(dll_name: &str) -> String {
    format!(
        "{}_o.dll",
        dll_name.strip_suffix(".dll").unwrap_or(dll_name)
    )
}

/// Renders the CreamAPI INI config for `app_id` and `dlc_ids`.
pub fn creamapi_generate_ini(dlc_ids: &[i64], app_id: i64) -> String {
    let mut lines = vec![
        format!("; CreamAPI Configuration for App ID {app_id}"),
        String::new(),
        "[steam]".to_string(),
        format!("appid = {app_id}"),
        "unlockall = false".to_string(),
        format!("orgapi = {}", backup_dll_name(DLL_32_NAME)),
        format!("orgapi64 = {}", backup_dll_name(DLL_64_NAME)),
        "extraprotection = false".to_string(),
        "forceoffline = false".to_string(),
        String::new(),
        "[steam_misc]".to_string(),
        "disableuserinterface = false".to_string(),
        String::new(),
        "[dlc]".to_string(),
    ];
    for dlc_id in dlc_ids {
        lines.push(format!("{dlc_id} = DLC_{dlc_id}"));
    }
    lines.join("\n")
}

/// True when a CreamAPI config or steam_api backup exists anywhere below
/// `game_dir`.
pub fn creamapi_is_installed(game_dir: &Path) -> bool {
    if game_dir.join(CREAMAPI_CONFIG_FILENAME).exists() {
        return true;
    }
    let mut files = Vec::new();
    walk_all_files(game_dir, &mut files);
    if files.iter().any(|path| {
        path.file_name().and_then(|name| name.to_str()) == Some(CREAMAPI_CONFIG_FILENAME)
    }) {
        return true;
    }
    find_steam_api_dll(game_dir, &format!("{DLL_32_NAME}_o.dll"), false).is_some()
        || find_steam_api_dll(game_dir, &format!("{DLL_64_NAME}_o.dll"), false).is_some()
}

/// Installs CreamAPI into `game_dir`, taking the replacement DLL from
/// `dll_provider(arch)`.
pub fn creamapi_install(
    game_dir: &Path,
    dlc_ids: &[i64],
    app_id: i64,
    dll_provider: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<(), String> {
    validate_game_directory(game_dir)?;
    validate_app_id(app_id)?;
    validate_dlc_ids(dlc_ids)?;
    validate_write_permissions(game_dir)?;
    check_disk_space(game_dir, 10 * 1024 * 1024)?;
    let arch = detect_steam_architecture(game_dir, "_o").ok_or_else(|| {
        format!(
            "Could not detect game architecture in {}",
            game_dir.display()
        )
    })?;
    let dll_name = if arch == "64" {
        DLL_64_NAME
    } else {
        DLL_32_NAME
    };
    let steam_api_path = find_steam_api_dll(game_dir, dll_name, true)
        .ok_or_else(|| format!("Could not find {dll_name} in {}", game_dir.display()))?;
    let target_dir = steam_api_path
        .parent()
        .ok_or_else(|| format!("Could not find {dll_name} in {}", game_dir.display()))?;
    let backup_path = target_dir.join(backup_dll_name(dll_name));
    if !backup_path.exists() {
        std::fs::copy(&steam_api_path, &backup_path).map_err(|err| err.to_string())?;
    }
    let creamapi_dll = dll_provider(arch)
        .filter(|path| path.exists())
        .ok_or_else(|| format!("Could not find CreamAPI DLL for architecture {arch}"))?;
    std::fs::copy(&creamapi_dll, &steam_api_path).map_err(|err| err.to_string())?;
    std::fs::write(
        target_dir.join(CREAMAPI_CONFIG_FILENAME),
        creamapi_generate_ini(dlc_ids, app_id),
    )
    .map_err(|err| err.to_string())?;
    Ok(())
}

/// Restores CreamAPI backups and removes the config.
pub fn creamapi_uninstall(game_dir: &Path) -> Result<(), String> {
    let mut found_api = false;
    let mut config_removed = false;
    for dll_name in [DLL_32_NAME, DLL_64_NAME] {
        let Some(steam_api) = find_steam_api_dll(game_dir, dll_name, true) else {
            continue;
        };
        found_api = true;
        let Some(target_dir) = steam_api.parent() else {
            continue;
        };
        let backup_path = target_dir.join(backup_dll_name(dll_name));
        if backup_path.exists() {
            if steam_api.exists() {
                std::fs::remove_file(&steam_api).map_err(|err| err.to_string())?;
            }
            std::fs::rename(&backup_path, &steam_api).map_err(|err| err.to_string())?;
        }
        let config_path = target_dir.join(CREAMAPI_CONFIG_FILENAME);
        if config_path.exists() {
            std::fs::remove_file(&config_path).map_err(|err| err.to_string())?;
            config_removed = true;
        }
    }
    if !found_api && !config_removed {
        let root_config = game_dir.join(CREAMAPI_CONFIG_FILENAME);
        if root_config.exists() {
            std::fs::remove_file(&root_config).map_err(|err| err.to_string())?;
        } else {
            let mut files = Vec::new();
            walk_all_files(game_dir, &mut files);
            if let Some(found) = files.into_iter().find(|path| {
                path.file_name().and_then(|name| name.to_str()) == Some(CREAMAPI_CONFIG_FILENAME)
            }) {
                std::fs::remove_file(&found).map_err(|err| err.to_string())?;
            }
        }
    }
    Ok(())
}

/// Renders the SmokeAPI JSON config with the predecessor's exact layout.
pub fn smokeapi_config_json(dlc_ids: &[i64]) -> String {
    let mut out = String::from(
        "{\n  \"$version\": 4,\n  \"logging\": false,\n  \"log_steam_http\": false,\n  \
         \"default_app_status\": \"unlocked\",\n  \"override_app_status\": {},\n  \
         \"override_dlc_status\": {},\n  \"auto_inject_inventory\": true,\n  \
         \"extra_inventory_items\": [],\n",
    );
    if dlc_ids.is_empty() {
        out.push_str("  \"extra_dlcs\": {}\n}");
        return out;
    }
    out.push_str("  \"extra_dlcs\": {\n");
    for (index, dlc_id) in dlc_ids.iter().enumerate() {
        out.push_str(&format!("    \"{dlc_id}\": {{}}"));
        if index + 1 < dlc_ids.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("  }\n}");
    out
}

fn is_steam_api_backup_name(name: &str) -> bool {
    name.ends_with("_o.dll") && (name.starts_with("steam_api64") || name.starts_with("steam_api"))
}

/// True when a steam_api backup DLL exists anywhere below `game_dir`.
pub fn smokeapi_is_installed(game_dir: &Path) -> bool {
    let mut files = Vec::new();
    walk_all_files(game_dir, &mut files);
    files.iter().any(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_steam_api_backup_name)
    })
}

/// Installs SmokeAPI into every Steam API DLL location below `game_dir`.
///
/// When `smokeapi_dir` is `None` the release DLLs are expected next to each
/// `steam_api` DLL in the game directory.
pub fn smokeapi_install(
    game_dir: &Path,
    dlc_ids: &[i64],
    app_id: i64,
    smokeapi_dir: Option<&Path>,
) -> Result<(), String> {
    validate_game_directory(game_dir)?;
    validate_app_id(app_id)?;
    validate_dlc_ids(dlc_ids)?;
    validate_write_permissions(game_dir)?;
    check_disk_space(game_dir, 10 * 1024 * 1024)?;
    if !smokeapi_detect_proxy_mode(game_dir).is_empty() {
        smokeapi_uninstall(game_dir)?;
    }
    let locations = find_all_steam_api_locations(game_dir, "_o");
    if locations.is_empty() {
        return Err(format!(
            "Could not find any steam_api DLL files in {}",
            game_dir.display()
        ));
    }
    let config = smokeapi_config_json(dlc_ids);
    let mut failures: Vec<String> = Vec::new();
    for location in &locations {
        let release_name = if location.arch == "32" {
            SMOKEAPI_32_DLL
        } else {
            SMOKEAPI_64_DLL
        };
        let source = match smokeapi_dir {
            Some(dir) => {
                let creaminstaller = dir.join(&location.dll_name);
                if creaminstaller.exists() {
                    creaminstaller
                } else {
                    let github = dir.join(release_name);
                    if github.exists() {
                        github
                    } else {
                        failures.push(format!(
                            "SmokeAPI DLL not found in {}: looked for {} and {release_name}",
                            dir.display(),
                            location.dll_name
                        ));
                        continue;
                    }
                }
            }
            None => {
                let local = location.directory.join(release_name);
                if local.exists() {
                    local
                } else {
                    failures.push(format!("SmokeAPI DLL not found: {}", local.display()));
                    continue;
                }
            }
        };
        if let Err(message) = smokeapi_install_to_location(location, &source, &config) {
            failures.push(message);
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Failed to install to {} location(s): {}",
            failures.len(),
            failures[0]
        ))
    }
}

fn smokeapi_install_to_location(
    location: &SteamApiLocation,
    source: &Path,
    config: &str,
) -> Result<(), String> {
    let original = location.directory.join(&location.dll_name);
    let backup = location.directory.join(backup_dll_name(&location.dll_name));
    let creamapi_config = location.directory.join(CREAMAPI_CONFIG_FILENAME);
    if creamapi_config.exists() {
        std::fs::remove_file(&creamapi_config).map_err(|err| err.to_string())?;
    }
    if !backup.exists() {
        if original.exists() {
            std::fs::copy(&original, &backup).map_err(|err| err.to_string())?;
        } else {
            return Err(format!(
                "Original DLL not found at {}: {}",
                location.directory.display(),
                original.display()
            ));
        }
    }
    std::fs::copy(source, &original).map_err(|err| err.to_string())?;
    std::fs::write(location.directory.join(SMOKEAPI_CONFIG_FILENAME), config)
        .map_err(|err| err.to_string())?;
    Ok(())
}

/// Restores every SmokeAPI backup and removes configs and release DLLs.
pub fn smokeapi_uninstall(game_dir: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    walk_all_files(game_dir, &mut files);
    let mut locations: Vec<SteamApiLocation> = Vec::new();
    for path in &files {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.ends_with("_o.dll") {
            continue;
        }
        let (dll_name, arch) = if name.starts_with("steam_api64") {
            (DLL_64_NAME, "64")
        } else if name.starts_with("steam_api") {
            (DLL_32_NAME, "32")
        } else {
            continue;
        };
        let Some(directory) = path.parent() else {
            continue;
        };
        locations.push(SteamApiLocation {
            directory: directory.to_path_buf(),
            dll_name: dll_name.to_string(),
            arch,
        });
    }
    if locations.is_empty() {
        let configs: Vec<PathBuf> = files
            .iter()
            .filter(|path| {
                path.file_name().and_then(|name| name.to_str()) == Some(SMOKEAPI_CONFIG_FILENAME)
            })
            .cloned()
            .collect();
        for path in configs {
            std::fs::remove_file(path).map_err(|err| err.to_string())?;
        }
        return Ok(());
    }
    let mut failures: Vec<String> = Vec::new();
    for location in &locations {
        if let Err(message) = smokeapi_uninstall_from_location(location) {
            failures.push(message);
        }
    }
    let mut remaining = Vec::new();
    walk_all_files(game_dir, &mut remaining);
    for path in remaining {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name == SMOKEAPI_32_DLL || name == SMOKEAPI_64_DLL {
            std::fs::remove_file(&path).map_err(|err| err.to_string())?;
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Failed to uninstall from {} location(s): {}",
            failures.len(),
            failures[0]
        ))
    }
}

fn smokeapi_uninstall_from_location(location: &SteamApiLocation) -> Result<(), String> {
    let original = location.directory.join(&location.dll_name);
    let backup = location.directory.join(backup_dll_name(&location.dll_name));
    if !backup.exists() {
        return Err(format!("No backup found: {}", backup.display()));
    }
    if original.exists() {
        std::fs::remove_file(&original).map_err(|err| err.to_string())?;
    }
    std::fs::copy(&backup, &original).map_err(|err| err.to_string())?;
    std::fs::remove_file(&backup).map_err(|err| err.to_string())?;
    let config = location.directory.join(SMOKEAPI_CONFIG_FILENAME);
    if config.exists() {
        std::fs::remove_file(&config).map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn koaloader_config_references_smokeapi(path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return true;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return true;
    };
    let Some(modules) = value.get("modules").and_then(|modules| modules.as_array()) else {
        return false;
    };
    modules.iter().any(|module| {
        module
            .get("path")
            .and_then(|path| path.as_str())
            .is_some_and(|path| path.to_lowercase().contains("smokeapi"))
    })
}

/// Finds Koaloader configs and proxy DLLs that indicate a proxy-mode install.
pub fn smokeapi_detect_proxy_mode(game_dir: &Path) -> Vec<PathBuf> {
    const KOALOADER_CONFIGS: [&str; 3] = [
        "koaloader_config.json",
        "Koaloader.config.json",
        "koaloader.json",
    ];
    const PROXY_DLLS: [&str; 4] = ["version.dll", "winmm.dll", "winhttp.dll", "dsound.dll"];
    let mut found: Vec<PathBuf> = Vec::new();
    for config_name in KOALOADER_CONFIGS {
        let config_path = game_dir.join(config_name);
        if config_path.exists()
            && koaloader_config_references_smokeapi(&config_path)
            && !found.contains(&config_path)
        {
            found.push(config_path);
        }
    }
    for dll_name in PROXY_DLLS {
        let dll_path = game_dir.join(dll_name);
        if dll_path.exists() && !found.contains(&dll_path) {
            found.push(dll_path);
        }
    }
    let mut files = Vec::new();
    walk_all_files(game_dir, &mut files);
    for config_name in KOALOADER_CONFIGS {
        for path in &files {
            if path.file_name().and_then(|name| name.to_str()) != Some(config_name) {
                continue;
            }
            if !found.contains(path) && koaloader_config_references_smokeapi(path) {
                found.push(path.clone());
            }
        }
    }
    for dll_name in PROXY_DLLS {
        for path in &files {
            if path.file_name().and_then(|name| name.to_str()) != Some(dll_name) {
                continue;
            }
            if !found.contains(path) {
                found.push(path.clone());
            }
        }
    }
    found
}

/// Detects the store platform from the DLLs present in `game_dir`, defaulting
/// to Steam.
pub fn detect_platform(game_dir: &Path) -> Platform {
    if game_dir.join(DLL_32_NAME).exists() || game_dir.join(DLL_64_NAME).exists() {
        return Platform::Steam;
    }
    if game_dir.join("uplay_r1_loader.dll").exists() || game_dir.join("upc_r2_loader.dll").exists()
    {
        return Platform::Ubisoft;
    }
    Platform::Steam
}

/// Unlockers supporting `platform`, in predecessor order.
pub fn compatible_unlockers(platform: Platform) -> Vec<UnlockerType> {
    [
        UnlockerType::SmokeApi,
        UnlockerType::CreamApi,
        UnlockerType::UplayR1,
        UnlockerType::UplayR2,
    ]
    .into_iter()
    .filter(|unlocker| unlocker.supported_platforms().contains(&platform))
    .collect()
}

/// Reads the unlocker remembered for `app_id`, or `None` when unset/invalid.
pub fn get_active_unlocker(
    settings: &crate::settings::SettingsStore,
    app_id: i64,
) -> Option<UnlockerType> {
    let value = settings.get(ACTIVE_UNLOCKER_SETTING).ok()??;
    let app_key = app_id.to_string();
    for (key, entry) in value.as_map()? {
        if key.as_str() == Some(app_key.as_str()) {
            return entry.as_str().and_then(UnlockerType::parse);
        }
    }
    None
}

/// Remembers `unlocker` as the active unlocker for `app_id`.
pub fn set_active_unlocker(
    settings: &crate::settings::SettingsStore,
    app_id: i64,
    unlocker: UnlockerType,
) -> Result<(), String> {
    let mut entries: Vec<(rmpv::Value, rmpv::Value)> = settings
        .get(ACTIVE_UNLOCKER_SETTING)
        .map_err(|err| err.to_string())?
        .and_then(|value| value.as_map().cloned())
        .unwrap_or_default();
    let app_key = app_id.to_string();
    entries.retain(|(key, _)| key.as_str() != Some(app_key.as_str()));
    entries.push((
        rmpv::Value::from(app_key),
        rmpv::Value::from(unlocker.as_str()),
    ));
    settings
        .set(ACTIVE_UNLOCKER_SETTING, rmpv::Value::Map(entries))
        .map_err(|err| err.to_string())
}

fn walk_all_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk_all_files(&path, out);
        } else {
            out.push(path);
        }
    }
}
