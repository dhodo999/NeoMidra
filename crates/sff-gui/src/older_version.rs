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

//! Desktop older-version downgrade service.
//!
//! Wraps the core auto-downgrade flow with production Lua/build-pin/CM/CDN
//! wiring and an injectable dependency struct so the service stays offline
//! testable.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sff_core::build_details::BuildPins;
use sff_core::cdn_session::SteamCdnSession;
use sff_core::download_plan::{DownloadDepotPlan, DownloadPlan};
use sff_core::endpoints::{
    FetchOutcome, FreeluaContext, build_details, get_freelua, resolve_build_details_key,
};
use sff_core::game_content::{NativeDepotDownloader, download_plan_content_with};
use sff_core::html_import::parse_depot_manifest_html_file;
use sff_core::http::{HttpClient, ReqwestClient};
use sff_core::lua_manager::ParsedLua;
use sff_core::older_version::{
    OlderVersionContentRequest, OlderVersionContext, download_older_version_auto,
};
use sff_core::steam_cm::{CachedCmCredentials, SteamCmClient};
use sff_core::steam_store::get_app_name_from_store;

use crate::SettingsService;

fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

/// Older-version downgrade request from the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OlderVersionRequest {
    /// Steam app id.
    pub app_id: String,
    /// Target build id.
    pub build_id: String,
    /// Optional display/game name override.
    #[serde(default)]
    pub game_name: Option<String>,
    /// Optional Steam library path override (defaults to the Steam root).
    #[serde(default)]
    pub library_path: Option<String>,
    /// Download the pinned build content after metadata updates.
    #[serde(default = "default_true")]
    pub download_content: bool,
    /// Use Steam CM credentials for content downloads.
    #[serde(default = "default_true")]
    pub use_cm: bool,
    /// Write the ACF before content download (ignored on Windows; LumaCore
    /// handles ownership there).
    #[serde(default = "default_true")]
    pub write_acf: bool,
    /// Manual `depot_id -> manifest_gid` overrides; bypasses build pin lookup
    /// when non-empty.
    #[serde(default)]
    pub manifest_overrides: BTreeMap<String, String>,
}

fn default_true() -> bool {
    true
}

/// Result of an older-version downgrade run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OlderVersionResult {
    /// Always true for successful runs.
    pub ok: bool,
    /// App id.
    pub app_id: String,
    /// Target build id.
    pub build_id: String,
    /// Resolved display name.
    pub game_name: String,
    /// Final status message.
    pub status: String,
    /// Effective manifest pins (`depot_id -> manifest_gid`).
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

/// Injectable dependencies for [`OlderVersionService::run_with`].
pub struct OlderVersionDeps<'a> {
    /// HTTP client for manifest and metadata requests.
    pub http: &'a dyn HttpClient,
    /// Resolves a display name when the request leaves it blank.
    pub resolve_game_name: &'a dyn Fn(&str) -> String,
    /// Fetches a fresh Lua into the stplug-in folder when missing.
    pub fetch_lua: &'a dyn Fn(&str, &Path) -> Option<PathBuf>,
    /// Fetches depotbox build pins for a build id.
    pub fetch_build_pins: &'a dyn Fn(&str) -> Option<BuildPins>,
    /// Downloads pinned build content; returns whether it succeeded.
    pub download_content: &'a dyn Fn(&OlderVersionContentRequest) -> bool,
    /// Optional Hubcap API key.
    pub hubcap_key: Option<&'a str>,
    /// Optional ManifestHub API key.
    pub manifesthub_key: Option<&'a str>,
    /// Whether Hubcap manifest generation is enabled.
    pub use_hubcap: bool,
    /// Optional SLS registration callback.
    pub register_sls: Option<&'a dyn Fn(&ParsedLua)>,
    /// Optional SLS config patch callback.
    pub patch_sls: Option<&'a dyn Fn()>,
    /// Optional callback to stop Steam before `config.vdf` updates.
    pub stop_steam: Option<&'a dyn Fn()>,
    /// Optional callback to stop Steam before ACF rewrite; returns whether it
    /// was running.
    pub stop_steam_for_write: Option<&'a dyn Fn() -> bool>,
    /// Optional callback to restart Steam after ACF rewrite.
    pub start_steam_after_write: Option<&'a dyn Fn()>,
}

impl<'a> OlderVersionDeps<'a> {
    /// Creates a dependency set with the required network/pin/content hooks
    /// and optional callbacks left unset.
    pub fn new(
        http: &'a dyn HttpClient,
        resolve_game_name: &'a dyn Fn(&str) -> String,
        fetch_lua: &'a dyn Fn(&str, &Path) -> Option<PathBuf>,
        fetch_build_pins: &'a dyn Fn(&str) -> Option<BuildPins>,
        download_content: &'a dyn Fn(&OlderVersionContentRequest) -> bool,
    ) -> OlderVersionDeps<'a> {
        OlderVersionDeps {
            http,
            resolve_game_name,
            fetch_lua,
            fetch_build_pins,
            download_content,
            hubcap_key: None,
            manifesthub_key: None,
            use_hubcap: false,
            register_sls: None,
            patch_sls: None,
            stop_steam: None,
            stop_steam_for_write: None,
            start_steam_after_write: None,
        }
    }
}

