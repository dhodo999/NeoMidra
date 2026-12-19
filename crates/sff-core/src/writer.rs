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

//! ACF and `config.vdf` writing for Lua installs.
//!
//! Port of `sff/lua/writer.py` (`ACFWriter`, `ConfigVDFWriter`). Differences:
//! functions are platform-agnostic (the Windows LumaCore skip belongs to the
//! install flow), `write_acf` never prompts, the timestamp is injected through
//! [`AcfWriteOptions`], and `InstalledDepots` entries are sorted by depot id
//! instead of preserving caller order. The Windows chmod/hidden-attribute calls
//! are not ported; Unix read-only `0o444` locks are applied where the
//! predecessor applies them.

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::vdf::{Vdf, VdfError};

/// Manifest GID map keyed by depot id.
pub type ManifestMap = BTreeMap<String, String>;

/// Failure from an ACF/config write.
#[derive(Debug)]
pub enum WriteError {
    /// Filesystem error.
    Io(io::Error),
    /// VDF parse/write error.
    Vdf(VdfError),
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::Io(err) => write!(f, "i/o error: {err}"),
            WriteError::Vdf(err) => write!(f, "vdf error: {err}"),
        }
    }
}

impl std::error::Error for WriteError {}

impl From<io::Error> for WriteError {
    fn from(err: io::Error) -> WriteError {
        WriteError::Io(err)
    }
}

impl From<VdfError> for WriteError {
    fn from(err: VdfError) -> WriteError {
        WriteError::Vdf(err)
    }
}

/// Inputs for writing an `appmanifest_<appid>.acf`.
#[derive(Debug, Clone)]
pub struct AcfWriteOptions<'a> {
    /// Target app id (also the ACF file name).
    pub app_id: &'a str,
    /// Game name, used for the `name` field and the sanitized `installdir`.
    pub app_name: &'a str,
    /// Installed depot -> manifest GID map.
    pub manifest_map: &'a ManifestMap,
    /// Build id written to `buildid` and `TargetBuildID`.
    pub buildid: &'a str,
    /// Installed size in bytes.
    pub size_on_disk: u64,
    /// `LastUpdated` unix timestamp in seconds.
    pub now_secs: u64,
}

/// Drops pairs whose depot or manifest id is not all digits, trimming spaces.
pub fn normalise_manifest_map(map: &ManifestMap) -> ManifestMap {
    let mut clean = ManifestMap::new();
    for (depot_id, manifest_id) in map {
        let depot = depot_id.trim();
        let manifest = manifest_id.trim();
        if is_digits(depot) && is_digits(manifest) {
            clean.insert(depot.to_string(), manifest.to_string());
        }
    }
    clean
}

/// Sanitized `installdir` for an app name, falling back to the app id.
pub fn installdir_for(app_name: &str, app_id: &str) -> String {
    let options = sanitize_filename::Options {
        windows: false,
        truncate: true,
        replacement: "",
    };
    let cleaned = sanitize_filename::sanitize_with_options(app_name, options)
        .replace('\'', "")
        .trim()
        .to_string();
    if cleaned.is_empty() {
        app_id.to_string()
    } else {
        cleaned
    }
}

/// Writes `<steam_lib>/steamapps/appmanifest_<appid>.acf` with the base field
/// set (`UserConfig`/`MountedConfig` omitted, download byte counters equal to
/// `size_on_disk`). Returns the written path.
pub fn write_acf(steam_lib: &Path, opts: &AcfWriteOptions<'_>) -> Result<PathBuf, WriteError> {
    let map = normalise_manifest_map(opts.manifest_map);
    let app_state = build_app_state(opts, &map, false, false);
    let mut root = Vdf::default();
    root.set_block("AppState", app_state);
    let path = acf_path(steam_lib, opts.app_id);
    write_vdf(&path, &root)?;
    Ok(path)
}

/// Like [`write_acf`] but with the extra `UserConfig`/`MountedConfig` blocks,
/// zeroed download byte counters and an option to leave `InstalledDepots`
/// empty while still reporting the manifest count.
pub fn write_acf_direct(
    steam_lib: &Path,
    opts: &AcfWriteOptions<'_>,
    empty_depots: bool,
) -> Result<PathBuf, WriteError> {
    let map = normalise_manifest_map(opts.manifest_map);
    let app_state = build_app_state(opts, &map, true, empty_depots);
    let mut root = Vdf::default();
    root.set_block("AppState", app_state);
    let path = acf_path(steam_lib, opts.app_id);
    write_vdf(&path, &root)?;
    Ok(path)
}

