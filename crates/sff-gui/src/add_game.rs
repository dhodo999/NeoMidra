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

//! Desktop add-game and content-download service.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sff_core::acf::Acf;
use sff_core::add_game::{
    AddGameContext, AddGameLuaSource, AddGameOptions, add_game_with as core_add_game_with,
};
use sff_core::archive::extract_archive_with_tools;
use sff_core::cache::ApiCache;
use sff_core::cdn_session::SteamCdnSession;
use sff_core::download_plan::{DownloadPlan, plan_path};
use sff_core::downloader::{DownloadItem, ManifestDownloader};
use sff_core::game_content::{
    DepotContentDownloader, NativeDepotDownloader, PlanDownloadProgress,
    download_plan_content_with_hooks,
};
use sff_core::http::{HttpClient, ReqwestClient};
use sff_core::integrity::verify_manifest_magic;
use sff_core::library::steam_libs;
use sff_core::lua_manager::{parse_lua_contents, write_manifest_pins_to_lua};
use sff_core::lumacore;
use sff_core::online_fix::which as which_tool;
use sff_core::process_runner::{ProcessRequest, run_process};
use sff_core::recent_files::RecentFiles;
use sff_core::resolve::AppInfoProvider;
use sff_core::steam_client::{CmClient, SteamInfoProvider};
use sff_core::steam_cm::{CachedCmCredentials, SteamCmClient};
use sff_core::steam_tools::{detect_manifest_appid_and_gid, install_lua_to_steam};
use sff_core::writer::{ManifestMap, patch_acf_depot_manifests, patch_acf_error_state};

use crate::{DownloadHistoryItem, DownloadHistoryService};

/// Where the desktop Add Game form gets the Lua from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AddGameSource {
    /// Local `.lua` or ZIP path.
    Local {
        /// Path on disk.
        path: String,
    },
    /// Free provider ladder.
    Freelua,
    /// Ryuu reseller/premium key.
    Ryuu {
        /// Reseller/premium key.
        key: String,
        /// Use the premium endpoint order.
        #[serde(default)]
        premium: bool,
        /// Optional branch.
        #[serde(default)]
        branch: Option<String>,
        /// Optional file type (`zip` or `lua`).
        #[serde(default)]
        file_type: Option<String>,
    },
    /// Hubcap API key.
    Hubcap {
        /// Hubcap API key.
        key: String,
    },
    /// DepotBox API key.
    Depotbox {
        /// DepotBox API key.
        key: String,
    },
}

fn default_true() -> bool {
    true
}

fn configured_setting(data_dir: &Path, key: &str) -> Option<String> {
    crate::SettingsService::new(data_dir)
        .get_value(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn resolve_ryuu_source(
    data_dir: &Path,
    key: &str,
    premium: bool,
    branch: Option<String>,
    file_type: Option<String>,
) -> Result<AddGameLuaSource, String> {
    let key = key.trim();
    if !key.is_empty() {
        return Ok(AddGameLuaSource::Ryuu {
            key: key.to_string(),
            premium,
            branch,
            file_type,
        });
    }
    if let Some(saved) = configured_setting(data_dir, "ryuu_key") {
        return Ok(AddGameLuaSource::Ryuu {
            key: saved,
            premium,
            branch,
            file_type,
        });
    }
    if let Some(cookie) = configured_setting(data_dir, "ryuu_session") {
        return Ok(AddGameLuaSource::RyuuSession {
            cookie,
            branch,
            file_type,
        });
    }
    Err("Ryuu key or Discord login is not configured in Settings.".to_string())
}

fn is_importable_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "lua" | "zip" | "rar" | "7z" | "manifest"
            )
        })
}

/// Store direct-download request sent from the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoreDownloadRequest {
    /// Steam app id.
    pub app_id: String,
    /// Display name override.
    #[serde(default)]
    pub game_name: Option<String>,
    /// Lua source.
    pub source: AddGameSource,
    /// `library` registers the game with Steam, `native` also downloads content.
    pub mode: String,
    /// Native download destination; defaults to the Steam root.
    #[serde(default)]
    pub destination: Option<String>,
    /// Target OS (`windows`, `linux`, `all` or `custom`).
    #[serde(default)]
    pub target_os: String,
    /// Custom selected depot ids.
    #[serde(default)]
    pub custom_depots: Vec<String>,
    /// Optional per-depot file/directory filters.
    #[serde(default)]
    pub file_filters: BTreeMap<String, Vec<String>>,
    /// Use Steam CM credentials for native content downloads.
    #[serde(default = "default_true")]
    pub use_cm: bool,
    /// Optional local `.manifest` folder to stage before resolving.
    #[serde(default)]
    pub manifest_folder: Option<String>,
}

/// Result of a Store direct-download run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoreDownloadOutcome {
    /// Add Game metadata result.
    pub added: AddGameResult,
    /// Native content download summary when applicable.
    pub download: Option<DownloadResult>,
    /// Native destination path used.
    pub destination: Option<String>,
    /// True when the destination is a registered Steam library.
    pub dest_is_library: bool,
    /// Depot ids downloaded or queued by the filtered plan.
    pub plan_depots: Vec<u64>,
    /// Human-readable summary.
    pub message: String,
}

