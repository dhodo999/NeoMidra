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

//! End-to-end "add game" pipeline: acquire/parse Lua, resolve and download
//! manifests, install the Lua and decryption keys, write the ACF, and register
//! the app in the Steam library. Port of the non-interactive parts of
//! `process_lua_full` in `sff/ui/ui.py`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::archive::read_lua_from_zip_bytes;
use crate::depot_keys::DepotKeys;
use crate::download_plan::{DownloadDepotPlan, DownloadPlan, plan_path};
use crate::downloader::{DownloadItem, ManifestDownloader};
use crate::endpoints::{
    FetchOutcome, FreeluaContext, LuaFetchContext, get_depotbox, get_freelua, get_hubcap, get_ryuu,
    get_ryuu_session,
};
use crate::http::HttpClient;
use crate::http_utils::resolve_game_name;
use crate::library::{LibraryError, ensure_library_has_app};
use crate::lua::is_valid_key;
use crate::lua_manager::{ParsedLua, parse_lua_contents, write_manifest_pins_to_lua};
use crate::lua_provider::{load_local_provider_keys, refresh_local_provider_keys};
use crate::resolve::AppInfoProvider;
use crate::steam_client::fetch_app_info_http;
use crate::steam_tools::{detect_manifest_appid_and_gid, install_lua_to_steam};
use crate::writer::{
    AcfWriteOptions, ManifestMap, WriteError, add_decryption_keys, installdir_for,
    patch_workshop_acf, write_acf,
};

/// Where the game Lua comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddGameLuaSource {
    /// Local `.lua` or ZIP bundle path.
    Local(PathBuf),
    /// Free provider ladder (cached/trionine/revobd/ManifestHub).
    Freelua,
    /// Ryuu provider with reseller/premium key.
    Ryuu {
        /// Ryuu auth key.
        key: String,
        /// Use the premium endpoint order.
        premium: bool,
        /// Optional branch name.
        branch: Option<String>,
        /// `zip` (default) or `lua`.
        file_type: Option<String>,
    },
    /// Ryuu provider with a saved Discord web session cookie.
    RyuuSession {
        /// Flask session cookie value from the Ryuu Discord login.
        cookie: String,
        /// Optional branch name.
        branch: Option<String>,
        /// `zip` (default) or `lua`.
        file_type: Option<String>,
    },
    /// Hubcap provider with API key.
    Hubcap {
        /// Hubcap API key.
        key: String,
    },
    /// DepotBox direct Lua provider with API key.
    Depotbox {
        /// DepotBox API key.
        key: String,
    },
}

/// Inputs for the add-game pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddGameOptions {
    /// Steam root (`config/`, `depotcache/`).
    pub steam_path: PathBuf,
    /// Expected Steam app id; authoritative when supplied.
    pub app_id: Option<String>,
    /// Data directory holding `saved_lua/`, staging and caches.
    pub data_dir: PathBuf,
    /// Steam library root for the ACF; defaults to `steam_path`.
    pub library_path: Option<PathBuf>,
    /// Lua source.
    pub lua_source: AddGameLuaSource,
    /// Game display name override.
    pub game_name: Option<String>,
    /// Build id override for the ACF.
    pub build_id: Option<String>,
    /// Explicit depot -> manifest GID overrides (wins over Lua pins).
    pub manifest_overrides: BTreeMap<String, String>,
    /// Decrypt downloaded manifests with the depot key.
    pub decrypt_manifests: bool,
    /// Pin resolved manifest GIDs into the saved Lua.
    pub pin_manifests: bool,
    /// Write `appmanifest_<app_id>.acf`.
    pub write_acf: bool,
    /// Prefer the Hubcap manifest fetch order.
    pub use_hubcap: bool,
    /// Hubcap API key used by manifest downloading.
    pub hubcap_key: Option<String>,
    /// ManifestHub API key.
    pub manifesthub_key: Option<String>,
    /// Current unix timestamp in seconds.
    pub now_secs: u64,
}

/// Side-effect context for [`add_game_with`].
pub struct AddGameContext<'a> {
    /// HTTP client used for provider/appinfo/manifest calls.
    pub http: &'a dyn HttpClient,
    /// Log sink.
    pub log: &'a dyn Fn(&str),
}

