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

//! Desktop Store depot picker and file-tree service.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use sff_core::cache::ApiCache;
use sff_core::cdn_session::SteamCdnSession;
use sff_core::downloader::ManifestDownloader;
pub use sff_core::endpoints::AppBranch;
use sff_core::filetree::{FileEntry, build_file_tree};
use sff_core::game_content::{DepotContentDownloader, NativeDepotDownloader, PlanDownloadProgress};
use sff_core::http::HttpClient;
use sff_core::lua_manager::parse_lua_contents;
use sff_core::lua_provider::load_local_provider_keys;
use sff_core::manifest::parse_manifest;
use sff_core::steam_client::SteamInfoProvider;
use sff_core::steam_cm::{CachedCmCredentials, SteamCmClient};

use crate::{
    AddGameService, AddGameSource, SettingsService, StoreDownloadOutcome, StoreDownloadRequest,
};

/// One depot row shown by the Store depot picker.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AppDepot {
    /// Depot id.
    pub id: String,
    /// Depot display name.
    pub name: String,
    /// OS list from appinfo.
    pub oslist: String,
    /// Depot language from appinfo.
    pub language: String,
    /// Largest known manifest size in bytes.
    pub size: u64,
}

/// App depots response for the Store depot picker.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AppDepotList {
    /// App display name.
    pub name: String,
    /// Sorted depots.
    pub depots: Vec<AppDepot>,
}

/// Depot file-tree response for the depot file picker.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DepotFiletreeResult {
    /// Requested depot id.
    pub depot_id: String,
    /// True when the manifest was resolved and decoded.
    pub ok: bool,
    /// Resolved manifest GID.
    pub gid: String,
    /// File tree root when `ok`.
    pub tree: Option<Value>,
    /// Error message when not `ok`.
    pub error: String,
}

/// Depot picker service bound to a Steam root and data directory.
#[derive(Debug, Clone)]
pub struct StoreDownloadService {
    /// Steam installation root.
    pub steam_path: PathBuf,
    /// SteaMidra data directory.
    pub data_dir: PathBuf,
}

impl StoreDownloadService {
    /// Creates a service bound to a Steam root and data directory.
    pub fn new(
        steam_path: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
    ) -> StoreDownloadService {
        StoreDownloadService {
            steam_path: steam_path.into(),
            data_dir: data_dir.into(),
        }
    }