/// Clears stale update/validation flags and the locked state bit in an ACF.
/// Returns whether anything changed (and the file was rewritten).
pub fn patch_acf_error_state(acf_file: &Path) -> Result<bool, WriteError> {
    let text = std::fs::read_to_string(acf_file)?;
    let mut doc = Vdf::parse(&text)?;
    let mut patched = false;
    {
        let app_state = doc.ensure_block("AppState");
        for key in [
            "UpdateResult",
            "FullValidateAfterNextUpdate",
            "ScheduledAutoUpdate",
            "BytesToDownload",
            "BytesDownloaded",
            "BytesToStage",
            "BytesStaged",
            "StagingSize",
        ] {
            if app_state.get_str(key) != Some("0") {
                app_state.set_str(key, "0");
                patched = true;
            }
        }
        if let Some(flags) = app_state
            .get_str("StateFlags")
            .and_then(|value| value.parse::<i64>().ok())
            && flags & 16 != 0
        {
            app_state.set_str("StateFlags", &(flags & !16).to_string());
            patched = true;
        }
    }
    if patched {
        write_vdf(acf_file, &doc)?;
    }
    Ok(patched)
}

/// Clears `NeedsDownload`/`NeedsUpdate` (and workshop item details) in an
/// `appworkshop_<appid>.acf` when nothing is installed. Returns whether it
/// patched the file.
pub fn patch_workshop_acf(steam_lib: &Path, app_id: &str) -> Result<bool, WriteError> {
    let path = steam_lib
        .join("steamapps")
        .join("workshop")
        .join(format!("appworkshop_{app_id}.acf"));
    if !path.exists() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(&path)?;
    let mut doc = Vdf::parse(&text)?;
    let should_patch = {
        let workspace = doc.ensure_block("AppWorkshop");
        let size_on_disk = workspace.get_str("SizeOnDisk").unwrap_or("0").to_string();
        if workspace.get_str("NeedsDownload") != Some("1")
            || !(size_on_disk == "0" || size_on_disk.is_empty())
        {
            false
        } else {
            workspace.set_str("NeedsDownload", "0");
            workspace.set_str("NeedsUpdate", "0");
            if workspace.get_block("WorkshopItemDetails").is_some() {
                workspace.set_block("WorkshopItemDetails", Vdf::default());
            }
            true
        }
    };
    if !should_patch {
        return Ok(false);
    }
    write_vdf(&path, &doc)?;
    Ok(true)
}

/// Updates `InstalledDepots` in place with new manifest GIDs, preserving sizes
/// and clearing update-error flags. Returns whether anything was written.
pub fn patch_acf_depot_manifests(
    acf_file: &Path,
    manifest_map: &ManifestMap,
) -> Result<bool, WriteError> {
    if manifest_map.is_empty() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(acf_file)?;
    let mut doc = Vdf::parse(&text)?;
    {
        let app_state = doc.ensure_block("AppState");
        let installed = app_state.ensure_block("InstalledDepots");
        for (depot_id, manifest_id) in manifest_map {
            if installed.get_block(depot_id).is_none() {
                let mut depot = Vdf::default();
                depot.set_str("size", "0");
                installed.set_block(depot_id, depot);
            }
            installed
                .ensure_block(depot_id)
                .set_str("manifest", manifest_id);
        }
        for key in [
            "UpdateResult",
            "FullValidateAfterNextUpdate",
            "ScheduledAutoUpdate",
        ] {
            let current = app_state.get_str(key).map(str::to_string);
            if let Some(current) = current
                && current != "0"
            {
                app_state.set_str(key, "0");
            }
        }
    }
    write_vdf(acf_file, &doc)?;
    Ok(true)
}

