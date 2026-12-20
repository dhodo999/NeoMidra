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

//! Desktop Store browsing service.
//!
//! Searches and browses the cached SteamTools metadata catalog, falls back to
//! the Hubcap API when a key is connected, and resolves typed app ids through
//! the public Steam Store API.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::Value;

use sff_core::http::HttpClient;
use sff_core::steam_store::{
    StoreItemInfo, fetch_store_items_batch, get_app_details, load_official_items_cache,
    save_official_items_cache, search_store,
};
use sff_core::store_browser::{GameInfo, StoreApiClient, validate_api_key};
use sff_core::store_metadata::{BrowseOptions, StoreMetadata};

use crate::SettingsService;

const DEFAULT_PER_PAGE: usize = 20;
const SEARCH_LIMIT: usize = 5000;

/// Store search/browse request from the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct StoreRequest {
    /// Free-text query (empty browses the catalog).
    pub query: String,
    /// Sort mode (`updated`, `popular`, `name_asc`, `name_desc`, `oldest`, `newest`).
    pub sort_by: String,
    /// Zero-based row offset.
    pub offset: usize,
    /// Page size.
    pub per_page: usize,
    /// Exclude NSFW entries.
    pub block_nsfw: bool,
    /// Optional category/tag filter applied when the query is empty.
    pub tag: String,
}

impl Default for StoreRequest {
    fn default() -> StoreRequest {
        StoreRequest {
            query: String::new(),
            sort_by: "updated".to_string(),
            offset: 0,
            per_page: DEFAULT_PER_PAGE,
            block_nsfw: true,
            tag: String::new(),
        }
    }
}

/// One store row returned to the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoreGame {
    /// Steam app id (`0` when unknown).
    pub app_id: i64,
    /// Display name.
    pub name: String,
    /// Last update label.
    pub last_updated: String,
    /// Header image URL.
    pub image_url: String,
    /// True when metadata reports DRM.
    pub drm: bool,
    /// Metadata tags/platforms.
    pub tags: Vec<String>,
    /// NSFW flag.
    pub nsfw: bool,
    /// Result source (`games_json`, `hubcap` or `steam_store`).
    pub source: String,
}

/// One page of store results.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StorePage {
    /// Games in this page.
    pub games: Vec<StoreGame>,
    /// Total matching entries.
    pub total: usize,
    /// Requested offset.
    pub offset: usize,
    /// Requested page size.
    pub per_page: usize,
    /// True when local metadata is loaded.
    pub has_fallback_data: bool,
    /// True when a Hubcap key is active.
    pub has_hubcap: bool,
}

/// Store metadata and connection status.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoreStatus {
    /// True when `games.json` metadata is available.
    pub has_fallback_data: bool,
    /// Number of entries in `games.json`.
    pub games: usize,
    /// Number of app/software names cached.
    pub names: usize,
    /// Number of DLC names cached.
    pub dlc_names: usize,
    /// True when a Hubcap API key is active.
    pub has_hubcap: bool,
}

/// Desktop store browsing service with a shared metadata cache.
#[derive(Clone)]
pub struct StoreService {
    /// SteaMidra data directory.
    pub data_dir: PathBuf,
    /// Application root containing a bundled `store_metadata/` folder.
    pub root: PathBuf,
    metadata: Arc<Mutex<StoreMetadata>>,
    covers: Arc<Mutex<BTreeMap<i64, String>>>,
    official: Arc<Mutex<BTreeMap<i64, StoreItemInfo>>>,
}

impl StoreService {
    /// Creates a service bound to a data directory and application root.
    pub fn new(data_dir: impl Into<PathBuf>, root: impl Into<PathBuf>) -> StoreService {
        let data_dir = data_dir.into();
        let official = load_official_items_cache(&data_dir);
        StoreService {
            data_dir,
            root: root.into(),
            metadata: Arc::new(Mutex::new(StoreMetadata::new())),
            covers: Arc::new(Mutex::new(BTreeMap::new())),
            official: Arc::new(Mutex::new(official)),
        }
    }

    fn enrich_games(&self, games: &mut [StoreGame], http: &dyn HttpClient) {
        if games.is_empty() {
            return;
        }
        let ids: Vec<i64> = games
            .iter()
            .map(|game| game.app_id)
            .filter(|id| *id > 0)
            .collect();
        let fetched = fetch_store_items_batch(http, &ids);
        {
            let mut cache = self
                .official
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !fetched.is_empty() {
                for (id, info) in &fetched {
                    cache.insert(*id, info.clone());
                }
                let _ = save_official_items_cache(&self.data_dir, &cache);
            }
        }
        let cache = self
            .official
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for game in games.iter_mut() {
            let Some(info) = cache.get(&game.app_id) else {
                continue;
            };
            if !info.name.is_empty() {
                game.name = info.name.clone();
            }
            if !info.header_image.is_empty() {
                game.image_url = info.header_image.clone();
            }
        }
    }