/// Result summary of one add-game run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddGameReport {
    /// Steam app id installed.
    pub app_id: String,
    /// Display name used for the ACF.
    pub game_name: String,
    /// Saved Lua path under `data_dir/saved_lua`.
    pub lua_path: PathBuf,
    /// Whether the Lua was copied to Steam's stplug-in folder.
    pub lua_installed: bool,
    /// Resolved/downloaded depot -> manifest GID map.
    pub manifest_ids: ManifestMap,
    /// Manifest files written or found in depotcache.
    pub manifest_paths: Vec<PathBuf>,
    /// Depots that could not be resolved or downloaded.
    pub missing_depots: Vec<String>,
    /// Number of depot pins written back into the Lua.
    pub pins_written: usize,
    /// Number of depot decryption keys added to `config.vdf`.
    pub keys_added: usize,
    /// Written ACF path, if ACF writing was enabled.
    pub acf_path: Option<PathBuf>,
    /// Generated queue download plan (`<data_dir>/plans/<app_id>.json`).
    pub plan_path: Option<PathBuf>,
    /// Whether `libraryfolders.vdf` was updated with this app.
    pub library_added: bool,
}

/// Failure from the add-game pipeline.
#[derive(Debug)]
pub enum AddGameError {
    /// Filesystem error.
    Io(io::Error),
    /// Lua could not be fetched or read.
    LuaFetch(String),
    /// Lua had no app id, addappid lines or decryption keys.
    LuaParse,
    /// App id was missing or not numeric.
    InvalidAppId(String),
    /// ACF/config writing failed.
    Write(WriteError),
    /// Download plan generation failed.
    Plan(String),
    /// Steam library registration failed.
    Library(LibraryError),
}

impl fmt::Display for AddGameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AddGameError::Io(err) => write!(f, "i/o error: {err}"),
            AddGameError::LuaFetch(reason) => write!(f, "Lua fetch failed: {reason}"),
            AddGameError::LuaParse => write!(f, "Lua file has no app id or decryption keys"),
            AddGameError::InvalidAppId(reason) => write!(f, "invalid app id: {reason}"),
            AddGameError::Write(err) => write!(f, "Steam metadata write failed: {err}"),
            AddGameError::Plan(reason) => write!(f, "download plan failed: {reason}"),
            AddGameError::Library(err) => write!(f, "Steam library update failed: {err}"),
        }
    }
}

impl std::error::Error for AddGameError {}

impl From<io::Error> for AddGameError {
    fn from(err: io::Error) -> AddGameError {
        AddGameError::Io(err)
    }
}

impl From<WriteError> for AddGameError {
    fn from(err: WriteError) -> AddGameError {
        AddGameError::Write(err)
    }
}

impl From<LibraryError> for AddGameError {
    fn from(err: LibraryError) -> AddGameError {
        AddGameError::Library(err)
    }
}

struct HttpAppInfoProvider<'a> {
    http: &'a dyn HttpClient,
}

impl AppInfoProvider for HttpAppInfoProvider<'_> {
    fn apps_info(&self, app_ids: &[u64]) -> HashMap<u64, Value> {
        let mut apps = HashMap::new();
        for app_id in app_ids {
            if let Some(payload) = fetch_app_info_http(self.http, &app_id.to_string()) {
                apps.insert(*app_id, payload);
            }
        }
        apps
    }

    fn app_info(&self, app_id: u64) -> Option<Value> {
        fetch_app_info_http(self.http, &app_id.to_string())
    }
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn validate_app_id(raw: &str) -> Result<String, AddGameError> {
    let trimmed = raw.trim();
    if !is_digits(trimmed) {
        return Err(AddGameError::InvalidAppId(format!(
            "'{raw}' is not a numeric Steam app id"
        )));
    }
    Ok(trimmed.to_string())
}

