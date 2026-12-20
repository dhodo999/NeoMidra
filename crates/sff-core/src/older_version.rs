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

//! Older-build auto downgrade flow plus browser-window helper constants.
//!
//! Port of `_bridge_download_older_version_auto` from
//! `sff/gui/bridges/download_bridge.py`: resolves build pins, cleans the Lua
//! for depots missing from the build, downloads/pins manifests, writes keys
//! and ACF data, downloads content, and either syncs the ACF or queues a
//! deferred edit when Steam still holds the file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::acf_pending_queue::AcfPendingQueue;
use crate::build_details::BuildPins;
use crate::downloader::{DownloadItem, ManifestDownloader};
use crate::http::HttpClient;
use crate::lua_manager::{
    ParsedLua, parse_lua_contents, remove_depots_from_lua, write_manifest_pins_to_lua,
};
use crate::vdf::Vdf;
use crate::writer::{
    AcfWriteOptions, add_decryption_keys, find_app_manifest_acf, installdir_for,
    sync_acf_downgrade, write_acf,
};

/// SteamDB depot page URL for an app id.
pub fn steamdb_depots_url(app_id: &str) -> String {
    format!("https://steamdb.info/app/{app_id}/depots/")
}

/// True when the stored `older_version_quiet` setting suppresses popups.
pub fn is_quiet_setting(raw: Option<&str>) -> bool {
    let lower = raw.unwrap_or("").trim().to_lowercase();
    matches!(lower.as_str(), "true" | "1" | "yes")
}

/// Resolves the effective quiet flag from the caller and stored setting.
pub fn effective_quiet(quiet: bool, setting: Option<&str>) -> bool {
    if quiet {
        true
    } else {
        is_quiet_setting(setting)
    }
}

/// Content download request passed to the older-version download callback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OlderVersionContentRequest {
    /// Target app id.
    pub app_id: String,
    /// Resolved game name.
    pub game_name: String,
    /// Steam library receiving the content.
    pub library_dir: PathBuf,
    /// Steam root.
    pub steam_path: PathBuf,
    /// Keyed depots (`depot_id -> decryption_key`).
    pub depots: BTreeMap<String, String>,
    /// Build manifest pins (`depot_id -> manifest_gid`).
    pub manifests: BTreeMap<String, String>,
    /// Sanitized install folder name.
    pub installdir: String,
    /// Selected depots to download.
    pub selected_depots: Vec<String>,
}

/// Injectable environment for [`download_older_version_auto`].
pub struct OlderVersionContext<'a> {
    /// Requested app id (validated as digits).
    pub app_id: &'a str,
    /// Requested build id (validated as digits).
    pub build_id: &'a str,
    /// Steam root.
    pub steam_path: &'a Path,
    /// Active library when installing to a secondary library.
    pub active_library: Option<&'a Path>,
    /// Resolved game name.
    pub game_name: &'a str,
    /// Data directory for staging and pending ACF edits.
    pub data_dir: &'a Path,
    /// Fetches a fresh Lua for the app into the stplug-in folder when missing.
    pub fetch_lua: &'a dyn Fn(&str, &Path) -> Option<PathBuf>,
    /// Fetches depotbox build pins for a build id.
    pub fetch_build_pins: &'a dyn Fn(&str) -> Option<BuildPins>,
    /// Manual `depot_id -> manifest_gid` overrides that bypass build pins.
    pub manifest_overrides: Option<&'a BTreeMap<String, String>>,
    /// HTTP client for manifest downloads.
    pub http: &'a dyn HttpClient,
    /// Optional Hubcap API key.
    pub hubcap_key: Option<&'a str>,
    /// Optional ManifestHub API key.
    pub manifesthub_key: Option<&'a str>,
    /// Whether Hubcap manifest generation is enabled.
    pub use_hubcap: bool,
    /// Whether the ACF should be written before content download.
    pub write_acf_enabled: bool,
    /// SLS registration callback.
    pub register_sls: Option<&'a dyn Fn(&ParsedLua)>,
    /// SLS config patch callback.
    pub patch_sls: Option<&'a dyn Fn()>,
    /// Stops Steam before writing `config.vdf` (Linux).
    pub stop_steam: Option<&'a dyn Fn()>,
    /// Stops Steam before rewriting the ACF; returns whether it was running.
    pub stop_steam_for_write: Option<&'a dyn Fn() -> bool>,
    /// Restarts Steam after the ACF rewrite.
    pub start_steam_after_write: Option<&'a dyn Fn()>,
    /// Downloads the pinned build content; returns whether it succeeded.
    pub download_content: &'a dyn Fn(&OlderVersionContentRequest) -> bool,
    /// Unix timestamp for queued ACF edits.
    pub now_secs: u64,
    /// User-facing log sink.
    pub log: &'a dyn Fn(&str),
}