    /// Settings service over the same data directory.
    pub fn settings_service(&self) -> SettingsService {
        SettingsService::new(&self.data_dir)
    }

    /// Cache directory holding `games.json`, name maps and topselling data.
    pub fn cache_dir(&self) -> PathBuf {
        self.data_dir.join("store_metadata")
    }

    fn bundled_dir(&self) -> Option<PathBuf> {
        let dir = self.root.join("store_metadata");
        dir.is_dir().then_some(dir)
    }

    fn lock_metadata(&self) -> std::sync::MutexGuard<'_, StoreMetadata> {
        self.metadata
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn ensure_catalog(
        &self,
        meta: &mut StoreMetadata,
        http: &dyn HttpClient,
        cache: &Path,
        bundled: Option<&Path>,
        now: u64,
    ) {
        meta.load_cached(cache, bundled);
        if !meta.has_fallback_data() {
            meta.ensure_loaded(http, cache, bundled, now, false);
        }
    }

    fn hubcap_key(&self) -> Option<String> {
        let settings = self.settings_service();
        let disabled = settings
            .get_value("hubcap_disabled")
            .ok()
            .is_some_and(|raw| is_truthy(&raw));
        if disabled {
            return None;
        }
        settings
            .get_value("morrenus_key")
            .ok()
            .map(|key| key.trim().to_string())
            .filter(|key| !key.is_empty())
    }

    /// Resolves a missing cover URL from Steam Store app details and caches
    /// successful lookups for the lifetime of the service.
    pub fn cover_url(&self, app_id: i64, http: &dyn HttpClient) -> String {
        if app_id <= 0 {
            return String::new();
        }
        if let Ok(cache) = self.covers.lock()
            && let Some(url) = cache.get(&app_id)
        {
            return url.clone();
        }
        let resolved = get_app_details(http, app_id)
            .map(|details| details.header_image)
            .unwrap_or_default();
        if !resolved.is_empty() {
            let mut cache = self
                .covers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cache.insert(app_id, resolved.clone());
        }
        resolved
    }

    /// Current metadata counts and Hubcap connection state.
    pub fn status(&self) -> StoreStatus {
        let mut meta = self.lock_metadata();
        meta.load_cached(&self.cache_dir(), self.bundled_dir().as_deref());
        let counts = meta.metadata_counts();
        drop(meta);
        StoreStatus {
            has_fallback_data: counts.games > 0,
            games: counts.games,
            names: counts.names,
            dlc_names: counts.dlc_names,
            has_hubcap: self.hubcap_key().is_some(),
        }
    }