fn source_label(source: &AddGameLuaSource) -> &'static str {
    match source {
        AddGameLuaSource::Local(_) => "local file",
        AddGameLuaSource::Freelua => "MidraEveryDay",
        AddGameLuaSource::Ryuu { .. } | AddGameLuaSource::RyuuSession { .. } => "ryuu",
        AddGameLuaSource::Hubcap { .. } => "hubcap",
        AddGameLuaSource::Depotbox { .. } => "depotbox",
    }
}

fn provider_lua_path(
    source: &AddGameLuaSource,
    options: &AddGameOptions,
    app_id: &str,
    http: &dyn HttpClient,
    log: &dyn Fn(&str),
) -> Result<PathBuf, AddGameError> {
    let dest = options.data_dir.join("saved_lua");
    std::fs::create_dir_all(&dest)?;
    let staging = options.data_dir.join("manifests");
    let depotcache = options.steam_path.join("depotcache");
    let keys_cache = options.data_dir.join("trionine_depotkeys.json");
    if matches!(source, AddGameLuaSource::Freelua) {
        log(&format!(
            "Fetching Lua for app {app_id} from MidraEveryDay provider keys"
        ));
    }
    let local_keys = if matches!(source, AddGameLuaSource::Freelua) {
        let keys = load_local_provider_keys(&options.data_dir, log);
        if !keys.is_empty() {
            log(&format!(
                "Loaded local provider key database ({} keyed entries)",
                keys.len()
            ));
        }
        keys
    } else {
        DepotKeys::new()
    };
    let refresh_provider =
        || refresh_local_provider_keys(http, &options.data_dir, 30_000, options.now_secs, log);
    let ctx = LuaFetchContext {
        client: http,
        dest: &dest,
        depotcache: Some(&depotcache),
        staging: Some(&staging),
    };
    let outcome = match source {
        AddGameLuaSource::Freelua => {
            let fl_ctx = FreeluaContext {
                client: http,
                dest: &dest,
                depotcache: Some(&depotcache),
                staging: Some(&staging),
                keys_cache_path: Some(&keys_cache),
                now_secs: options.now_secs,
                local_keys: Some(&local_keys),
                provider_refresh: Some(&refresh_provider),
            };
            get_freelua(&fl_ctx, app_id)
        }
        AddGameLuaSource::Ryuu {
            key,
            premium,
            branch,
            file_type,
        } => get_ryuu(
            &ctx,
            app_id,
            *premium,
            key,
            branch.as_deref(),
            file_type.as_deref(),
            log,
        ),
        AddGameLuaSource::RyuuSession {
            cookie,
            branch,
            file_type,
        } => get_ryuu_session(
            &ctx,
            app_id,
            cookie,
            branch.as_deref(),
            file_type.as_deref(),
            log,
        ),
        AddGameLuaSource::Hubcap { key } => get_hubcap(&ctx, app_id, key, log),
        AddGameLuaSource::Depotbox { key } => get_depotbox(&ctx, app_id, key, log),
        AddGameLuaSource::Local(_) => {
            return Err(AddGameError::LuaFetch(
                "local Lua sources are not fetched from providers".to_string(),
            ));
        }
    };
    match outcome {
        FetchOutcome::Found(path) => Ok(path),
        FetchOutcome::NotFound => Err(AddGameError::LuaFetch(format!(
            "app {app_id} not found in {}",
            source_label(source)
        ))),
        FetchOutcome::Failed => Err(AddGameError::LuaFetch(format!(
            "provider {} failed for app {app_id}",
            source_label(source)
        ))),
    }
}

