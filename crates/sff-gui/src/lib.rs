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

//! GUI-facing services shared by the Tauri desktop shell and its tests.

mod add_game;
mod cloud_saves;
mod download_history;
mod fix_game;
mod locale;
mod lumacore;
mod notifications;
mod older_version;
mod queue;
mod settings;
mod shell;
mod steam_downgrade;
mod store;
mod store_download;
mod tools;
mod utility;

pub use add_game::{
    AddGameRequest, AddGameResult, AddGameService, AddGameSource, AppListGame, BatchImportFailure,
    BatchImportReport, BatchImportSuccess, DownloadResult, GameUpdateResult, ManifestUpdateReport,
    StoreDownloadOutcome, StoreDownloadRequest,
};
pub use cloud_saves::{
    AutoBackupConfig, AutoBackupResult, AutoBackupSettings, CloudBackupProgress, CloudBackupResult,
    CloudGame, CloudSavesService, CloudStatus, DriveStatus, RcloneCheck, RcloneRemotes,
    RcloneRunner, SaveScanOptions, SteamAccount,
};
pub use download_history::{DownloadHistoryItem, DownloadHistoryService};
pub use fix_game::{
    CrackFixCandidate, CrackFixRequest, CrackFixResult, CrackInfo, DlcRow, DrmReport,
    FixGameRequest, FixGameResult, FixService, GseIdentity, LureFixResult, MultiplayerFixRequest,
    RestoreResult, SteamAutoRequest, SteamAutoResult, SteamStubResult, check_drm_message,
    default_fix_backend, open_in_browser,
};
pub use locale::{LanguageOption, LocaleBundle, LocaleService, WEBUI_LOCALE_PREFIX};
pub use lumacore::{LumaCoreService, LumacoreResult, LumacoreStatus, OnlineFixResult};
pub use notifications::{DesktopNotification, NotificationService};
pub use older_version::{
    OlderVersionDeps, OlderVersionRequest, OlderVersionResult, OlderVersionService,
};
pub use queue::{QueueEnqueueResult, QueueItemView, QueueRunResult, QueueService, QueueView};
pub use settings::{LegacyDataCandidate, LegacyImportReport, SettingField, SettingsService};
pub use shell::{
    AppUpdateStatus, INSTANCE_PORT, LaunchRequest, ShellService, SystemUriRegistry,
    TcpInstanceTransport, UriRegistry, UriStatus, dispatch_instance_message_with_uri,
    forward_instance_message, parse_launch_args, serve_instance_messages_with_uri,
};
pub use steam_downgrade::{SteamDowngradeHooks, SteamDowngradeService, SteamDowngradeStatus};
pub use store::{StoreGame, StorePage, StoreRequest, StoreService, StoreStatus};
pub use store_download::{
    AppBranch, AppDepot, AppDepotList, DepotFiletreeResult, StoreDownloadService,
};
pub use tools::{DlcStatus, DlcUnlockerRequest, LinuxStatus, LinuxStatusOptions, ToolsService};
pub use utility::{
    ActionOutcome, ApiKeyTestResult, AppListResult, LetUpdatesApplyResult, LetUpdatesGame,
    LetUpdatesHelperResult, LetUpdatesList, LuaMigrationCheck, LuaMigrationResult,
    ProviderCacheStatus, ProviderPreview, RestartHooks, RyuuSessionStatus, UtilityService,
    VdfDepotKey,
};

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use sff_core::acf::Acf;
use sff_core::http::HttpClient;
use sff_core::image_cache::{ImageCache, MAX_CACHE_SIZE, cache_dir_for_base};
use sff_core::library::steam_libs;
use sff_core::remove_game::{RemoveGameExtras, RemoveGameScope, remove_game_with_extras};
use sff_core::steam_store::{
    fetch_store_items_batch, load_official_items_cache, save_official_items_cache,
};
use sff_core::store_metadata::load_cached_name_map;

/// One game row returned to the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LibraryGame {
    /// Steam app id.
    pub app_id: u64,
    /// Display name.
    pub name: String,
    /// True when an ACF manifest backed the row.
    pub installed: bool,
    /// Game install folder (empty for not-installed managed entries).
    pub path: String,
    /// True when SteaMidra Lua metadata manages the app.
    pub steamidra_managed: bool,
    /// Comma-joined managed source names.
    pub steamidra_source: String,
}