    /// Validates and stores a Hubcap API key.
    pub fn connect_hubcap(
        &self,
        key: &str,
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> Result<StoreStatus, String> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return Err("API key is empty".to_string());
        }
        let (ok, reason) = validate_api_key(http, trimmed, log);
        if !ok {
            let message = match reason {
                "server" => "Hubcap server error".to_string(),
                "network" => "Could not reach Hubcap".to_string(),
                _ => "Hubcap rejected the API key".to_string(),
            };
            return Err(message);
        }
        let settings = self.settings_service();
        settings.set_value("morrenus_key", trimmed)?;
        settings.set_value("hubcap_disabled", "false")?;
        log("Hubcap API key connected");
        Ok(self.status())
    }

    /// Disables Hubcap until the next connect/save.
    pub fn disconnect_hubcap(&self) -> Result<StoreStatus, String> {
        self.settings_service()
            .set_value("hubcap_disabled", "true")?;
        Ok(self.status())
    }

    /// Forces a metadata refresh from the configured remote sources.
    pub fn refresh_metadata(
        &self,
        http: &dyn HttpClient,
        now: u64,
        log: &dyn Fn(&str),
    ) -> StoreStatus {
        let cache = self.cache_dir();
        let bundled = self.bundled_dir();
        let counts = {
            let mut meta = self.lock_metadata();
            meta.ensure_loaded(http, &cache, bundled.as_deref(), now, true);
            meta.metadata_counts()
        };
        log(&format!(
            "Store metadata refreshed: {} games, {} names, {} DLC names",
            counts.games, counts.names, counts.dlc_names
        ));
        StoreStatus {
            has_fallback_data: counts.games > 0,
            games: counts.games,
            names: counts.names,
            dlc_names: counts.dlc_names,
            has_hubcap: self.hubcap_key().is_some(),
        }
    }

    /// Searches or browses the store using cached metadata, Hubcap fallback or
    /// the public Steam Store API.
    pub fn browse(
        &self,
        request: &StoreRequest,
        http: &dyn HttpClient,
        now: u64,
        log: &dyn Fn(&str),
    ) -> Result<StorePage, String> {
        let query = request.query.trim();
        let tag = request.tag.trim();
        let sort_by = if request.sort_by.trim().is_empty() {
            "updated".to_string()
        } else {
            request.sort_by.trim().to_string()
        };
        let per_page = request.per_page.clamp(1, 100);
        let offset = request.offset;
        let cache = self.cache_dir();
        let bundled = self.bundled_dir();
        let hubcap_key = self.hubcap_key();
        let has_hubcap = hubcap_key.is_some();

        if query.is_empty() {
            if !tag.is_empty() {
                let (has_fallback, tag_json) = {
                    let mut meta = self.lock_metadata();
                    self.ensure_catalog(&mut meta, http, &cache, bundled.as_deref(), now);
                    let has_fallback = meta.has_fallback_data();
                    let value = if has_fallback {
                        meta.search_games_by_tag(tag, 0, SEARCH_LIMIT)
                    } else {
                        Value::Null
                    };
                    (has_fallback, value)
                };
                let mut local: Vec<StoreGame> = games_from_json(&tag_json, "games_json")
                    .into_iter()
                    .filter(|game| !(request.block_nsfw && game.nsfw))
                    .collect();
                match sort_by.to_lowercase().as_str() {
                    "newest" => local.sort_by_key(|game| std::cmp::Reverse(game.app_id)),
                    "name_asc" => local.sort_by(|a, b| {
                        a.name
                            .to_lowercase()
                            .cmp(&b.name.to_lowercase())
                            .then(a.app_id.cmp(&b.app_id))
                    }),
                    "name_desc" => local.sort_by(|a, b| {
                        b.name
                            .to_lowercase()
                            .cmp(&a.name.to_lowercase())
                            .then(a.app_id.cmp(&b.app_id))
                    }),
                    "updated" => local.sort_by(|a, b| {
                        b.last_updated
                            .cmp(&a.last_updated)
                            .then(b.app_id.cmp(&a.app_id))
                    }),
                    _ => local.sort_by_key(|game| game.app_id),
                }
                let total = local.len();
                let mut games: Vec<StoreGame> =
                    local.drain(..).skip(offset).take(per_page).collect();
                self.enrich_games(&mut games, http);
                return Ok(StorePage {
                    games,
                    total,
                    offset,
                    per_page,
                    has_fallback_data: has_fallback,
                    has_hubcap,
                });
            }
            let (has_fallback, browse_json) = {
                let mut meta = self.lock_metadata();
                self.ensure_catalog(&mut meta, http, &cache, bundled.as_deref(), now);
                let has_fallback = meta.has_fallback_data();
                let value = if has_fallback {
                    meta.browse_games(
                        http,
                        &cache,
                        now,
                        BrowseOptions {
                            offset,
                            per_page,
                            sort_by: &sort_by,
                            block_nsfw: request.block_nsfw,
                        },
                    )
                } else {
                    Value::Null
                };
                (has_fallback, value)
            };
            if has_fallback {
                let mut games = games_from_json(&browse_json, "games_json");
                let total = browse_json
                    .get("total")
                    .and_then(Value::as_u64)
                    .unwrap_or(games.len() as u64) as usize;
                self.enrich_games(&mut games, http);
                return Ok(StorePage {
                    games,
                    total,
                    offset,
                    per_page,
                    has_fallback_data: true,
                    has_hubcap,
                });
            }
            if let Some(key) = &hubcap_key {
                let client = StoreApiClient::new(http, key, 8.0, |line| log(line));
                let page = client.get_library(per_page as u64, offset as u64, None, &sort_by);
                return Ok(StorePage {
                    games: page.games.into_iter().map(game_from_hubcap).collect(),
                    total: page.total as usize,
                    offset,
                    per_page,
                    has_fallback_data: false,
                    has_hubcap: true,
                });
            }
            return Ok(StorePage {
                games: Vec::new(),
                total: 0,
                offset,
                per_page,
                has_fallback_data: false,
                has_hubcap: false,
            });
        }

        let (has_fallback, local_rows) = {
            let mut meta = self.lock_metadata();
            self.ensure_catalog(&mut meta, http, &cache, bundled.as_deref(), now);
            let has_fallback = meta.has_fallback_data();
            let mut rows = meta.search_games_json(query, SEARCH_LIMIT);
            if rows.is_empty() {
                rows = meta.search_name_fallback(query, SEARCH_LIMIT);
            }
            (has_fallback, rows)
        };
        let mut local: Vec<StoreGame> = local_rows
            .iter()
            .filter_map(store_game_from_json)
            .filter(|game| !(request.block_nsfw && game.nsfw))
            .filter(|game| {
                tag.is_empty()
                    || game
                        .tags
                        .iter()
                        .any(|value| value.eq_ignore_ascii_case(tag))
            })
            .collect();
        let mut merged: Vec<StoreGame> = Vec::new();
        let mut seen: BTreeMap<i64, usize> = BTreeMap::new();
        for game in local.drain(..) {
            if seen.contains_key(&game.app_id) {
                continue;
            }
            seen.insert(game.app_id, merged.len());
            merged.push(game);
        }
        if tag.is_empty() {
            for item in search_store(http, query) {
                if let Some(index) = seen.get(&item.app_id).copied() {
                    if !item.name.is_empty() {
                        merged[index].name = item.name;
                    }
                    if !item.header_image.is_empty() {
                        merged[index].image_url = item.header_image;
                    }
                } else {
                    seen.insert(item.app_id, merged.len());
                    merged.push(StoreGame {
                        app_id: item.app_id,
                        name: item.name,
                        last_updated: String::new(),
                        image_url: item.header_image,
                        drm: false,
                        tags: Vec::new(),
                        nsfw: false,
                        source: "steam_store".to_string(),
                    });
                }
            }
        }
        if !merged.is_empty() {
            let total = merged.len();
            let mut games: Vec<StoreGame> =
                merged.into_iter().skip(offset).take(per_page).collect();
            self.enrich_games(&mut games, http);
            return Ok(StorePage {
                games,
                total,
                offset,
                per_page,
                has_fallback_data: has_fallback,
                has_hubcap,
            });
        }

        if let Some(key) = &hubcap_key {
            let client = StoreApiClient::new(http, key, 8.0, |line| log(line));
            let page = client.get_library(per_page as u64, offset as u64, Some(query), &sort_by);
            if !page.games.is_empty() {
                return Ok(StorePage {
                    games: page.games.into_iter().map(game_from_hubcap).collect(),
                    total: page.total as usize,
                    offset,
                    per_page,
                    has_fallback_data: has_fallback,
                    has_hubcap: true,
                });
            }
        }

        if let Ok(app_id) = query.parse::<i64>()
            && app_id > 0
            && let Some(details) = get_app_details(http, app_id)
        {
            let store = StoreGame {
                app_id,
                name: if details.name.is_empty() {
                    format!("App {app_id}")
                } else {
                    details.name
                },
                last_updated: String::new(),
                image_url: if details.header_image.is_empty() {
                    header_url(app_id)
                } else {
                    details.header_image
                },
                drm: false,
                tags: Vec::new(),
                nsfw: false,
                source: "steam_store".to_string(),
            };
            let games = if offset == 0 { vec![store] } else { Vec::new() };
            return Ok(StorePage {
                games,
                total: 1,
                offset,
                per_page,
                has_fallback_data: has_fallback,
                has_hubcap,
            });
        }

        Ok(StorePage {
            games: Vec::new(),
            total: 0,
            offset,
            per_page,
            has_fallback_data: has_fallback,
            has_hubcap,
        })
    }
}