/// Add Game request sent from the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AddGameRequest {
    /// Steam app id.
    pub app_id: String,
    /// Display name override.
    #[serde(default)]
    pub game_name: Option<String>,
    /// Lua source.
    pub source: AddGameSource,
    /// Steam library override (defaults to the Steam root).
    #[serde(default)]
    pub library_path: Option<String>,
    /// Build id override.
    #[serde(default)]
    pub build_id: Option<String>,
    /// Explicit depot -> manifest GID overrides.
    #[serde(default)]
    pub manifest_overrides: BTreeMap<String, String>,
    /// Pin resolved manifests into the saved Lua.
    #[serde(default = "default_true")]
    pub pin_manifests: bool,
    /// Write `appmanifest_<app_id>.acf`.
    #[serde(default = "default_true")]
    pub write_acf: bool,
    /// Prefer the Hubcap manifest fetch order.
    #[serde(default)]
    pub use_hubcap: bool,
    /// Optional Hubcap key for manifest downloads.
    #[serde(default)]
    pub hubcap_key: Option<String>,
    /// Optional ManifestHub key.
    #[serde(default)]
    pub manifesthub_key: Option<String>,
    /// Download game content after metadata succeeds.
    #[serde(default)]
    pub download_content: bool,
    /// Use Steam CM credentials for content downloads.
    #[serde(default = "default_true")]
    pub use_cm: bool,
    /// Output root override for downloaded content.
    #[serde(default)]
    pub output_root: Option<String>,
}

/// One successfully imported bulk file.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BatchImportSuccess {
    /// Source file path.
    pub file: String,
    /// Installed app id.
    pub app_id: String,
    /// Game name when known.
    pub game_name: String,
}

/// One failed bulk file.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BatchImportFailure {
    /// Source file path.
    pub file: String,
    /// Error reason.
    pub error: String,
}

/// Result of checking an installed game for a newer Steam build.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GameUpdateResult {
    /// Whether the ACF was found.
    pub found: bool,
    /// True when installed build already matches Steam CM.
    pub up_to_date: bool,
    /// True when manifests/pins were updated.
    pub updated: bool,
    /// True when only ACF depot manifests were patched (no saved Lua).
    pub acf_only: bool,
    /// Installed build id from the ACF.
    pub installed_buildid: String,
    /// Public build id from Steam appinfo.
    pub cm_buildid: String,
    /// Number of manifest files downloaded/updated.
    pub manifests_updated: usize,
    /// Number of ACF depot entries patched.
    pub depots_patched: usize,
    /// Number of Lua pins written.
    pub lua_pins_written: usize,
    /// Human-readable summary.
    pub message: String,
}

/// Summary of a manifest update run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ManifestUpdateReport {
    /// App ids refreshed successfully.
    pub updated: usize,
    /// App ids skipped (missing saved Lua, excluded, or not managed).
    pub skipped: usize,
    /// App ids that failed to update.
    pub failed: Vec<BatchImportFailure>,
}

/// One installed managed game with a saved Lua file, listed in the manifest
/// update exclusion picker.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AppListGame {
    /// Steam app id.
    pub app_id: String,
    /// Display name from the ACF manifest.
    pub name: String,
}

/// Summary of a bulk import batch.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BatchImportReport {
    /// Total files attempted.
    pub total: usize,
    /// Successful files.
    pub succeeded: Vec<BatchImportSuccess>,
    /// Failed files.
    pub failed: Vec<BatchImportFailure>,
}

/// Result of the metadata portion of Add Game.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AddGameResult {
    /// Installed app id.
    pub app_id: String,
    /// Display name used in the ACF.
    pub game_name: String,
    /// Saved Lua path.
    pub lua_path: String,
    /// True when the Lua was copied to Steam's stplug-in folder.
    pub lua_installed: bool,
    /// Resolved depot -> manifest GID map.
    pub manifest_ids: BTreeMap<String, String>,
    /// Manifest files written or found in depotcache.
    pub manifest_paths: Vec<String>,
    /// Depots that could not be resolved.
    pub missing_depots: Vec<String>,
    /// Number of manifest pins written to the Lua.
    pub pins_written: usize,
    /// Number of decryption keys added to `config.vdf`.
    pub keys_added: usize,
    /// Written ACF path, when enabled.
    pub acf_path: Option<String>,
    /// Generated download plan path.
    pub plan_path: Option<String>,
    /// True when the library folder registered the app.
    pub library_added: bool,
    /// Optional content-download summary when content download ran.
    #[serde(default)]
    pub download: Option<DownloadResult>,
    /// Warning when metadata/library setup succeeded but direct content
    /// download was skipped (for example when manifest mirrors lack the game).
    #[serde(default)]
    pub download_skipped: Option<String>,
}

/// Summary of one plan content download.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DownloadResult {
    /// App id.
    pub app_id: String,
    /// Resolved output directory.
    pub output_dir: String,
    /// Total bytes reported by successful depots.
    pub downloaded_bytes: u64,
    /// Number of completed depots.
    pub completed_depots: usize,
    /// Depot ids that failed.
    pub failed_depots: Vec<u64>,
    /// Number of depots in the plan.
    pub total_depots: usize,
}

/// Desktop service wrapping core add-game and download orchestration.
#[derive(Debug, Clone)]
pub struct AddGameService {
    /// Steam root.
    pub steam_path: PathBuf,
    /// SteaMidra data directory.
    pub data_dir: PathBuf,
}

impl AddGameService {
    /// Creates a service bound to a Steam root and data directory.
    pub fn new(steam_path: impl Into<PathBuf>, data_dir: impl Into<PathBuf>) -> AddGameService {
        AddGameService {
            steam_path: steam_path.into(),
            data_dir: data_dir.into(),
        }
    }