/// Adds `(depot_id, decryption_key)` entries to `config.vdf` for depots that
/// are not present yet, backing up the file first. Returns how many were added.
pub fn add_decryption_keys(
    steam_path: &Path,
    depots: &[(String, String)],
) -> Result<usize, WriteError> {
    let mut doc = load_config(steam_path)?;
    backup_config(steam_path);
    let mut added = 0;
    {
        let block = depots_block(&mut doc);
        for (depot_id, key) in depots {
            if key.is_empty() || block.get(depot_id).is_some() {
                continue;
            }
            let mut entry = Vdf::default();
            entry.set_str("DecryptionKey", key);
            block.set_block(depot_id, entry);
            added += 1;
        }
    }
    if added > 0 {
        write_vdf(&config_path(steam_path), &doc)?;
    }
    Ok(added)
}

/// Removes depot entries from `config.vdf`. Returns how many were removed.
pub fn remove_decryption_keys(
    steam_path: &Path,
    depot_ids: &[String],
) -> Result<usize, WriteError> {
    let mut doc = load_config(steam_path)?;
    backup_config(steam_path);
    let mut removed = 0;
    {
        let block = depots_block(&mut doc);
        for depot_id in depot_ids {
            if block.remove(depot_id) {
                removed += 1;
            }
        }
    }
    if removed > 0 {
        write_vdf(&config_path(steam_path), &doc)?;
    }
    Ok(removed)
}

/// Reports whether each depot id is present in `config.vdf`.
pub fn ids_in_config(
    steam_path: &Path,
    ids: &[String],
) -> Result<BTreeMap<String, bool>, WriteError> {
    let doc = load_config(steam_path)?;
    let depots = doc
        .get_block("InstallConfigStore")
        .and_then(|block| block.get_block("Software"))
        .and_then(|block| block.get_block("Valve"))
        .and_then(|block| block.get_block("Steam"))
        .and_then(|block| block.get_block("depots"));
    let mut result = BTreeMap::new();
    for id in ids {
        let present = depots.is_some_and(|block| block.get(id).is_some());
        result.insert(id.clone(), present);
    }
    Ok(result)
}

fn is_digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn acf_path(steam_lib: &Path, app_id: &str) -> PathBuf {
    steam_lib
        .join("steamapps")
        .join(format!("appmanifest_{app_id}.acf"))
}

fn config_path(steam_path: &Path) -> PathBuf {
    steam_path.join("config").join("config.vdf")
}

fn load_config(steam_path: &Path) -> Result<Vdf, WriteError> {
    let text = std::fs::read_to_string(config_path(steam_path))?;
    Ok(Vdf::parse(&text)?)
}

fn backup_config(steam_path: &Path) {
    let _ = std::fs::copy(
        config_path(steam_path),
        steam_path.join("config").join("config.vdf.backup"),
    );
}

fn depots_block(doc: &mut Vdf) -> &mut Vdf {
    doc.ensure_block("InstallConfigStore")
        .ensure_block("Software")
        .ensure_block("Valve")
        .ensure_block("Steam")
        .ensure_block("depots")
}

fn build_app_state(
    opts: &AcfWriteOptions<'_>,
    map: &ManifestMap,
    direct: bool,
    empty_depots: bool,
) -> Vdf {
    let installdir = installdir_for(opts.app_name, opts.app_id);
    let bytes = if direct {
        "0".to_string()
    } else {
        opts.size_on_disk.to_string()
    };
    let mut app_state = Vdf::default();
    app_state.set_str("appid", opts.app_id);
    app_state.set_str(if direct { "Universe" } else { "universe" }, "1");
    app_state.set_str("name", opts.app_name);
    app_state.set_str("StateFlags", "4");
    app_state.set_str("installdir", &installdir);
    app_state.set_str("LastUpdated", &opts.now_secs.to_string());
    app_state.set_str("SizeOnDisk", &opts.size_on_disk.to_string());
    app_state.set_str("StagingSize", "0");
    app_state.set_str("buildid", opts.buildid);
    app_state.set_str("UpdateResult", "0");
    app_state.set_str("BytesToDownload", &bytes);
    app_state.set_str("BytesDownloaded", &bytes);
    app_state.set_str("BytesToStage", "0");
    app_state.set_str("BytesStaged", "0");
    app_state.set_str("TargetBuildID", opts.buildid);
    app_state.set_str("AutoUpdateBehavior", "0");
    app_state.set_str("AllowOtherDownloadsWhileRunning", "0");
    app_state.set_str("ScheduledAutoUpdate", "0");
    app_state.set_str("DownloadType", "1");
    if direct {
        let mut user_config = Vdf::default();
        user_config.set_str("language", "english");
        app_state.set_block("UserConfig", user_config);
        let mut mounted_config = Vdf::default();
        mounted_config.set_str("language", "english");
        app_state.set_block("MountedConfig", mounted_config);
    }
    let mut installed = Vdf::default();
    if !(direct && empty_depots) {
        for (index, (depot_id, manifest_id)) in map.iter().enumerate() {
            let mut depot = Vdf::default();
            depot.set_str("manifest", manifest_id);
            let size = if index == 0 && opts.size_on_disk != 0 {
                opts.size_on_disk.to_string()
            } else {
                "0".to_string()
            };
            depot.set_str("size", &size);
            installed.set_block(depot_id, depot);
        }
    }
    app_state.set_block("InstalledDepots", installed);
    app_state
}