/// Desktop older-version downgrade service.
#[derive(Debug, Clone)]
pub struct OlderVersionService {
    /// Steam root.
    pub steam_path: PathBuf,
    /// SteaMidra data directory.
    pub data_dir: PathBuf,
}

impl OlderVersionService {
    /// Creates a service bound to a Steam root and data directory.
    pub fn new(
        steam_path: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
    ) -> OlderVersionService {
        OlderVersionService {
            steam_path: steam_path.into(),
            data_dir: data_dir.into(),
        }
    }

    fn hubcap_key(&self) -> Option<String> {
        let settings = SettingsService::new(&self.data_dir);
        let disabled = settings
            .get_value("hubcap_disabled")
            .ok()
            .is_some_and(|raw| {
                matches!(
                    raw.trim().to_ascii_lowercase().as_str(),
                    "true" | "1" | "yes" | "on"
                )
            });
        if disabled {
            return None;
        }
        settings
            .get_value("morrenus_key")
            .ok()
            .map(|key| key.trim().to_string())
            .filter(|key| !key.is_empty())
    }

    /// Parses a saved SteamDB depot/manifest HTML page into override pins.
    pub fn import_manifest_html(&self, path: &Path) -> Result<BTreeMap<String, String>, String> {
        let entries = parse_depot_manifest_html_file(path).map_err(|err| err.to_string())?;
        let map: BTreeMap<String, String> = entries
            .into_iter()
            .filter(|entry| !entry.depot_id.is_empty() && !entry.manifest_id.is_empty())
            .map(|entry| (entry.depot_id, entry.manifest_id))
            .collect();
        if map.is_empty() {
            return Err("No depot/manifest pairs found in HTML file.".to_string());
        }
        Ok(map)
    }

    /// Runs the full older-version downgrade flow with real HTTP, Lua provider,
    /// depotbox build pins and native CDN content download.
    pub fn run(
        &self,
        request: &OlderVersionRequest,
        log: &dyn Fn(&str),
    ) -> Result<OlderVersionResult, String> {
        validate_request(request)?;
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let hubcap_key = self.hubcap_key();
        let download_enabled = request.download_content;
        let cm_credentials = if request.use_cm && download_enabled {
            match SteamCmClient::connect(Duration::from_secs(20)) {
                Ok(client) => {
                    log("[older-version] Steam CM connected for content download");
                    Some(
                        CachedCmCredentials::new(
                            Box::new(client),
                            Box::new(|| now_seconds().max(0.0) as u64),
                        )
                        .with_log(log),
                    )
                }
                Err(err) => {
                    log(&format!(
                        "[older-version] Steam CM unavailable ({err}); continuing without CM credentials"
                    ));
                    None
                }
            }
        } else {
            if !request.use_cm {
                log("[older-version] Steam CM disabled");
            }
            None
        };
        let session = SteamCdnSession::new(&http, 0)
            .with_max_servers(20)
            .with_probing(true);
        let session = match cm_credentials.as_ref() {
            Some(credentials) => session.with_credentials(credentials),
            None => session,
        };
        let steam_path = &self.steam_path;
        let data_dir = &self.data_dir;
        let resolve_game_name = |app: &str| {
            app.parse::<i64>()
                .ok()
                .and_then(|id| get_app_name_from_store(&http, id))
                .unwrap_or_else(|| format!("App {app}"))
        };
        let fetch_lua = |app: &str, dest: &Path| -> Option<PathBuf> {
            let depotcache = steam_path.join("depotcache");
            let staging = data_dir.join("manifests");
            let keys_cache = data_dir.join("depotkeys_cache.json");
            let now = now_seconds().max(0.0) as u64;
            let local_keys = sff_core::lua_provider::load_local_provider_keys(data_dir, log);
            let refresh_provider = || {
                sff_core::lua_provider::refresh_local_provider_keys(
                    &http, data_dir, 30_000, now, log,
                )
            };
            let ctx = FreeluaContext {
                client: &http,
                dest,
                depotcache: Some(&depotcache),
                staging: Some(&staging),
                keys_cache_path: Some(&keys_cache),
                now_secs: now,
                local_keys: Some(&local_keys),
                provider_refresh: Some(&refresh_provider),
            };
            match get_freelua(&ctx, app) {
                FetchOutcome::Found(path) => Some(path),
                FetchOutcome::NotFound | FetchOutcome::Failed => None,
            }
        };
        let build_key = resolve_build_details_key(None);
        let fetch_pins = |build: &str| build_details(&http, build, &build_key);
        let download_content = |req: &OlderVersionContentRequest| -> bool {
            if !download_enabled {
                return true;
            }
            let mut depots = Vec::new();
            for depot_id in &req.selected_depots {
                let Ok(depot_num) = depot_id.parse::<u64>() else {
                    continue;
                };
                let Some(manifest_id) = req.manifests.get(depot_id) else {
                    continue;
                };
                let Ok(manifest_gid) = manifest_id.parse::<u64>() else {
                    continue;
                };
                let Some(key) = req.depots.get(depot_id) else {
                    continue;
                };
                let manifest_path = req
                    .steam_path
                    .join("depotcache")
                    .join(format!("{depot_id}_{manifest_id}.manifest"));
                depots.push(DownloadDepotPlan {
                    app_id: req.app_id.parse::<u64>().ok(),
                    depot_id: depot_num,
                    manifest_gid,
                    depot_key_hex: key.clone(),
                    manifest_path: Some(manifest_path),
                    os_filter: "all".to_string(),
                    include_dirs: Vec::new(),
                    max_workers: 0,
                    max_hosts: 4,
                    throttle_rate: 0,
                    cell_id: 0,
                    max_servers: 20,
                });
            }
            if depots.is_empty() {
                log("[older-version] no keyed depots selected for content download");
                return false;
            }
            let plan = DownloadPlan {
                output_subdir: Some(req.installdir.clone()),
                depots,
            };
            let output_root = req.library_dir.join("steamapps").join("common");
            let downloader = NativeDepotDownloader {
                http: &http,
                cdn: &session,
                max_workers: 0,
                max_hosts: 0,
                throttle_rate: 0,
                retry_base_delay_ms: 250,
            };
            match download_plan_content_with(&plan, &output_root, &req.app_id, &downloader, log) {
                Ok(report) => report.failed_depots.is_empty(),
                Err(err) => {
                    log(&format!("[older-version] content download failed: {err}"));
                    false
                }
            }
        };
        let mut deps = OlderVersionDeps::new(
            &http,
            &resolve_game_name,
            &fetch_lua,
            &fetch_pins,
            &download_content,
        );
        deps.hubcap_key = hubcap_key.as_deref();
        deps.use_hubcap = true;
        self.run_with(request, &deps, log)
    }