    /// Installs metadata, Lua and manifests and writes the download plan.
    pub fn add_game_with(
        &self,
        request: &AddGameRequest,
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> Result<AddGameResult, String> {
        let source_hubcap_key = match &request.source {
            AddGameSource::Hubcap { key } => Some(key.clone()),
            _ => None,
        };
        let lua_source = match &request.source {
            AddGameSource::Local { path } => AddGameLuaSource::Local(PathBuf::from(path)),
            AddGameSource::Freelua => AddGameLuaSource::Freelua,
            AddGameSource::Ryuu {
                key,
                premium,
                branch,
                file_type,
            } => resolve_ryuu_source(
                &self.data_dir,
                key,
                *premium,
                branch.clone(),
                file_type.clone(),
            )?,
            AddGameSource::Hubcap { key } => AddGameLuaSource::Hubcap { key: key.clone() },
            AddGameSource::Depotbox { key } => AddGameLuaSource::Depotbox { key: key.clone() },
        };
        let options = AddGameOptions {
            steam_path: self.steam_path.clone(),
            app_id: Some(request.app_id.trim().to_string()),
            data_dir: self.data_dir.clone(),
            library_path: request.library_path.as_deref().map(PathBuf::from),
            lua_source,
            game_name: request
                .game_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_string),
            build_id: request
                .build_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string),
            manifest_overrides: request.manifest_overrides.clone(),
            decrypt_manifests: false,
            pin_manifests: request.pin_manifests,
            write_acf: request.write_acf,
            use_hubcap: request.use_hubcap || source_hubcap_key.is_some(),
            hubcap_key: request.hubcap_key.clone().or(source_hubcap_key),
            manifesthub_key: request.manifesthub_key.clone(),
            now_secs: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0),
        };
        let report = core_add_game_with(&options, &AddGameContext { http, log })
            .map_err(|err| err.to_string())?;
        Ok(AddGameResult {
            app_id: report.app_id,
            game_name: report.game_name,
            lua_path: report.lua_path.display().to_string(),
            lua_installed: report.lua_installed,
            manifest_ids: report.manifest_ids,
            manifest_paths: report
                .manifest_paths
                .iter()
                .map(|path| path.display().to_string())
                .collect(),
            missing_depots: report.missing_depots,
            pins_written: report.pins_written,
            keys_added: report.keys_added,
            acf_path: report.acf_path.map(|path| path.display().to_string()),
            plan_path: report.plan_path.map(|path| path.display().to_string()),
            library_added: report.library_added,
            download: None,
            download_skipped: None,
        })
    }

    /// Compares an installed game's ACF build id with Steam appinfo and
    /// refreshes manifests/pins when a newer build is available.
    pub fn check_game_update(
        &self,
        app_id: &str,
        http: &dyn HttpClient,
        cm: Option<&dyn CmClient>,
        log: &dyn Fn(&str),
    ) -> Result<GameUpdateResult, String> {
        let _ = std::fs::create_dir_all(&self.data_dir);
        let cache_path = self.data_dir.join("appinfo_cache.json");
        let cache =
            ApiCache::open(cache_path.clone()).unwrap_or_else(|_| ApiCache::empty(cache_path));
        let provider = GuiUpdateProvider {
            info: SteamInfoProvider::new(Arc::new(cache)),
            http,
            cm,
        };
        self.check_game_update_with_provider(app_id, &provider, http, log)
    }

    /// Update check using an injected app-info provider and HTTP client.
    pub fn check_game_update_with_provider(
        &self,
        app_id: &str,
        provider: &dyn AppInfoProvider,
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> Result<GameUpdateResult, String> {
        let app_id = app_id.trim();
        if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(format!("invalid app id: {app_id}"));
        }
        let acf_path = find_installed_acf(&self.steam_path, app_id)
            .ok_or_else(|| format!("ACF not found for App ID {app_id}"))?;
        let acf_text = std::fs::read_to_string(&acf_path).map_err(|err| err.to_string())?;
        let acf_doc = sff_core::vdf::Vdf::parse(&acf_text).map_err(|err| err.to_string())?;
        let state = acf_doc
            .get_block("AppState")
            .ok_or_else(|| "ACF has no AppState".to_string())?;
        let installed_buildid = state.get_str("buildid").unwrap_or("0").trim().to_string();
        let game_name = state.get_str("name").unwrap_or("").trim().to_string();
        let app_id_num: u64 = app_id
            .parse()
            .map_err(|_| format!("invalid app id: {app_id}"))?;
        let app_data = provider
            .app_info(app_id_num)
            .ok_or_else(|| "Could not retrieve app info from Steam".to_string())?;
        let cm_buildid = app_data
            .get("depots")
            .and_then(|depots| depots.get("branches"))
            .and_then(|branches| branches.get("public"))
            .and_then(|public| public.get("buildid"))
            .and_then(json_text)
            .unwrap_or_default();
        if cm_buildid.is_empty() || cm_buildid == "0" {
            return Err("Could not retrieve buildid from Steam CM".to_string());
        }
        if installed_buildid == cm_buildid {
            let message = format!("Already up to date (build {installed_buildid})");
            log(&format!("[update] {game_name} ({app_id}): {message}"));
            return Ok(GameUpdateResult {
                found: true,
                up_to_date: true,
                updated: false,
                acf_only: false,
                installed_buildid,
                cm_buildid,
                manifests_updated: 0,
                depots_patched: 0,
                lua_pins_written: 0,
                message,
            });
        }
        let saved_lua = self
            .data_dir
            .join("saved_lua")
            .join(format!("{app_id}.lua"));
        if !saved_lua.is_file() {
            let installed_ids: Vec<String> = state
                .get_block("InstalledDepots")
                .map(|depots| {
                    depots
                        .entries()
                        .iter()
                        .map(|(key, _)| key.clone())
                        .collect()
                })
                .unwrap_or_default();
            let mut map: ManifestMap = ManifestMap::new();
            for depot_id in installed_ids {
                if let Some(gid) = public_manifest_gid(&app_data, &depot_id)
                    && !gid.is_empty()
                {
                    map.insert(depot_id, gid);
                }
            }
            if !map.is_empty() {
                patch_acf_depot_manifests(&acf_path, &map).map_err(|err| err.to_string())?;
            }
            let _ = patch_acf_error_state(&acf_path);
            let depots_patched = map.len();
            let message = format!(
                "Patched ACF to build {cm_buildid}. Run Download Games if depotcache manifests are missing."
            );
            log(&format!("[update] {game_name} ({app_id}): {message}"));
            return Ok(GameUpdateResult {
                found: true,
                up_to_date: false,
                updated: true,
                acf_only: true,
                installed_buildid,
                cm_buildid,
                manifests_updated: 0,
                depots_patched,
                lua_pins_written: 0,
                message,
            });
        }
        let raw = std::fs::read_to_string(&saved_lua).map_err(|err| err.to_string())?;
        let parsed = parse_lua_contents(&raw, Some(&saved_lua))
            .ok_or_else(|| "Failed to parse saved .lua file".to_string())?;
        let _ = install_lua_to_steam(&self.steam_path, app_id, &saved_lua);
        let keyed: Vec<(String, String)> = parsed
            .depots
            .iter()
            .filter(|pair| !pair.key.is_empty())
            .map(|pair| (pair.depot_id.clone(), pair.key.clone()))
            .collect();
        let staging = self.data_dir.join("manifests");
        let downloading = ManifestDownloader {
            client: http,
            steam_path: &self.steam_path,
            staging_dir: Some(&staging),
            hubcap_key: None,
            manifesthub_key: None,
            use_hubcap: false,
        };
        let resolved = downloading.get_manifest_ids(
            app_id_num,
            &keyed,
            &app_data,
            provider,
            &BTreeMap::new(),
            false,
            true,
        );
        let mut items = Vec::new();
        for (depot_id, manifest_id) in &resolved {
            let dec_key = keyed
                .iter()
                .find(|(depot, _)| depot == depot_id)
                .map(|(_, key)| key.clone())
                .unwrap_or_default();
            items.push(DownloadItem {
                depot_id: depot_id.clone(),
                manifest_id: manifest_id.clone(),
                dec_key,
            });
        }
        let paths = if items.is_empty() {
            Vec::new()
        } else {
            downloading.download_manifests(&items, false)
        };
        let mut manifest_map: ManifestMap = ManifestMap::new();
        for path in &paths {
            if let Some((depot_id, manifest_id)) = detect_manifest_appid_and_gid(path) {
                manifest_map.insert(depot_id, manifest_id);
            }
        }
        let depots_patched = manifest_map.len();
        if !manifest_map.is_empty() {
            patch_acf_depot_manifests(&acf_path, &manifest_map).map_err(|err| err.to_string())?;
            let _ = patch_acf_error_state(&acf_path);
        }
        let pins_written = if manifest_map.is_empty() {
            0
        } else {
            let pins: Vec<(String, String)> = manifest_map
                .iter()
                .map(|(depot, gid)| (depot.clone(), gid.clone()))
                .collect();
            let written = write_manifest_pins_to_lua(&saved_lua, &pins);
            if written > 0 {
                let _ = install_lua_to_steam(&self.steam_path, app_id, &saved_lua);
            }
            written
        };
        let message = format!("Updated to build {cm_buildid}");
        log(&format!("[update] {game_name} ({app_id}): {message}"));
        Ok(GameUpdateResult {
            found: true,
            up_to_date: false,
            updated: true,
            acf_only: false,
            installed_buildid,
            cm_buildid,
            manifests_updated: manifest_map.len(),
            depots_patched,
            lua_pins_written: pins_written,
            message,
        })
    }

    /// Refreshes manifests for installed AppList games that have a saved Lua.
    pub fn update_manifests_with(
        &self,
        updater: &dyn Fn(&str, &Path) -> Result<(), String>,
        log: &dyn Fn(&str),
    ) -> ManifestUpdateReport {
        let settings = crate::SettingsService::new(&self.data_dir);
        let excludes: Vec<String> = settings
            .get_value("manifest_update_excludes")
            .unwrap_or_default()
            .split(',')
            .map(|item| item.trim().to_string())
            .filter(|item| !item.is_empty())
            .collect();
        let applist: std::collections::BTreeSet<String> = lumacore::get_local_ids(&self.steam_path)
            .into_iter()
            .map(|id| id.to_string())
            .collect();
        let mut libraries = steam_libs(&self.steam_path).unwrap_or_default();
        if libraries.is_empty() && !self.steam_path.as_os_str().is_empty() {
            libraries.push(self.steam_path.clone());
        }
        let mut acf_files: Vec<PathBuf> = Vec::new();
        for library in libraries {
            let steamapps = library.join("steamapps");
            let Ok(entries) = std::fs::read_dir(&steamapps) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if name.starts_with("appmanifest_") && name.ends_with(".acf") {
                    acf_files.push(path);
                }
            }
        }
        acf_files.sort();
        let mut report = ManifestUpdateReport {
            updated: 0,
            skipped: 0,
            failed: Vec::new(),
        };
        let mut seen = std::collections::BTreeSet::new();
        for acf_path in acf_files {
            let Ok(text) = std::fs::read_to_string(&acf_path) else {
                continue;
            };
            let Ok(acf) = Acf::parse(&text) else {
                continue;
            };
            let Some(app_id) = acf.app_id().map(|id| id.to_string()) else {
                continue;
            };
            if !seen.insert(app_id.clone()) || !applist.contains(&app_id) {
                continue;
            }
            let game_name = acf.name().unwrap_or("").to_string();
            if excludes.iter().any(|excluded| excluded == &app_id) {
                log(&format!(
                    "[manifest] Skipping {game_name} ({app_id}) — excluded from updates"
                ));
                report.skipped += 1;
                continue;
            }
            let saved_lua = self
                .data_dir
                .join("saved_lua")
                .join(format!("{app_id}.lua"));
            if !saved_lua.is_file() {
                log(&format!(
                    "[manifest] Skipping {game_name} ({app_id}) — no saved Lua"
                ));
                report.skipped += 1;
                continue;
            }
            log(&format!(
                "[manifest] Updating manifests for {game_name} ({app_id})..."
            ));
            if let Err(error) = updater(&app_id, &saved_lua) {
                log(&format!("[manifest] Failed for {app_id}: {error}"));
                report.failed.push(BatchImportFailure {
                    file: saved_lua.display().to_string(),
                    error,
                });
            } else {
                log(&format!("[manifest] Updated {game_name} ({app_id})"));
                report.updated += 1;
            }
        }
        log(&format!(
            "[manifest] Done: {} updated, {} skipped, {} failed",
            report.updated,
            report.skipped,
            report.failed.len()
        ));
        report
    }

    /// Lists installed AppList games that have a saved Lua file for manifest
    /// updates, sorted by display name.
    pub fn applist_games(&self) -> Vec<AppListGame> {
        let saved_dir = self.data_dir.join("saved_lua");
        let mut libraries = steam_libs(&self.steam_path).unwrap_or_default();
        if libraries.is_empty() && !self.steam_path.as_os_str().is_empty() {
            libraries.push(self.steam_path.clone());
        }
        let mut games = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for library in libraries {
            let steamapps = library.join("steamapps");
            let Ok(entries) = std::fs::read_dir(&steamapps) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if !file_name.starts_with("appmanifest_") || !file_name.ends_with(".acf") {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(acf) = Acf::parse(&text) else {
                    continue;
                };
                let Some(app_id) = acf.app_id().map(|id| id.to_string()) else {
                    continue;
                };
                if !saved_dir.join(format!("{app_id}.lua")).is_file()
                    || !seen.insert(app_id.clone())
                {
                    continue;
                }
                games.push(AppListGame {
                    name: acf.name().unwrap_or("").to_string(),
                    app_id,
                });
            }
        }
        games.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.app_id.cmp(&b.app_id))
        });
        games
    }

    /// Refreshes installed AppList manifests through the add-game pipeline.
    pub fn update_manifests(
        &self,
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> ManifestUpdateReport {
        let updater = |app_id: &str, saved_lua: &Path| -> Result<(), String> {
            let options = AddGameOptions {
                steam_path: self.steam_path.clone(),
                app_id: Some(app_id.to_string()),
                data_dir: self.data_dir.clone(),
                library_path: None,
                lua_source: AddGameLuaSource::Local(saved_lua.to_path_buf()),
                game_name: None,
                build_id: None,
                manifest_overrides: BTreeMap::new(),
                decrypt_manifests: false,
                pin_manifests: true,
                write_acf: true,
                use_hubcap: false,
                hubcap_key: None,
                manifesthub_key: None,
                now_secs: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_secs())
                    .unwrap_or(0),
            };
            core_add_game_with(&options, &AddGameContext { http, log })
                .map(|_| ())
                .map_err(|err| err.to_string())
        };
        self.update_manifests_with(&updater, log)
    }

    /// Walks a folder and returns importable Lua/archive/manifest files sorted.
    pub fn scan_import_folder(folder: &Path) -> Vec<PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            let mut paths: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .collect();
            paths.sort();
            for path in paths {
                if path.is_dir() {
                    walk(&path, out);
                } else if is_importable_file(&path) {
                    out.push(path);
                }
            }
        }
        let mut out = Vec::new();
        if folder.is_dir() {
            walk(folder, &mut out);
        }
        out
    }

    /// Imports local Lua, archive and manifest files in one batch.
    pub fn batch_import_files(
        &self,
        files: &[PathBuf],
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> BatchImportReport {
        let mut succeeded = Vec::new();
        let mut failed = Vec::new();
        let recent = RecentFiles::open(self.data_dir.join("recent_files.json"))
            .unwrap_or_else(|_| RecentFiles::empty(self.data_dir.join("recent_files.json")));
        let total = files.len();
        for (index, file) in files.iter().enumerate() {
            let name = file
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("?");
            log(&format!("[{}/{}] Processing: {name}", index + 1, total));
            if !file.exists() {
                let error = "File not found".to_string();
                log(&format!("File not found: {}", file.display()));
                failed.push(BatchImportFailure {
                    file: file.display().to_string(),
                    error,
                });
                continue;
            }
            match self.import_single_file(file, http, log) {
                Ok((app_id, game_name)) => {
                    log(&format!("Successfully processed: {name} (app {app_id})"));
                    let _ = recent.add(file);
                    succeeded.push(BatchImportSuccess {
                        file: file.display().to_string(),
                        app_id,
                        game_name,
                    });
                }
                Err(error) => {
                    log(&format!("Error processing {name}: {error}"));
                    failed.push(BatchImportFailure {
                        file: file.display().to_string(),
                        error,
                    });
                }
            }
        }
        log(&format!(
            "Batch complete: {} succeeded, {} failed",
            succeeded.len(),
            failed.len()
        ));
        BatchImportReport {
            total,
            succeeded,
            failed,
        }
    }

    fn import_single_file(
        &self,
        file: &Path,
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> Result<(String, String), String> {
        let ext = file
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "lua" | "zip" => self.import_lua_file(file, http, log),
            "rar" | "7z" => {
                let temp = self.extract_archive_to_temp(file, log)?;
                let result = self.import_extracted_dir(&temp, http, log);
                let _ = std::fs::remove_dir_all(&temp);
                result
            }
            "manifest" => self.import_manifest_file(file, log),
            other => Err(format!("unsupported file type: .{other}")),
        }
    }

    fn import_lua_file(
        &self,
        file: &Path,
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> Result<(String, String), String> {
        let options = AddGameOptions {
            steam_path: self.steam_path.clone(),
            app_id: None,
            data_dir: self.data_dir.clone(),
            library_path: None,
            lua_source: AddGameLuaSource::Local(file.to_path_buf()),
            game_name: None,
            build_id: None,
            manifest_overrides: BTreeMap::new(),
            decrypt_manifests: false,
            pin_manifests: true,
            write_acf: true,
            use_hubcap: false,
            hubcap_key: None,
            manifesthub_key: None,
            now_secs: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0),
        };
        let report = core_add_game_with(&options, &AddGameContext { http, log })
            .map_err(|err| err.to_string())?;
        Ok((report.app_id, report.game_name))
    }

    fn extract_archive_to_temp(&self, file: &Path, log: &dyn Fn(&str)) -> Result<PathBuf, String> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dest =
            std::env::temp_dir().join(format!("steamidra_batch_{}_{}", std::process::id(), stamp));
        std::fs::create_dir_all(&dest).map_err(|err| err.to_string())?;
        let which = |name: &str| which_tool(name);
        let run = |args: &[String]| -> Result<bool, String> {
            let Some((program, rest)) = args.split_first() else {
                return Err("empty archiver command".to_string());
            };
            let request = ProcessRequest::new(program.clone()).args(rest);
            let output = run_process(&request).map_err(|err| err.to_string())?;
            Ok(!output.timed_out && output.exit_code == Some(0))
        };
        extract_archive_with_tools(file, &dest, None, &which, &run, log)
            .map_err(|err| err.to_string())?;
        Ok(dest)
    }

    fn import_extracted_dir(
        &self,
        dir: &Path,
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> Result<(String, String), String> {
        let files = Self::scan_import_folder(dir);
        let file = files
            .iter()
            .find(|path| {
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("lua"))
            })
            .or_else(|| files.first())
            .ok_or_else(|| "no .lua file found in archive".to_string())?;
        self.import_single_file(file, http, log)
    }

    fn import_manifest_file(
        &self,
        file: &Path,
        log: &dyn Fn(&str),
    ) -> Result<(String, String), String> {
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "invalid manifest filename".to_string())?;
        let stem = name
            .strip_suffix(".manifest")
            .or_else(|| name.strip_suffix(".MANIFEST"))
            .ok_or_else(|| "manifest filename must end with .manifest".to_string())?;
        let Some((depot, manifest)) = stem.split_once('_') else {
            return Err("manifest filename must be <depot>_<id>.manifest".to_string());
        };
        if depot.is_empty()
            || !depot.chars().all(|ch| ch.is_ascii_digit())
            || manifest.is_empty()
            || !manifest.chars().all(|ch| ch.is_ascii_hexdigit())
        {
            return Err("manifest filename must be <depot>_<id>.manifest".to_string());
        }
        if !verify_manifest_magic(file) {
            return Err("manifest magic header is invalid".to_string());
        }
        let depotcache = self.steam_path.join("depotcache");
        std::fs::create_dir_all(&depotcache).map_err(|err| err.to_string())?;
        let dest = depotcache.join(name);
        std::fs::copy(file, &dest).map_err(|err| err.to_string())?;
        log(&format!("Staged manifest in depotcache: {name}"));
        Ok((depot.to_string(), String::new()))
    }

    /// Runs a Store direct download (library registration or native content)
    /// through an injected downloader.
    pub fn store_download_with_downloader(
        &self,
        request: &StoreDownloadRequest,
        http: &dyn HttpClient,
        downloader: &dyn DepotContentDownloader,
        cancel: &(dyn Fn() -> bool + Sync),
        progress: &(dyn Fn(PlanDownloadProgress) + Sync),
        log: &dyn Fn(&str),
    ) -> Result<StoreDownloadOutcome, String> {
        let app_id = request.app_id.trim();
        if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(format!("invalid app id: {app_id}"));
        }
        let mode = request.mode.trim().to_ascii_lowercase();
        if !matches!(mode.as_str(), "library" | "native") {
            return Err(format!("unknown download mode: {}", request.mode));
        }
        if let Some(folder) = request
            .manifest_folder
            .as_deref()
            .map(str::trim)
            .filter(|folder| !folder.is_empty())
        {
            self.stage_manifest_folder(Path::new(folder), log);
        }
        let native = mode == "native";
        let libraries = steam_libs(&self.steam_path).unwrap_or_default();
        let requested_destination = request
            .destination
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        let destination = requested_destination.unwrap_or_else(|| self.steam_path.clone());
        let destination_is_steam_root = same_path(&self.steam_path, &destination);
        let destination_is_library = destination_is_steam_root
            || libraries
                .iter()
                .any(|library| same_path(library, &destination))
            || destination.join("steamapps").is_dir();
        let (dest_is_library, library_path, output_root, write_acf, destination) = if !native {
            if destination_is_steam_root {
                (true, None, None, true, None)
            } else {
                (
                    true,
                    Some(destination.clone()),
                    Some(destination.join("steamapps").join("common")),
                    true,
                    Some(destination.display().to_string()),
                )
            }
        } else if destination_is_library {
            let library_path = if destination_is_steam_root {
                None
            } else {
                Some(destination.clone())
            };
            let output_root = destination.join("steamapps").join("common");
            (
                true,
                library_path,
                Some(output_root),
                true,
                Some(destination.display().to_string()),
            )
        } else {
            (
                false,
                None,
                Some(destination.clone()),
                false,
                Some(destination.display().to_string()),
            )
        };
        let settings = crate::SettingsService::new(&self.data_dir);
        let configured_key = |key: &str| {
            settings
                .get_value(key)
                .ok()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let mut source = request.source.clone();
        match &mut source {
            AddGameSource::Hubcap { key } if key.trim().is_empty() => {
                *key = configured_key("morrenus_key")
                    .ok_or_else(|| "Hubcap API key is not configured in Settings.".to_string())?;
            }
            AddGameSource::Depotbox { key } if key.trim().is_empty() => {
                *key = configured_key("depotbox_key")
                    .ok_or_else(|| "DepotBox API key is not configured in Settings.".to_string())?;
            }
            _ => {}
        }
        let source_hubcap_key = match &source {
            AddGameSource::Hubcap { key } => Some(key.clone()),
            _ => None,
        };
        let added_request = AddGameRequest {
            app_id: app_id.to_string(),
            game_name: request.game_name.clone(),
            source,
            library_path: library_path.map(|path| path.display().to_string()),
            build_id: None,
            manifest_overrides: BTreeMap::new(),
            pin_manifests: true,
            write_acf,
            use_hubcap: source_hubcap_key.is_some(),
            hubcap_key: source_hubcap_key,
            manifesthub_key: None,
            download_content: false,
            use_cm: request.use_cm,
            output_root: output_root.as_ref().map(|path| path.display().to_string()),
        };
        let added = self.add_game_with(&added_request, http, log)?;
        if !native {
            let message = match &destination {
                Some(path) => format!(
                    "Added to your Steam library at {path} — install the game through Steam."
                ),
                None => "Added to your Steam library — install the game through Steam.".to_string(),
            };
            return Ok(StoreDownloadOutcome {
                message,
                added,
                download: None,
                destination,
                dest_is_library: true,
                plan_depots: Vec::new(),
            });
        }
        let plan_file = added
            .plan_path
            .as_deref()
            .map(PathBuf::from)
            .filter(|path| path.is_file())
            .ok_or_else(|| {
                "No manifest IDs available for any depot. Pick another source or add local manifests."
                    .to_string()
            })?;
        let mut plan = DownloadPlan::load(&plan_file)?;
        let target_os = {
            let trimmed = request.target_os.trim().to_ascii_lowercase();
            if trimmed.is_empty() {
                "all".to_string()
            } else {
                trimmed
            }
        };
        if target_os == "custom" {
            let allowed: std::collections::BTreeSet<String> = request
                .custom_depots
                .iter()
                .map(|id| id.trim().to_string())
                .filter(|id| !id.is_empty())
                .collect();
            if allowed.is_empty() {
                return Err("Tick at least one depot for a custom download.".to_string());
            }
            plan.depots
                .retain(|depot| allowed.contains(&depot.depot_id.to_string()));
            if plan.depots.is_empty() {
                return Err(
                    "None of the selected depots exist in this app's download plan.".to_string(),
                );
            }
        } else if matches!(target_os.as_str(), "windows" | "linux") {
            let cache_path = self.data_dir.join("appinfo_cache.json");
            let cache =
                ApiCache::open(cache_path.clone()).unwrap_or_else(|_| ApiCache::empty(cache_path));
            let provider = SteamInfoProvider::new(Arc::new(cache));
            let info =
                provider.get_single_app_info_http_only(http, app_id.parse::<u64>().unwrap_or(0));
            let ids: Vec<i64> = plan
                .depots
                .iter()
                .filter_map(|depot| i64::try_from(depot.depot_id).ok())
                .collect();
            let allowed =
                sff_core::depot_downloader::filter_depots_by_os(&ids, &info, log, Some(&target_os));
            let allowed: std::collections::BTreeSet<u64> = allowed
                .into_iter()
                .filter_map(|id| u64::try_from(id).ok())
                .collect();
            plan.depots
                .retain(|depot| allowed.contains(&depot.depot_id));
            if plan.depots.is_empty() {
                return Err(format!("No depots match target OS '{target_os}'."));
            }
        }
        for depot in &mut plan.depots {
            let id = depot.depot_id.to_string();
            depot.os_filter = if target_os == "custom" {
                "all".to_string()
            } else {
                target_os.clone()
            };
            if let Some(files) = request.file_filters.get(&id) {
                depot.include_dirs = files.clone();
            }
        }
        let plan_depots: Vec<u64> = plan.depots.iter().map(|depot| depot.depot_id).collect();
        plan.save(&plan_file)?;
        let download = self.download_game_with_downloader(
            app_id,
            output_root.as_deref(),
            downloader,
            cancel,
            progress,
            log,
        )?;
        let message = if download.failed_depots.is_empty() {
            format!(
                "Downloaded {} of {} depot(s) to {}",
                download.completed_depots, download.total_depots, download.output_dir
            )
        } else {
            format!(
                "Downloaded {} of {} depot(s); failed: {:?}",
                download.completed_depots, download.total_depots, download.failed_depots
            )
        };
        Ok(StoreDownloadOutcome {
            added,
            download: Some(download),
            destination,
            dest_is_library,
            plan_depots,
            message,
        })
    }

    fn stage_manifest_folder(&self, folder: &Path, log: &dyn Fn(&str)) {
        if !folder.is_dir() {
            log(&format!("Manifest folder not found: {}", folder.display()));
            return;
        }
        let depotcache = self.steam_path.join("depotcache");
        let staging = self.data_dir.join("manifests");
        let _ = std::fs::create_dir_all(&depotcache);
        let _ = std::fs::create_dir_all(&staging);
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        let mut copied = 0usize;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("manifest"))
            {
                continue;
            }
            let Some(name) = path.file_name() else {
                continue;
            };
            if std::fs::copy(&path, depotcache.join(name)).is_ok() {
                let _ = std::fs::copy(&path, staging.join(name));
                copied += 1;
            }
        }
        log(&format!("Staged {copied} local manifest file(s)"));
    }

    /// Downloads the persisted plan for `app_id` through `downloader`.
    pub fn download_game_with_downloader(
        &self,
        app_id: &str,
        output_root: Option<&Path>,
        downloader: &dyn DepotContentDownloader,
        cancel: &(dyn Fn() -> bool + Sync),
        progress: &(dyn Fn(PlanDownloadProgress) + Sync),
        log: &dyn Fn(&str),
    ) -> Result<DownloadResult, String> {
        let app_id = app_id.trim();
        let plan_file = plan_path(&self.data_dir.join("plans"), app_id);
        let plan = DownloadPlan::load(&plan_file)?;
        let output_root = output_root
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.steam_path.join("steamapps").join("common"));
        let report = download_plan_content_with_hooks(
            &plan,
            &output_root,
            app_id,
            downloader,
            cancel,
            progress,
            log,
        )
        .map_err(|err| err.to_string())?;
        Ok(DownloadResult {
            app_id: app_id.to_string(),
            output_dir: report.output_dir.display().to_string(),
            downloaded_bytes: report.downloaded_bytes,
            completed_depots: report.completed_depots,
            failed_depots: report.failed_depots,
            total_depots: plan.depots.len(),
        })
    }

    /// Records a native download outcome in the persistent history file.
    pub fn record_download_history(
        &self,
        app_id: &str,
        game_name: &str,
        mode: &str,
        result: Result<&DownloadResult, &str>,
    ) -> Result<(), String> {
        let name = if game_name.trim().is_empty() {
            format!("App {}", app_id.trim())
        } else {
            game_name.to_string()
        };
        let entry = match result {
            Ok(download) => {
                let failed = !download.failed_depots.is_empty();
                DownloadHistoryItem {
                    app_id: app_id.trim().to_string(),
                    name,
                    status: if failed { "failed" } else { "completed" }.to_string(),
                    mode: mode.to_string(),
                    size: download.downloaded_bytes,
                    dest_path: download.output_dir.clone(),
                    error: if failed {
                        format!("{} depot(s) failed", download.failed_depots.len())
                    } else {
                        String::new()
                    },
                    timestamp: 0.0,
                }
            }
            Err(err) => DownloadHistoryItem {
                app_id: app_id.trim().to_string(),
                name,
                status: "failed".to_string(),
                mode: mode.to_string(),
                size: 0,
                dest_path: String::new(),
                error: err.to_string(),
                timestamp: 0.0,
            },
        };
        DownloadHistoryService::new(&self.data_dir).record(&entry)
    }

    /// Downloads the persisted plan for `app_id` using the native CDN downloader.
    pub fn download_game_with(
        &self,
        app_id: &str,
        output_root: Option<&Path>,
        use_cm: bool,
        cancel: &(dyn Fn() -> bool + Sync),
        progress: &(dyn Fn(PlanDownloadProgress) + Sync),
        log: &dyn Fn(&str),
    ) -> Result<DownloadResult, String> {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let cm_credentials = if use_cm {
            match SteamCmClient::connect(Duration::from_secs(20)) {
                Ok(client) => {
                    log("[download] Steam CM connected for manifest request codes and CDN tokens");
                    Some(
                        CachedCmCredentials::new(
                            Box::new(client),
                            Box::new(|| {
                                SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .map(|duration| duration.as_secs())
                                    .unwrap_or(0)
                            }),
                        )
                        .with_log(log),
                    )
                }
                Err(err) => {
                    log(&format!(
                        "[download] Steam CM unavailable ({err}); continuing without CM credentials"
                    ));
                    None
                }
            }
        } else {
            log("[download] Steam CM disabled");
            None
        };
        let session = SteamCdnSession::new(&http, 0)
            .with_max_servers(20)
            .with_probing(true);
        let session = match cm_credentials.as_ref() {
            Some(credentials) => session.with_credentials(credentials),
            None => session,
        };
        let downloader = NativeDepotDownloader {
            http: &http,
            cdn: &session,
            max_workers: 0,
            max_hosts: 0,
            throttle_rate: 0,
            retry_base_delay_ms: 250,
        };
        self.download_game_with_downloader(app_id, output_root, &downloader, cancel, progress, log)
    }
}