/// Removal scope for [`LibraryService::remove_game`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveMode {
    /// Remove only SteaMidra's Lua metadata.
    LuaOnly,
    /// Remove Lua metadata, ACF, manifests, decryption keys and game files.
    Full,
}

impl RemoveMode {
    /// Parses the UI mode string (`"full"` selects [`RemoveMode::Full`], any
    /// other value selects [`RemoveMode::LuaOnly`]).
    pub fn parse(raw: &str) -> RemoveMode {
        match raw.trim().to_ascii_lowercase().as_str() {
            "full" | "delete" | "all" => RemoveMode::Full,
            _ => RemoveMode::LuaOnly,
        }
    }
}

/// Result of a library removal action.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemoveResult {
    /// True when cleanup succeeded.
    pub ok: bool,
    /// Human-readable status message.
    pub message: String,
}

/// Steam Play runtimes and tools hidden from the games list.
const STEAM_TOOL_APPIDS: [u64; 20] = [
    1420170, 858280, 930400, 961940, 1054830, 1113280, 1245040, 1420150, 1580130, 1580140, 1887720,
    2230260, 2348590, 2805730, 1826330, 228980, 1070560, 1391110, 1493710, 1628350,
];

/// Library scan and action service for the desktop shell.
#[derive(Debug, Clone)]
pub struct LibraryService {
    /// Steam root.
    pub steam_path: PathBuf,
    /// SteaMidra data directory.
    pub data_dir: PathBuf,
}

impl LibraryService {
    /// Creates a service bound to a Steam root and data directory.
    pub fn new(steam_path: impl Into<PathBuf>, data_dir: impl Into<PathBuf>) -> LibraryService {
        LibraryService {
            steam_path: steam_path.into(),
            data_dir: data_dir.into(),
        }
    }

    /// Scans installed games and managed-but-not-installed entries.
    pub fn scan(&self) -> Vec<LibraryGame> {
        let managed_sources = self.collect_managed_sources();
        let official = load_official_items_cache(&self.data_dir);
        let mut cached_names: Option<BTreeMap<String, String>> = None;
        let mut name_from_cache = |app_id: &str| -> String {
            if cached_names.is_none() {
                cached_names = Some(load_cached_name_map(
                    &self.data_dir.join("store_metadata"),
                    None,
                ));
            }
            cached_names
                .as_ref()
                .and_then(|names| names.get(app_id).cloned())
                .unwrap_or_default()
        };
        let mut games: Vec<LibraryGame> = Vec::new();
        let mut seen: BTreeSet<u64> = BTreeSet::new();

        let libraries = steam_libs(&self.steam_path).unwrap_or_default();
        for library in libraries {
            let steamapps = library.join("steamapps");
            let Ok(entries) = fs::read_dir(&steamapps) else {
                continue;
            };
            let mut names: Vec<String> = entries
                .flatten()
                .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
                .filter(|name| name.starts_with("appmanifest_") && name.ends_with(".acf"))
                .collect();
            names.sort();
            for name in names {
                let Ok(text) = fs::read_to_string(steamapps.join(&name)) else {
                    continue;
                };
                let Ok(acf) = Acf::parse(&text) else {
                    continue;
                };
                let Some(app_id) = acf.app_id() else {
                    continue;
                };
                let game_name = acf.name().unwrap_or("").to_string();
                if !seen.insert(app_id) {
                    continue;
                }
                if is_steam_tool_entry(app_id, &game_name) {
                    continue;
                }
                let install_dir = acf.install_dir().to_string();
                let game_path = steamapps.join("common").join(&install_dir);
                if !install_dir.is_empty() && !game_path.exists() {
                    continue;
                }
                let managed = managed_sources.get(&app_id.to_string());
                let official_name = official
                    .get(&(app_id as i64))
                    .map(|info| info.name.trim().to_string())
                    .filter(|name| !name.is_empty());
                let resolved_name = if let Some(name) = official_name {
                    name
                } else if game_name.is_empty() {
                    let from_metadata = name_from_cache(&app_id.to_string());
                    if from_metadata.is_empty() {
                        lua_comment_name(&self.steam_path, &self.data_dir, app_id)
                            .unwrap_or_else(|| format!("App {app_id}"))
                    } else {
                        from_metadata
                    }
                } else {
                    game_name
                };
                games.push(LibraryGame {
                    app_id,
                    name: resolved_name,
                    installed: true,
                    path: if install_dir.is_empty() {
                        String::new()
                    } else {
                        game_path.display().to_string()
                    },
                    steamidra_managed: managed.is_some(),
                    steamidra_source: managed
                        .map(|sources| sources.iter().cloned().collect::<Vec<_>>().join(","))
                        .unwrap_or_default(),
                });
            }
        }

        for (app_id, sources) in &managed_sources {
            let Ok(id) = app_id.parse::<u64>() else {
                continue;
            };
            if seen.contains(&id) || is_steam_tool_entry(id, "") {
                continue;
            }
            let official_name = official
                .get(&(id as i64))
                .map(|info| info.name.trim().to_string())
                .filter(|name| !name.is_empty());
            let from_metadata = name_from_cache(app_id);
            let name = if let Some(name) = official_name {
                name
            } else if from_metadata.is_empty() {
                lua_comment_name(&self.steam_path, &self.data_dir, id)
                    .unwrap_or_else(|| format!("App {id}"))
            } else {
                from_metadata
            };
            games.push(LibraryGame {
                app_id: id,
                name,
                installed: false,
                path: String::new(),
                steamidra_managed: true,
                steamidra_source: sources.iter().cloned().collect::<Vec<_>>().join(","),
            });
        }

        games.sort_by_key(|game| game.name.to_ascii_lowercase());
        games
    }