/// Outcome of a successful older-version downgrade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OlderVersionReport {
    /// App id.
    pub app_id: String,
    /// Target build id.
    pub build_id: String,
    /// Resolved game name.
    pub game_name: String,
    /// Final status message.
    pub status: String,
    /// Effective manifest pins.
    pub pinned: BTreeMap<String, String>,
    /// Lua lines removed for depots absent from the build.
    pub removed: usize,
    /// Manifest files written to the depot cache.
    pub manifest_count: usize,
    /// Whether the ACF was synced immediately.
    pub acf_applied: bool,
    /// Whether content download succeeded.
    pub content_ok: bool,
}

fn read_state_flags(acf_path: &Path) -> i64 {
    std::fs::read_to_string(acf_path)
        .ok()
        .and_then(|text| Vdf::parse(&text).ok())
        .and_then(|doc| {
            doc.enter_str(&["AppState", "StateFlags"])
                .map(str::to_string)
        })
        .and_then(|raw| raw.trim().parse::<i64>().ok())
        .unwrap_or(0)
}

/// Runs the older-build downgrade flow.
pub fn download_older_version_auto(
    ctx: &OlderVersionContext<'_>,
) -> Result<OlderVersionReport, String> {
    let log = ctx.log;
    let app_id = ctx.app_id.trim();
    if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("Invalid App ID: '{}'", ctx.app_id));
    }
    let build_id = ctx.build_id.trim();
    if build_id.is_empty() || !build_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("Invalid Build ID: '{}'", ctx.build_id));
    }
    let stplug_dir = ctx.steam_path.join("config").join("stplug-in");
    let lua_path = stplug_dir.join(format!("{app_id}.lua"));
    if !lua_path.exists() {
        log("Fetching game Lua...");
        let fetched = (ctx.fetch_lua)(app_id, &stplug_dir);
        let Some(fetched_path) = fetched.filter(|path| path.exists()) else {
            return Err("Could not fetch the game's Lua. Try adding the game first.".to_string());
        };
        if fetched_path != lua_path {
            if let Some(parent) = lua_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::copy(&fetched_path, &lua_path)
                .map_err(|err| format!("Could not fetch the game's Lua: {err}"))?;
        }
    }

    let build_pins = match ctx.manifest_overrides {
        Some(overrides) if !overrides.is_empty() => {
            log(&format!(
                "Using {} manual manifest override(s)",
                overrides.len()
            ));
            overrides.clone()
        }
        _ => {
            log(&format!("Looking up build {build_id}"));
            (ctx.fetch_build_pins)(build_id)
                .filter(|pins| !pins.is_empty())
                .ok_or_else(|| "Build not found. Check the Build ID.".to_string())?
        }
    };

    let lua_text = std::fs::read_to_string(&lua_path)
        .map_err(|_| "Could not parse the game's Lua.".to_string())?;
    let mut parsed = parse_lua_contents(&lua_text, Some(&lua_path))
        .ok_or_else(|| "Could not parse the game's Lua.".to_string())?;
    parsed.app_id = app_id.to_string();
    let lua_depots: BTreeSet<String> = parsed
        .depots
        .iter()
        .map(|pair| pair.depot_id.clone())
        .collect();

    let override_pins: BTreeMap<String, String> = build_pins
        .iter()
        .filter(|(depot, _)| lua_depots.contains(*depot))
        .map(|(depot, gid)| (depot.clone(), gid.clone()))
        .collect();
    if override_pins.is_empty() {
        return Err("This build has no depots matching this game's Lua.".to_string());
    }

    let build_depots: BTreeSet<String> = build_pins.keys().cloned().collect();
    let to_delete: Vec<String> = lua_depots.difference(&build_depots).cloned().collect();
    let mut removed = 0usize;
    if !to_delete.is_empty() {
        let backup = PathBuf::from(format!("{}.bak", lua_path.display()));
        if let Err(err) = std::fs::copy(&lua_path, &backup) {
            log(&format!("lua backup failed: {err}"));
        }
        removed = remove_depots_from_lua(&lua_path, &to_delete);
        if removed > 0 {
            log(&format!(
                "Removed {removed} line(s) for depots not in build {build_id}"
            ));
            let updated = std::fs::read_to_string(&lua_path)
                .map_err(|_| "Could not parse the game's Lua after depot cleanup.".to_string())?;
            parsed = parse_lua_contents(&updated, Some(&lua_path))
                .ok_or_else(|| "Could not parse the game's Lua after depot cleanup.".to_string())?;
            parsed.app_id = app_id.to_string();
        }
    }

    log(&format!("Downloading {} manifest(s)", override_pins.len()));
    let staging_dir = ctx.data_dir.join("manifests");
    let downloading = ManifestDownloader {
        client: ctx.http,
        steam_path: ctx.steam_path,
        staging_dir: Some(&staging_dir),
        hubcap_key: ctx.hubcap_key,
        manifesthub_key: ctx.manifesthub_key,
        use_hubcap: ctx.use_hubcap,
    };
    let preseeded = downloading.preseed_depotcache(&override_pins);
    if preseeded > 0 {
        log(&format!(
            "Preseeded {preseeded} manifest(s) from local cache"
        ));
    }
    let stale_removed = downloading.cleanup_live_stale_manifests(&override_pins);
    if stale_removed > 0 {
        log(&format!(
            "Removed {stale_removed} stale manifest(s) from depotcache"
        ));
    }
    let items: Vec<DownloadItem> = override_pins
        .iter()
        .map(|(depot_id, manifest_id)| DownloadItem {
            depot_id: depot_id.clone(),
            manifest_id: manifest_id.clone(),
            dec_key: parsed
                .depots
                .iter()
                .find(|pair| &pair.depot_id == depot_id)
                .map(|pair| pair.key.clone())
                .unwrap_or_default(),
        })
        .collect();
    let manifest_paths = downloading.download_manifests(&items, false);
    if manifest_paths.is_empty() {
        return Err("Could not download any manifest for that build.".to_string());
    }

    log("Pinning manifests in Lua");
    let pin_pairs: Vec<(String, String)> = override_pins
        .iter()
        .map(|(depot, gid)| (depot.clone(), gid.clone()))
        .collect();
    write_manifest_pins_to_lua(&lua_path, &pin_pairs);

    if let Some(stop) = ctx.stop_steam {
        stop();
    }
    let keyed_depots: Vec<(String, String)> = parsed
        .depots
        .iter()
        .filter(|pair| !pair.key.is_empty())
        .map(|pair| (pair.depot_id.clone(), pair.key.clone()))
        .collect();
    if let Err(err) = add_decryption_keys(ctx.steam_path, &keyed_depots) {
        log(&format!("acf/config write skipped: {err}"));
    }
    let library_dir = ctx.active_library.unwrap_or(ctx.steam_path);
    if ctx.write_acf_enabled {
        let options = AcfWriteOptions {
            app_id,
            app_name: ctx.game_name,
            manifest_map: &override_pins,
            buildid: build_id,
            size_on_disk: 0,
            now_secs: ctx.now_secs,
        };
        if let Err(err) = write_acf(library_dir, &options) {
            log(&format!("acf/config write skipped: {err}"));
        }
    }
    if let Some(register) = ctx.register_sls {
        register(&parsed);
    }
    if let Some(patch) = ctx.patch_sls {
        patch();
    }

    log("Downloading older build files");
    let depots: BTreeMap<String, String> = parsed
        .depots
        .iter()
        .filter(|pair| !pair.key.is_empty())
        .map(|pair| (pair.depot_id.clone(), pair.key.clone()))
        .collect();
    let selected_depots: Vec<String> = override_pins
        .keys()
        .filter(|depot| depots.contains_key(*depot))
        .cloned()
        .collect();
    let content_request = OlderVersionContentRequest {
        app_id: app_id.to_string(),
        game_name: ctx.game_name.to_string(),
        library_dir: library_dir.to_path_buf(),
        steam_path: ctx.steam_path.to_path_buf(),
        depots,
        manifests: override_pins.clone(),
        installdir: installdir_for(ctx.game_name, app_id),
        selected_depots,
    };
    let content_ok = (ctx.download_content)(&content_request);
    if !content_ok {
        log(&format!("content download failed for app {app_id}"));
    }

    let mut acf_applied = false;
    if let Some(acf_path) = find_app_manifest_acf(ctx.steam_path, app_id) {
        let flags = read_state_flags(&acf_path);
        if flags & 4 != 0 {
            log("Updating Steam properties");
            let was_running = ctx.stop_steam_for_write.map(|stop| stop()).unwrap_or(false);
            acf_applied = sync_acf_downgrade(&acf_path, build_id, &override_pins).unwrap_or(false);
            if was_running && let Some(start) = ctx.start_steam_after_write {
                log("Starting Steam back up");
                start();
            }
        }
    }
    let status = if acf_applied {
        format!("Done — pinned build {build_id}, ACF updated, and reloaded live.")
    } else {
        let queue = AcfPendingQueue::new(ctx.data_dir);
        if let Err(err) =
            queue.enqueue_acf_edit(app_id, build_id, &override_pins, ctx.now_secs as f64)
        {
            log(&format!("ACF queue write failed for app {app_id}: {err}"));
        } else {
            log(&format!("ACF queued for app {app_id} (not writable yet)"));
        }
        format!(
            "Done — pinned build {build_id} and reloaded live. The ACF (build ID in Steam) will be updated automatically once the game is fully downloaded."
        )
    };
    log(&status);
    Ok(OlderVersionReport {
        app_id: app_id.to_string(),
        build_id: build_id.to_string(),
        game_name: ctx.game_name.to_string(),
        status,
        pinned: override_pins,
        removed,
        manifest_count: manifest_paths.len(),
        acf_applied,
        content_ok,
    })
}