struct GuiUpdateProvider<'a> {
    info: SteamInfoProvider,
    http: &'a dyn HttpClient,
    cm: Option<&'a dyn CmClient>,
}

impl AppInfoProvider for GuiUpdateProvider<'_> {
    fn apps_info(&self, app_ids: &[u64]) -> std::collections::HashMap<u64, serde_json::Value> {
        let sleep = |seconds: u64| std::thread::sleep(Duration::from_secs(seconds));
        self.info
            .get_app_info(self.http, self.cm, app_ids, false, &sleep)
            .into_iter()
            .collect()
    }

    fn app_info(&self, app_id: u64) -> Option<serde_json::Value> {
        let sleep = |seconds: u64| std::thread::sleep(Duration::from_secs(seconds));
        let value = self
            .info
            .get_single_app_info(self.http, self.cm, app_id, false, &sleep);
        if value.as_object().is_some_and(|object| !object.is_empty()) {
            Some(value)
        } else {
            None
        }
    }
}

fn same_path(left: &Path, right: &Path) -> bool {
    if let (Ok(left), Ok(right)) = (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
        return left == right;
    }
    let normalize = |path: &Path| {
        path.to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_ascii_lowercase()
    };
    normalize(left) == normalize(right)
}

fn find_installed_acf(steam_path: &Path, app_id: &str) -> Option<PathBuf> {
    let mut libraries = steam_libs(steam_path).unwrap_or_default();
    if !libraries.contains(&steam_path.to_path_buf()) {
        libraries.insert(0, steam_path.to_path_buf());
    }
    for library in libraries {
        let candidate = library
            .join("steamapps")
            .join(format!("appmanifest_{app_id}.acf"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn json_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.trim().to_string()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn public_manifest_gid(app_data: &serde_json::Value, depot_id: &str) -> Option<String> {
    app_data
        .get("depots")?
        .get(depot_id)?
        .get("manifests")?
        .get("public")?
        .get("gid")
        .and_then(json_text)
}