fn load_lua_source(
    options: &AddGameOptions,
    http: &dyn HttpClient,
    log: &dyn Fn(&str),
) -> Result<(PathBuf, String), AddGameError> {
    match &options.lua_source {
        AddGameLuaSource::Local(path) => {
            let bytes = std::fs::read(path).map_err(|err| {
                AddGameError::LuaFetch(format!("cannot read {}: {err}", path.display()))
            })?;
            let is_zip = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"));
            let text = if is_zip {
                read_lua_from_zip_bytes(&bytes)
                    .map_err(|err| AddGameError::LuaFetch(err.to_string()))?
                    .ok_or_else(|| {
                        AddGameError::LuaFetch(format!(
                            "no .lua member found in {}",
                            path.display()
                        ))
                    })?
            } else {
                String::from_utf8(bytes).map_err(|_| {
                    AddGameError::LuaFetch(format!(
                        "Lua file is not valid UTF-8: {}",
                        path.display()
                    ))
                })?
            };
            log(&format!("Loaded Lua from {}", path.display()));
            Ok((path.clone(), text))
        }
        provider => {
            let raw_id = options.app_id.as_deref().ok_or_else(|| {
                AddGameError::InvalidAppId(format!(
                    "{} source requires an app id",
                    source_label(provider)
                ))
            })?;
            let app_id = validate_app_id(raw_id)?;
            log(&format!(
                "Fetching Lua for app {app_id} from {}",
                source_label(provider)
            ));
            let path = provider_lua_path(provider, options, &app_id, http, log)?;
            let text = std::fs::read_to_string(&path)?;
            Ok((path, text))
        }
    }
}

fn resolve_app_id(
    requested: Option<&str>,
    contents: &str,
    source_path: &Path,
) -> Result<(String, ParsedLua), AddGameError> {
    let parsed = parse_lua_contents(contents, Some(source_path)).ok_or(AddGameError::LuaParse)?;
    let app_id = match requested {
        Some(raw) => validate_app_id(raw)?,
        None => validate_app_id(&parsed.app_id)?,
    };
    Ok((app_id, parsed))
}