    /// Resolves official Steam Store names for every game in `games`, updates
    /// the shared official-items cache and re-sorts by the resolved names.
    /// Returns how many display names changed.
    pub fn apply_official_names(&self, games: &mut [LibraryGame], http: &dyn HttpClient) -> usize {
        let ids: Vec<i64> = games
            .iter()
            .map(|game| game.app_id as i64)
            .filter(|id| *id > 0)
            .collect();
        let fetched = fetch_store_items_batch(http, &ids);
        let mut cache = load_official_items_cache(&self.data_dir);
        if !fetched.is_empty() {
            for (id, info) in fetched {
                cache.insert(id, info);
            }
            let _ = save_official_items_cache(&self.data_dir, &cache);
        }
        let mut changed = 0;
        for game in games.iter_mut() {
            let Some(info) = cache.get(&(game.app_id as i64)) else {
                continue;
            };
            let name = info.name.trim();
            if !name.is_empty() && game.name != name {
                game.name = name.to_string();
                changed += 1;
            }
        }
        games.sort_by_key(|game| game.name.to_ascii_lowercase());
        changed
    }

    /// Returns a JPEG data URL for `app_id`, reading the disk cache first and
    /// downloading through `http` when `allow_download` is true.
    pub fn cover_data_url(
        &self,
        app_id: &str,
        http: Option<&dyn HttpClient>,
        allow_download: bool,
        now: f64,
    ) -> Option<String> {
        let cache_dir = cache_dir_for_base(&self.data_dir);
        let mut cache = ImageCache::new(&cache_dir, MAX_CACHE_SIZE);
        let path = match cache.get_path(app_id, now) {
            Some(path) => path,
            None if allow_download => {
                let client = http?;
                match cache.download(client, app_id, false, now) {
                    Some(path) => path,
                    None => {
                        let numeric = app_id.trim().parse::<i64>().ok()?;
                        let details = sff_core::steam_store::get_app_details(client, numeric)?;
                        if details.header_image.is_empty() {
                            return None;
                        }
                        cache.download_url(client, app_id, &details.header_image, now)?
                    }
                }
            }
            None => return None,
        };
        encode_jpeg(&path)
    }

    /// Removes a game's metadata and, for [`RemoveMode::Full`], its install folder.
    pub fn remove_game(
        &self,
        app_id: &str,
        game_path: &str,
        mode: RemoveMode,
    ) -> Result<RemoveResult, String> {
        let config = sff_core::yaml_config::default_user_config_path();
        self.remove_game_with_config(app_id, game_path, mode, config.as_deref())
    }