    /// Runs the downgrade flow over injected dependencies (offline test seam).
    pub fn run_with(
        &self,
        request: &OlderVersionRequest,
        deps: &OlderVersionDeps<'_>,
        log: &dyn Fn(&str),
    ) -> Result<OlderVersionResult, String> {
        validate_request(request)?;
        let app_id = request.app_id.trim();
        let build_id = request.build_id.trim();
        let game_name = match request
            .game_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            Some(name) => name.to_string(),
            None => {
                let resolved = (deps.resolve_game_name)(app_id);
                let resolved = resolved.trim();
                if resolved.is_empty() {
                    format!("App {app_id}")
                } else {
                    resolved.to_string()
                }
            }
        };
        let active_library = request
            .library_path
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        let ctx = OlderVersionContext {
            app_id,
            build_id,
            steam_path: &self.steam_path,
            active_library: active_library.as_deref(),
            game_name: &game_name,
            data_dir: &self.data_dir,
            fetch_lua: deps.fetch_lua,
            fetch_build_pins: deps.fetch_build_pins,
            manifest_overrides: if request.manifest_overrides.is_empty() {
                None
            } else {
                Some(&request.manifest_overrides)
            },
            http: deps.http,
            hubcap_key: deps.hubcap_key,
            manifesthub_key: deps.manifesthub_key,
            use_hubcap: deps.use_hubcap,
            write_acf_enabled: request.write_acf && !cfg!(windows),
            register_sls: deps.register_sls,
            patch_sls: deps.patch_sls,
            stop_steam: deps.stop_steam,
            stop_steam_for_write: deps.stop_steam_for_write,
            start_steam_after_write: deps.start_steam_after_write,
            download_content: deps.download_content,
            now_secs: now_seconds().max(0.0) as u64,
            log,
        };
        let report = download_older_version_auto(&ctx)?;
        Ok(OlderVersionResult {
            ok: true,
            app_id: report.app_id,
            build_id: report.build_id,
            game_name: report.game_name,
            status: report.status,
            pinned: report.pinned,
            removed: report.removed,
            manifest_count: report.manifest_count,
            acf_applied: report.acf_applied,
            content_ok: report.content_ok,
        })
    }
}

fn validate_request(request: &OlderVersionRequest) -> Result<(), String> {
    let app_id = request.app_id.trim();
    if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("Invalid App ID: '{}'", request.app_id));
    }
    let build_id = request.build_id.trim();
    if build_id.is_empty() || !build_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("Invalid Build ID: '{}'", request.build_id));
    }
    if let Some(library) = request
        .library_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
    {
        let path = Path::new(library);
        if !path.is_dir() {
            return Err(format!("library directory not found: {library}"));
        }
    }
    Ok(())
}