fn build_id_from_app_data(app_data: &Value) -> Option<String> {
    let value = app_data
        .get("depots")?
        .get("branches")?
        .get("public")?
        .get("buildid")?;
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn normalise_pin_map(pins: &BTreeMap<String, String>) -> ManifestMap {
    pins.iter()
        .filter(|(depot, gid)| is_digits(depot) && is_digits(gid))
        .map(|(depot, gid)| (depot.clone(), gid.clone()))
        .collect()
}

/// Runs the full add-game pipeline with injected HTTP and logging.
pub fn add_game_with(
    options: &AddGameOptions,
    ctx: &AddGameContext<'_>,
) -> Result<AddGameReport, AddGameError> {
    let log = ctx.log;
    let (source_path, raw_contents) = load_lua_source(options, ctx.http, log)?;
    let (app_id, mut parsed) =
        resolve_app_id(options.app_id.as_deref(), &raw_contents, &source_path)?;

    let saved_dir = options.data_dir.join("saved_lua");
    std::fs::create_dir_all(&saved_dir)?;
    let saved_path = saved_dir.join(format!("{app_id}.lua"));
    if source_path != saved_path {
        std::fs::write(&saved_path, raw_contents.as_bytes())?;
        log(&format!("Saved Lua backup to {}", saved_path.display()));
    }
    parsed.app_id = app_id.clone();

    let mut pin_map = parsed.manifest_overrides.clone();
    pin_map.extend(options.manifest_overrides.clone());
    let mut resolved = normalise_pin_map(&pin_map);

    let keyed_depots: Vec<(String, String)> = parsed
        .depots
        .iter()
        .filter(|pair| !pair.key.is_empty())
        .map(|pair| (pair.depot_id.clone(), pair.key.clone()))
        .collect();

    let staging_dir = options.data_dir.join("manifests");
    let downloading = ManifestDownloader {
        client: ctx.http,
        steam_path: &options.steam_path,
        staging_dir: Some(&staging_dir),
        hubcap_key: options.hubcap_key.as_deref(),
        manifesthub_key: options.manifesthub_key.as_deref(),
        use_hubcap: options.use_hubcap,
    };

    let unresolved = keyed_depots
        .iter()
        .any(|(depot_id, _)| !resolved.contains_key(depot_id));
    let needs_appinfo = keyed_depots.iter().any(|(depot_id, _)| {
        !resolved.contains_key(depot_id)
            && downloading
                .find_latest_local_manifest_id(depot_id)
                .is_none()
    });
    let mut app_data = json!({});
    if needs_appinfo {
        match fetch_app_info_http(ctx.http, &app_id) {
            Some(payload) => {
                app_data = payload;
                log(&format!("Fetched Steam appinfo for {app_id}"));
            }
            None => log(&format!(
                "Steam appinfo unavailable for {app_id}; using pins and local manifests"
            )),
        }
    }
    if unresolved {
        let app_id_num = app_id
            .parse::<u64>()
            .map_err(|_| AddGameError::InvalidAppId(app_id.clone()))?;
        let provider = HttpAppInfoProvider { http: ctx.http };
        let found = downloading.get_manifest_ids(
            app_id_num,
            &keyed_depots,
            &app_data,
            &provider,
            &pin_map,
            true,
            false,
        );
        for (depot_id, manifest_id) in found {
            if is_digits(&depot_id) && is_digits(&manifest_id) {
                resolved.insert(depot_id, manifest_id);
            }
        }
    }

    let mut items: BTreeMap<String, DownloadItem> = BTreeMap::new();
    for (depot_id, dec_key) in &keyed_depots {
        if let Some(manifest_id) = resolved.get(depot_id)
            && !manifest_id.is_empty()
        {
            items.insert(
                depot_id.clone(),
                DownloadItem {
                    depot_id: depot_id.clone(),
                    manifest_id: manifest_id.clone(),
                    dec_key: dec_key.clone(),
                },
            );
        }
    }
    for (depot_id, manifest_id) in normalise_pin_map(&options.manifest_overrides) {
        if items.contains_key(&depot_id) {
            continue;
        }
        let dec_key = parsed
            .depots
            .iter()
            .find(|pair| pair.depot_id == depot_id)
            .map(|pair| pair.key.clone())
            .unwrap_or_default();
        items.insert(
            depot_id.clone(),
            DownloadItem {
                depot_id,
                manifest_id,
                dec_key,
            },
        );
    }

    if !resolved.is_empty() {
        let preseeded = downloading.preseed_depotcache(&resolved);
        if preseeded > 0 {
            log(&format!(
                "Preseeded {preseeded} manifest(s) from local cache"
            ));
        }
        let removed = downloading.cleanup_live_stale_manifests(&resolved);
        if removed > 0 {
            log(&format!(
                "Removed {removed} stale manifest(s) from depotcache"
            ));
        }
    }
    let item_list: Vec<DownloadItem> = items.values().cloned().collect();
    let manifest_paths = downloading.download_manifests(&item_list, options.decrypt_manifests);
    let mut manifest_ids = ManifestMap::new();
    for path in &manifest_paths {
        if let Some((depot_id, manifest_id)) = detect_manifest_appid_and_gid(path) {
            manifest_ids.insert(depot_id, manifest_id);
        }
    }
    let mut missing: BTreeSet<String> = BTreeSet::new();
    for (depot_id, _) in &keyed_depots {
        if !resolved.contains_key(depot_id) {
            missing.insert(depot_id.clone());
        }
    }
    for item in &item_list {
        if !manifest_ids.contains_key(&item.depot_id) {
            missing.insert(item.depot_id.clone());
        }
    }
    let missing_depots: Vec<String> = missing.into_iter().collect();
    if !missing_depots.is_empty() {
        log(&format!(
            "No manifest available for depot(s): {}",
            missing_depots.join(", ")
        ));
    }
    if !manifest_paths.is_empty() {
        log(&format!(
            "Prepared {} manifest file(s) in depotcache",
            manifest_paths.len()
        ));
    }

    let mut pins_written = 0usize;
    if options.pin_manifests && !manifest_ids.is_empty() {
        let pins: Vec<(String, String)> = manifest_ids
            .iter()
            .map(|(depot, gid)| (depot.clone(), gid.clone()))
            .collect();
        pins_written = write_manifest_pins_to_lua(&saved_path, &pins);
        if pins_written > 0 {
            log(&format!("Pinned {pins_written} manifest(s) in Lua"));
        }
    }

    let lua_installed = install_lua_to_steam(&options.steam_path, &app_id, &saved_path)?;
    if lua_installed {
        log(&format!(
            "Installed Lua to {}",
            options
                .steam_path
                .join("config")
                .join("stplug-in")
                .join(format!("{app_id}.lua"))
                .display()
        ));
    }

    let depots_with_keys: Vec<(String, String)> = parsed
        .depots
        .iter()
        .filter(|pair| !pair.key.is_empty())
        .map(|pair| (pair.depot_id.clone(), pair.key.clone()))
        .collect();
    let keys_added = if depots_with_keys.is_empty() {
        0
    } else {
        match add_decryption_keys(&options.steam_path, &depots_with_keys) {
            Ok(added) => {
                if added > 0 {
                    log(&format!("Added {added} decryption key(s) to config.vdf"));
                }
                added
            }
            Err(err) => {
                log(&format!(
                    "Could not add decryption keys to config.vdf: {err}"
                ));
                0
            }
        }
    };

    let game_name = options
        .game_name
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| resolve_game_name(&app_id, &|_| String::new(), ctx.http, log, None));
    let build_id = options
        .build_id
        .clone()
        .filter(|build| !build.trim().is_empty())
        .or_else(|| build_id_from_app_data(&app_data))
        .unwrap_or_else(|| "0".to_string());
    let library_path = options
        .library_path
        .clone()
        .unwrap_or_else(|| options.steam_path.clone());

    let plan_path = if let Ok(app_num) = app_id.parse::<u64>() {
        let mut plan_depots = Vec::new();
        for (depot_id, key) in &keyed_depots {
            let Some(gid) = manifest_ids.get(depot_id) else {
                continue;
            };
            let Ok(depot_num) = depot_id.parse::<u64>() else {
                continue;
            };
            let Ok(gid_num) = gid.parse::<u64>() else {
                continue;
            };
            let key_lower = key.trim().to_lowercase();
            if !is_valid_key(&key_lower) {
                continue;
            }
            let manifest_path = manifest_paths
                .iter()
                .find(|path| {
                    detect_manifest_appid_and_gid(path) == Some((depot_id.clone(), gid.clone()))
                })
                .cloned();
            plan_depots.push(DownloadDepotPlan {
                app_id: Some(app_num),
                depot_id: depot_num,
                manifest_gid: gid_num,
                depot_key_hex: key_lower,
                manifest_path,
                os_filter: "all".to_string(),
                include_dirs: Vec::new(),
                max_workers: 0,
                max_hosts: 4,
                throttle_rate: 0,
                cell_id: 0,
                max_servers: 20,
            });
        }
        if plan_depots.is_empty() {
            None
        } else {
            let plans_dir = options.data_dir.join("plans");
            let path = plan_path(&plans_dir, &app_id);
            let plan = DownloadPlan {
                output_subdir: Some(installdir_for(&game_name, &app_id)),
                depots: plan_depots,
            };
            plan.save(&path).map_err(AddGameError::Plan)?;
            log(&format!(
                "Wrote download plan {} ({} depot(s))",
                path.display(),
                plan.depots.len()
            ));
            Some(path)
        }
    } else {
        None
    };

    let acf_path = if options.write_acf {
        let acf_options = AcfWriteOptions {
            app_id: &app_id,
            app_name: &game_name,
            manifest_map: &manifest_ids,
            buildid: &build_id,
            size_on_disk: 0,
            now_secs: options.now_secs,
        };
        let path = write_acf(&library_path, &acf_options)?;
        log(&format!("Wrote ACF {}", path.display()));
        match patch_workshop_acf(&library_path, &app_id) {
            Ok(true) => log("Patched workshop ACF flags"),
            Ok(false) => {}
            Err(err) => log(&format!("Could not patch workshop ACF: {err}")),
        }
        Some(path)
    } else {
        None
    };

    let library_added = match app_id.parse::<u32>() {
        Ok(app_num) => match ensure_library_has_app(&options.steam_path, &library_path, app_num) {
            Ok(changed) => {
                if changed {
                    log(&format!("Registered app {app_id} in libraryfolders.vdf"));
                }
                changed
            }
            Err(err) => {
                log(&format!("Could not update libraryfolders.vdf: {err}"));
                false
            }
        },
        Err(_) => false,
    };

    Ok(AddGameReport {
        app_id,
        game_name,
        lua_path: saved_path,
        lua_installed,
        manifest_ids,
        manifest_paths,
        missing_depots,
        pins_written,
        keys_added,
        acf_path,
        plan_path,
        library_added,
    })
}