    /// Removes a game using an explicit SLSsteam `config.yaml` path (tests and
    /// platform-specific config locations).
    pub fn remove_game_with_config(
        &self,
        app_id: &str,
        game_path: &str,
        mode: RemoveMode,
        slssteam_config: Option<&Path>,
    ) -> Result<RemoveResult, String> {
        let scope = match mode {
            RemoveMode::LuaOnly => RemoveGameScope::LuaOnly,
            RemoveMode::Full => RemoveGameScope::FullWithKeys,
        };
        let saved_lua_dir = self.data_dir.join("saved_lua");
        let staging_dir = self.data_dir.join("manifests");
        let extras = RemoveGameExtras {
            saved_lua_dir: Some(&saved_lua_dir),
            staging_dir: Some(&staging_dir),
            slssteam_config,
        };
        let report = remove_game_with_extras(&self.steam_path, app_id, scope, extras)
            .map_err(|err| err.to_string())?;
        let app_id = app_id.trim();
        let saved_lua = saved_lua_dir.join(format!("{app_id}.lua"));

        if mode == RemoveMode::LuaOnly {
            let _ = fs::remove_file(&saved_lua);
            let message = if report.lua_removed {
                "Removed from library".to_string()
            } else {
                "Removed from library.".to_string()
            };
            return Ok(RemoveResult { ok: true, message });
        }

        let mut files_deleted = report.acf_path.is_some();
        if !game_path.trim().is_empty() {
            let path = Path::new(game_path);
            if path.is_dir() && fs::remove_dir_all(path).is_ok() {
                files_deleted = true;
            }
        }
        let message = if files_deleted {
            "Game removed and deleted from disk. Restart Steam if it still shows in the library."
                .to_string()
        } else {
            "Removed from library (game folder not found or already gone). Restart Steam if it still shows in the library."
                .to_string()
        };
        Ok(RemoveResult { ok: true, message })
    }

    fn collect_managed_sources(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut sources: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut scan_root = |root: &Path, source: &str| {
            let Ok(entries) = fs::read_dir(root) else {
                return;
            };
            let mut paths: Vec<PathBuf> = Vec::new();
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() && has_lua_extension(&path) {
                    paths.push(path);
                } else if path.is_dir()
                    && let Ok(children) = fs::read_dir(&path)
                {
                    for child in children.flatten() {
                        let child_path = child.path();
                        if child_path.is_file() && has_lua_extension(&child_path) {
                            paths.push(child_path);
                        }
                    }
                }
            }
            paths.sort();
            for path in paths {
                remember_lua_source(&path, source, &mut sources);
            }
        };
        scan_root(&self.data_dir.join("saved_lua"), "saved_lua");
        scan_root(
            &self.steam_path.join("config").join("stplug-in"),
            "stplug-in",
        );
        sources
    }
}

fn has_lua_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("lua"))
}

fn remember_lua_source(
    path: &Path,
    source: &str,
    sources: &mut BTreeMap<String, BTreeSet<String>>,
) {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if file_name == "00_letupdate_override.lua" || file_name == "letupdate_override.lua" {
        return;
    }
    if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
        && !stem.is_empty()
        && stem.bytes().all(|byte| byte.is_ascii_digit())
    {
        sources
            .entry(stem.to_string())
            .or_default()
            .insert(source.to_string());
        return;
    }
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    if let Some(app_id) = first_addappid(&text) {
        sources
            .entry(app_id)
            .or_default()
            .insert(source.to_string());
    }
}

fn first_addappid(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(offset) = lower[search_from..].find("addappid") {
        let mut index = search_from + offset + "addappid".len();
        let bytes = text.as_bytes();
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index < bytes.len() && bytes[index] == b'(' {
            index += 1;
        }
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index > start {
            return Some(text[start..index].to_string());
        }
        search_from = search_from + offset + "addappid".len();
    }
    None
}

fn encode_jpeg(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:image/jpeg;base64,{encoded}"))
}

fn lua_comment_name(steam_path: &Path, data_dir: &Path, app_id: u64) -> Option<String> {
    let candidates = [
        steam_path
            .join("config")
            .join("stplug-in")
            .join(format!("{app_id}.lua")),
        data_dir.join("saved_lua").join(format!("{app_id}.lua")),
    ];
    for path in candidates {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        for line in text.lines() {
            let Some((_, comment)) = line.split_once("--") else {
                continue;
            };
            let comment = comment.trim();
            if comment.is_empty()
                || comment.eq_ignore_ascii_case("MAIN APPLICATION")
                || comment.to_ascii_lowercase().contains("depot")
            {
                continue;
            }
            if line.contains(&format!("addappid({app_id}")) {
                return Some(comment.to_string());
            }
        }
    }
    None
}

fn is_steam_tool_entry(app_id: u64, name: &str) -> bool {
    if STEAM_TOOL_APPIDS.contains(&app_id) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    if lower.contains("steam linux runtime")
        || lower.contains("steamworks common redistributables")
        || lower.contains("steamvr")
    {
        return true;
    }
    lower
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .any(|word| word == "proton")
}