    /// Runs a Store direct download with an injected content downloader.
    pub fn store_download_with_downloader(
        &self,
        request: &StoreDownloadRequest,
        http: &dyn HttpClient,
        downloader: &dyn DepotContentDownloader,
        cancel: &(dyn Fn() -> bool + Sync),
        progress: &(dyn Fn(PlanDownloadProgress) + Sync),
        log: &dyn Fn(&str),
    ) -> Result<StoreDownloadOutcome, String> {
        let add_service = AddGameService::new(&self.steam_path, &self.data_dir);
        let result = add_service
            .store_download_with_downloader(request, http, downloader, cancel, progress, log);
        if request.mode.trim().eq_ignore_ascii_case("native") {
            let source = match &request.source {
                AddGameSource::Local { .. } => "local",
                AddGameSource::Hubcap { .. } => "hubcap",
                AddGameSource::Depotbox { .. } => "depotbox",
                AddGameSource::Ryuu { .. } => "ryuu",
                AddGameSource::Freelua => "freelua",
            };
            let game_name = request
                .game_name
                .clone()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| format!("App {}", request.app_id));
            let recorded = match &result {
                Ok(outcome) => match &outcome.download {
                    Some(download) => add_service.record_download_history(
                        &request.app_id,
                        &game_name,
                        source,
                        Ok(download),
                    ),
                    None => Ok(()),
                },
                Err(err) => add_service.record_download_history(
                    &request.app_id,
                    &game_name,
                    source,
                    Err(err),
                ),
            };
            if let Err(err) = recorded {
                log(&format!(
                    "[history] Could not record {}: {err}",
                    request.app_id
                ));
            }
        }
        result
    }

    /// Runs a Store direct download with the real native CDN downloader.
    pub fn store_download(
        &self,
        request: &StoreDownloadRequest,
        http: &dyn HttpClient,
        cancel: &(dyn Fn() -> bool + Sync),
        progress: &(dyn Fn(PlanDownloadProgress) + Sync),
        log: &dyn Fn(&str),
    ) -> Result<StoreDownloadOutcome, String> {
        let cm_credentials = if request.use_cm {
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
        let session = SteamCdnSession::new(http, 0)
            .with_max_servers(20)
            .with_probing(true);
        let session = match cm_credentials.as_ref() {
            Some(credentials) => session.with_credentials(credentials),
            None => session,
        };
        let downloader = NativeDepotDownloader {
            http,
            cdn: &session,
            max_workers: 0,
            max_hosts: 0,
            throttle_rate: 0,
            retry_base_delay_ms: 250,
        };
        self.store_download_with_downloader(request, http, &downloader, cancel, progress, log)
    }

    fn app_info(&self, app_id: u64, http: &dyn HttpClient) -> Value {
        let cache_path = self.data_dir.join("appinfo_cache.json");
        let cache =
            ApiCache::open(cache_path.clone()).unwrap_or_else(|_| ApiCache::empty(cache_path));
        let provider = SteamInfoProvider::new(Arc::new(cache));
        provider.get_single_app_info_http_only(http, app_id)
    }

    /// Lists supported OS tags for an app (`windows`, `linux`, `macos`).
    pub fn app_platforms(&self, app_id: &str, http: &dyn HttpClient) -> Vec<String> {
        let Ok(aid) = app_id.trim().parse::<i64>() else {
            return Vec::new();
        };
        sff_core::steam_store::fetch_store_platforms_batch(http, &[aid])
            .remove(&aid)
            .unwrap_or_default()
    }

    /// Lists Steam branches for an app from the appinfo cache/HTTP mirror.
    pub fn app_branches(
        &self,
        app_id: &str,
        http: &dyn HttpClient,
        force_refresh: bool,
    ) -> Vec<AppBranch> {
        let Ok(aid) = app_id.trim().parse::<u64>() else {
            return Vec::new();
        };
        let cache_path = self.data_dir.join("appinfo_cache.json");
        let cache =
            ApiCache::open(cache_path.clone()).unwrap_or_else(|_| ApiCache::empty(cache_path));
        let provider = SteamInfoProvider::new(Arc::new(cache));
        if force_refresh {
            provider.invalidate_app(aid);
        }
        let info = provider.get_single_app_info_http_only(http, aid);
        sff_core::endpoints::parse_app_branches(&info)
    }

    /// Lists app depots ordered by OS, language and depot id.
    pub fn app_depots(&self, app_id: &str, http: &dyn HttpClient) -> AppDepotList {
        let empty = AppDepotList {
            name: String::new(),
            depots: Vec::new(),
        };
        let Ok(aid) = app_id.trim().parse::<u64>() else {
            return empty;
        };
        let info = self.app_info(aid, http);
        let name = info
            .get("common")
            .and_then(Value::as_object)
            .and_then(|common| common.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let Some(depots) = info.get("depots").and_then(Value::as_object) else {
            return AppDepotList {
                name,
                depots: Vec::new(),
            };
        };
        let mut out = Vec::new();
        for (depot_id, meta) in depots {
            if depot_id.is_empty() || !depot_id.bytes().all(|byte| byte.is_ascii_digit()) {
                continue;
            }
            let Some(meta) = meta.as_object() else {
                continue;
            };
            if meta.get("depotfromapp").and_then(Value::as_str) == Some("228980") {
                continue;
            }
            let config = meta.get("config").and_then(Value::as_object);
            let oslist = config
                .and_then(|config| config.get("oslist"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let language = config
                .and_then(|config| config.get("language"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let mut size = 0u64;
            if let Some(manifests) = meta.get("manifests").and_then(Value::as_object) {
                for manifest in manifests.values() {
                    let value = manifest
                        .get("size")
                        .and_then(|size| {
                            size.as_u64()
                                .or_else(|| size.as_str().and_then(|text| text.trim().parse().ok()))
                        })
                        .unwrap_or(0);
                    size = size.max(value);
                }
            }
            out.push(AppDepot {
                id: depot_id.clone(),
                name: meta
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                oslist,
                language,
                size,
            });
        }
        out.sort_by(|left, right| {
            let left_key = depot_sort_key(left);
            let right_key = depot_sort_key(right);
            left_key.cmp(&right_key)
        });
        AppDepotList { name, depots: out }
    }

    /// Resolves a depot manifest and returns its folder/file tree.
    pub fn depot_filetree(
        &self,
        app_id: &str,
        depot_id: &str,
        lua_path: &str,
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> DepotFiletreeResult {
        let app_id = app_id.trim();
        let depot_id = depot_id.trim();
        let fail = |gid: &str, error: &str| DepotFiletreeResult {
            depot_id: depot_id.to_string(),
            ok: false,
            gid: gid.to_string(),
            tree: None,
            error: error.to_string(),
        };
        if app_id.is_empty()
            || !app_id.bytes().all(|byte| byte.is_ascii_digit())
            || depot_id.is_empty()
            || !depot_id.bytes().all(|byte| byte.is_ascii_digit())
        {
            return fail("", "Invalid App or Depot ID.");
        }
        let (mut key, mut gid) = self.local_lua_key_gid(app_id, depot_id, lua_path);
        if key.is_empty() {
            let local_keys = load_local_provider_keys(&self.data_dir, &|_| {});
            key = local_keys.get(depot_id).cloned().unwrap_or_default();
        }
        if key.is_empty() {
            return fail(
                &gid,
                "No decryption key could be resolved for this depot. Add the game once so its Lua/manifests are cached.",
            );
        }
        let staging = self.data_dir.join("manifests");
        let settings = SettingsService::new(&self.data_dir);
        let hubcap_key = settings
            .get_value("morrenus_key")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let downloader = ManifestDownloader {
            client: http,
            steam_path: &self.steam_path,
            staging_dir: Some(&staging),
            hubcap_key: hubcap_key.as_deref(),
            manifesthub_key: None,
            use_hubcap: false,
        };
        if gid.is_empty()
            && let Some((found, _)) = downloader.find_latest_local_manifest_id(depot_id)
        {
            gid = found;
        }
        if gid.is_empty() {
            let aid = app_id.parse::<u64>().unwrap_or(0);
            let info = self.app_info(aid, http);
            gid = info
                .get("depots")
                .and_then(|depots| depots.get(depot_id))
                .and_then(|depot| depot.get("manifests"))
                .and_then(|manifests| manifests.get("public"))
                .and_then(|public| public.get("gid"))
                .and_then(|value| match value {
                    Value::String(text) => Some(text.trim().to_string()),
                    Value::Number(number) => Some(number.to_string()),
                    _ => None,
                })
                .unwrap_or_default();
        }
        if gid.is_empty() || !gid.bytes().all(|byte| byte.is_ascii_digit()) {
            return fail("", "No manifest version could be resolved for this depot.");
        }
        let mut raw = downloader
            .find_exact_local_manifest(depot_id, &gid)
            .and_then(|path| std::fs::read(path).ok());
        if raw.is_none() {
            log(&format!(
                "[depot-files] Manifest {depot_id}_{gid} not cached; trying mirrors"
            ));
            raw = downloader
                .try_luastools(depot_id, &gid)
                .or_else(|| downloader.try_github_manifest_bytes(depot_id, &gid))
                .or_else(|| downloader.try_hubcap_generate(depot_id, &gid));
        }
        let Some(raw) = raw else {
            return fail(
                &gid,
                "The manifest file isn't cached for this depot yet and mirrors didn't return it. Start a download once so the manifest is cached, then reopen the file list.",
            );
        };
        if let Some(written) =
            downloader.write_manifest_to_depotcache(&raw, depot_id, &gid, false, &key)
        {
            let _ = std::fs::create_dir_all(&staging);
            let staged = staging.join(format!("{depot_id}_{gid}.manifest"));
            if !staged.exists() {
                let _ = std::fs::copy(&written, &staged);
            }
        }
        let Some(key_bytes) = parse_key(&key) else {
            return fail(&gid, "Depot key is not valid hex.");
        };
        let manifest = match parse_manifest(&raw) {
            Ok(manifest) => manifest,
            Err(err) => return fail(&gid, &format!("Manifest could not be parsed ({err}).")),
        };
        let mappings = match manifest.mappings(Some(&key_bytes)) {
            Ok(mappings) => mappings,
            Err(err) => {
                return fail(
                    &gid,
                    &format!(
                        "Manifest could not be decrypted ({err}). The depot key may be wrong."
                    ),
                );
            }
        };
        let entries: Vec<FileEntry> = mappings.iter().map(|row| row.to_file_entry()).collect();
        let tree = build_file_tree(&entries).to_json();
        DepotFiletreeResult {
            depot_id: depot_id.to_string(),
            ok: true,
            gid,
            tree: Some(tree),
            error: String::new(),
        }
    }

    fn local_lua_key_gid(&self, app_id: &str, depot_id: &str, lua_path: &str) -> (String, String) {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if !lua_path.trim().is_empty() {
            candidates.push(PathBuf::from(lua_path.trim()));
        }
        candidates.push(
            self.steam_path
                .join("config")
                .join("stplug-in")
                .join(format!("{app_id}.lua")),
        );
        candidates.push(
            self.data_dir
                .join("saved_lua")
                .join(format!("{app_id}.lua")),
        );
        for candidate in candidates {
            let Ok(text) = std::fs::read_to_string(&candidate) else {
                continue;
            };
            let Some(parsed) = parse_lua_contents(&text, Some(&candidate)) else {
                continue;
            };
            let Some(pair) = parsed
                .depots
                .iter()
                .find(|pair| pair.depot_id == depot_id && !pair.key.is_empty())
            else {
                continue;
            };
            let gid = parsed
                .manifest_overrides
                .get(depot_id)
                .cloned()
                .unwrap_or_default();
            return (pair.key.clone(), gid);
        }
        (String::new(), String::new())
    }
}

fn depot_sort_key(depot: &AppDepot) -> (u8, u8, String, u64) {
    let os = depot.oslist.to_lowercase();
    let os_priority = if os == "windows" {
        1
    } else if os == "linux" {
        2
    } else if os.contains("all") {
        3
    } else if matches!(os.as_str(), "macosx" | "macos") {
        5
    } else {
        4
    };
    let description = depot.name.to_lowercase();
    let language = depot.language.to_lowercase();
    let (lang_priority, lang_key) = if description.contains("english") || language.is_empty() {
        (
            1,
            if language.is_empty() {
                "english".to_string()
            } else {
                language
            },
        )
    } else if description.contains("japanese") {
        (2, "japanese".to_string())
    } else {
        (3, language)
    };
    let id = depot.id.parse::<u64>().unwrap_or(0);
    (os_priority, lang_priority, lang_key, id)
}

fn parse_key(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let value = |byte: u8| -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    };
    let mut key = [0u8; 32];
    for (index, slot) in key.iter_mut().enumerate() {
        *slot = (value(bytes[index * 2])? << 4) | value(bytes[index * 2 + 1])?;
    }
    Some(key)
}