fn write_vdf(path: &Path, doc: &Vdf) -> Result<(), WriteError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(name);
    std::fs::write(&tmp, doc.dump())?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(WriteError::Io(err));
    }
    lock_readonly(path);
    Ok(())
}

#[cfg(unix)]
fn lock_readonly(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o444));
}

#[cfg(not(unix))]
fn lock_readonly(_path: &Path) {}

/// Depot entry metadata used by [`create_acf`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AcfDepotInfo {
    /// Installed size as stored in the game data (`size` field).
    pub size: Option<String>,
    /// Owning DLC app id, written as `dlcappid` when present.
    pub dlcappid: Option<String>,
}

/// Inputs for the Linux ACF writer (port of `sff/linux/acf_writer.py`).
/// An empty `game_name` falls back to `App <app id>`, unlike the Python
/// dict lookup which keeps an explicitly empty string.
pub struct LinuxAcfInput<'a> {
    /// Target app id.
    pub app_id: &'a str,
    /// Game name written to `name` (empty -> `App <app_id>`).
    pub game_name: &'a str,
    /// Explicit installdir; `None` derives it from the sanitized name.
    pub installdir: Option<&'a str>,
    /// Build id written to `buildid` and `TargetBuildID`.
    pub buildid: &'a str,
    /// Selected depot -> manifest GID map.
    pub manifests: &'a ManifestMap,
    /// Per-depot metadata (size, dlcappid).
    pub depots: &'a BTreeMap<String, AcfDepotInfo>,
    /// Depots to write, in order.
    pub selected_depots: &'a [String],
    /// Total installed size.
    pub size_on_disk: u64,
    /// `LastOwner` Steam id, `"0"` when unknown.
    pub last_owner: &'a str,
    /// `LastUpdated` unix timestamp in seconds.
    pub now_secs: u64,
}

/// Replaces characters forbidden in file names with `_` and trims spaces.
pub fn sanitize_linux_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|ch| match ch {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            other => other,
        })
        .collect();
    cleaned.trim().to_string()
}