fn is_truthy(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "true" | "1" | "yes" | "on"
    )
}

fn header_url(app_id: i64) -> String {
    format!("https://shared.steamstatic.com/store_item_assets/steam/apps/{app_id}/header.jpg")
}

fn games_from_json(value: &Value, fallback_source: &str) -> Vec<StoreGame> {
    let Some(rows) = value.get("games").and_then(Value::as_array) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let mut game = store_game_from_json(row)?;
            if game.source.is_empty() {
                game.source = fallback_source.to_string();
            }
            Some(game)
        })
        .collect()
}

fn store_game_from_json(value: &Value) -> Option<StoreGame> {
    let object = value.as_object()?;
    let app_id = object
        .get("app_id")
        .and_then(Value::as_i64)
        .or_else(|| {
            object
                .get("app_id")
                .and_then(Value::as_str)
                .and_then(|text| text.trim().parse::<i64>().ok())
        })
        .unwrap_or(0);
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let last_updated = object
        .get("last_updated")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let image_url = object
        .get("image_url")
        .and_then(Value::as_str)
        .or_else(|| object.get("header_image").and_then(Value::as_str))
        .unwrap_or("")
        .to_string();
    let drm = object.get("drm").and_then(Value::as_bool).unwrap_or(false);
    let tags = object
        .get("tags")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let nsfw = object.get("nsfw").and_then(Value::as_bool).unwrap_or(false);
    let source = object
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some(StoreGame {
        app_id,
        name,
        last_updated,
        image_url,
        drm,
        tags,
        nsfw,
        source,
    })
}

fn game_from_hubcap(info: GameInfo) -> StoreGame {
    let app_id = i64::try_from(info.app_id).unwrap_or(i64::MAX);
    StoreGame {
        app_id,
        name: if info.name.is_empty() {
            format!("App {app_id}")
        } else {
            info.name
        },
        last_updated: info.last_updated,
        image_url: header_url(app_id),
        drm: false,
        tags: info.platforms,
        nsfw: false,
        source: "hubcap".to_string(),
    }
}
