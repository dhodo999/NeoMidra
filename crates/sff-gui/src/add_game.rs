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
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sff_core::acf::Acf;
use sff_core::add_game::{
    AddGameContext, AddGameLuaSource, AddGameOptions, add_game_with as core_add_game_with,
};
use sff_core::archive::extract_archive_with_tools;
use sff_core::cdn_session::SteamCdnSession;
use sff_core::download_plan::{DownloadPlan, plan_path};
use sff_core::game_content::{
    DepotContentDownloader, NativeDepotDownloader, PlanDownloadProgress,
    download_plan_content_with_hooks,
};
use sff_core::http::{HttpClient, ReqwestClient};
use sff_core::integrity::verify_manifest_magic;
use sff_core::library::steam_libs;
use sff_core::lumacore;
use sff_core::online_fix::which as which_tool;
use sff_core::process_runner::{ProcessRequest, run_process};
use sff_core::recent_files::RecentFiles;
use sff_core::steam_cm::{CachedCmCredentials, SteamCmClient};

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
            } => AddGameLuaSource::Ryuu {
                key: key.clone(),
                premium: *premium,
                branch: branch.clone(),
                file_type: file_type.clone(),
            },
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