/// Writes `<dest>/steamapps/appmanifest_<appid>.acf` for a selected depot
/// set. Returns `Ok(None)` when depots were selected but none had a manifest.
pub fn create_acf(
    dest_path: &Path,
    input: &LinuxAcfInput<'_>,
) -> Result<Option<PathBuf>, WriteError> {
    let manifests = normalise_manifest_map(input.manifests);
    let game_name = if input.game_name.is_empty() {
        format!("App {}", input.app_id)
    } else {
        input.game_name.to_string()
    };
    let installdir = match input.installdir {
        Some(explicit) if !explicit.is_empty() => explicit.to_string(),
        _ => {
            let cleaned = sanitize_linux_name(&game_name);
            if cleaned.is_empty() {
                format!("App_{}", input.app_id)
            } else {
                cleaned
            }
        }
    };
    let mut installed = Vdf::default();
    let mut installed_count = 0;
    for depot_id in input.selected_depots {
        let depot_key = depot_id.trim();
        let Some(manifest_id) = manifests.get(depot_key) else {
            continue;
        };
        let mut depot = Vdf::default();
        depot.set_str("manifest", manifest_id);
        let size = input
            .depots
            .get(depot_key)
            .and_then(|info| info.size.as_deref())
            .map(str::trim)
            .filter(|value| is_digits(value))
            .unwrap_or("0");
        depot.set_str("size", size);
        if let Some(dlcappid) = input
            .depots
            .get(depot_key)
            .and_then(|info| info.dlcappid.as_deref())
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            depot.set_str("dlcappid", dlcappid);
        }
        installed.set_block(depot_key, depot);
        installed_count += 1;
    }
    if !input.selected_depots.is_empty() && installed_count == 0 {
        return Ok(None);
    }

    let mut app_state = Vdf::default();
    app_state.set_str("appid", input.app_id);
    app_state.set_str("Universe", "1");
    app_state.set_str("name", &game_name);
    app_state.set_str("StateFlags", "4");
    app_state.set_str("installdir", &installdir);
    app_state.set_str("LastUpdated", &input.now_secs.to_string());
    app_state.set_str("SizeOnDisk", &input.size_on_disk.to_string());
    app_state.set_str("StagingSize", "0");
    app_state.set_str("buildid", input.buildid);
    app_state.set_str("LastOwner", input.last_owner);
    app_state.set_str("UpdateResult", "0");
    app_state.set_str("BytesToDownload", "0");
    app_state.set_str("BytesDownloaded", "0");
    app_state.set_str("BytesToStage", "0");
    app_state.set_str("BytesStaged", "0");
    app_state.set_str("TargetBuildID", input.buildid);
    app_state.set_str("AutoUpdateBehavior", "0");
    app_state.set_str("AllowOtherDownloadsWhileRunning", "0");
    app_state.set_str("ScheduledAutoUpdate", "0");
    app_state.set_str("DownloadType", "1");
    app_state.set_block("InstalledDepots", installed);
    let mut user_config = Vdf::default();
    user_config.set_str("language", "english");
    app_state.set_block("UserConfig", user_config);
    let mut mounted_config = Vdf::default();
    mounted_config.set_str("language", "english");
    app_state.set_block("MountedConfig", mounted_config);

    let mut root = Vdf::default();
    root.set_block("AppState", app_state);
    let acf_path = acf_path(dest_path, input.app_id);
    write_vdf(&acf_path, &root)?;
    Ok(Some(acf_path))
}

/// Writes a downgraded build id and existing-depot manifest pins into an ACF
/// and verifies the build id stuck. Read/parse failures return `Ok(false)`.
pub fn sync_acf_downgrade(
    acf_path: &Path,
    build_id: &str,
    pins: &ManifestMap,
) -> Result<bool, WriteError> {
    let Ok(text) = std::fs::read_to_string(acf_path) else {
        return Ok(false);
    };
    let Ok(mut doc) = Vdf::parse(&text) else {
        return Ok(false);
    };
    {
        let state = doc.ensure_block("AppState");
        state.set_str("buildid", build_id);
        state.set_str("TargetBuildID", build_id);
        let installed = state.ensure_block("InstalledDepots");
        for (depot_id, manifest_id) in pins {
            if installed.get_block(depot_id).is_some() {
                installed
                    .ensure_block(depot_id)
                    .set_str("manifest", manifest_id);
            }
        }
    }
    write_vdf(acf_path, &doc)?;
    let written = std::fs::read_to_string(acf_path)
        .ok()
        .and_then(|text| Vdf::parse(&text).ok())
        .and_then(|doc| doc.enter_str(&["AppState", "buildid"]).map(str::to_string))
        .unwrap_or_default();
    Ok(written == build_id)
}

/// Finds `appmanifest_<app_id>.acf` across the Steam libraries listed in
/// `libraryfolders.vdf` and `steam_path` itself.
pub fn find_app_manifest_acf(steam_path: &Path, app_id: &str) -> Option<PathBuf> {
    let mut libraries = crate::library::steam_libs(steam_path).unwrap_or_default();
    libraries.push(steam_path.to_path_buf());
    let mut seen: Vec<String> = Vec::new();
    for library in libraries {
        let candidate = library
            .join("steamapps")
            .join(format!("appmanifest_{app_id}.acf"));
        let key = candidate.to_string_lossy().to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}
