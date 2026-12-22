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

//! Desktop utility actions shared by Home, Library and Tools views.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sff_core::game_overrides;
use sff_core::http::{HttpClient, HttpRequest};
use sff_core::lua_provider::{
    PROVIDER_URLS, collect_submit_candidates, download_provider_update, reset_contributor_state,
    submit_items,
};
use sff_core::lumacore;
use sff_core::process_runner::{ProcessRequest, run_process};
#[cfg(windows)]
use sff_core::processes::{
    is_proc_running, kill_process_by_name, launch_steam_unelevated, resolve_steam_exe,
};
use sff_core::recent_files::RecentFiles;
use sff_core::settings::SettingsStore;
use sff_core::shortcuts::create_start_menu_entry;
use sff_core::sls_manager::parse_ids_input;
use sff_core::steam_tools;
use sff_core::steam_updates;
use sff_core::store_metadata::StoreMetadata;
use sff_core::update_pins::{self, PinGame};
use sff_core::vdf::{Value, Vdf};

/// AppList ids after an add operation.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AppListResult {
    /// Current local ids sorted ascending.
    pub ids: Vec<i64>,
    /// Number of newly created id files.
    pub added: usize,
    /// Number of id files removed.
    pub removed: usize,
}

/// Provider depot-key cache status for the Store/Tools views.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProviderCacheStatus {
    /// True when a provider cache/database file exists.
    pub available: bool,
    /// Largest existing provider file size in bytes.
    pub size_bytes: u64,
    /// Last update attempt unix timestamp, 0 when never attempted.
    pub last_attempt_at: u64,
    /// Last successful update unix timestamp, 0 when unknown.
    pub last_success_at: u64,
    /// Last update error, empty on success.
    pub last_error: String,
    /// True when the cache is due for a refresh.
    pub due: bool,
    /// Auto-refresh interval in seconds.
    pub interval_seconds: u64,
}

/// Lua folder migration scan result (`Steam/config/lua`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LuaMigrationCheck {
    /// All `.lua` files found in `config/lua`.
    pub files: Vec<String>,
    /// File names previously moved or dismissed.
    pub known: Vec<String>,
    /// Files that have not been handled yet.
    pub new: Vec<String>,
}

/// Result of migrating Lua folder files into `stplug-in`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LuaMigrationResult {
    /// True when the migration ran (false for empty input or failure).
    pub ok: bool,
    /// Files moved into `stplug-in`.
    pub moved: usize,
    /// Files skipped because the target already existed.
    pub skipped: usize,
    /// Requested files that were no longer present.
    pub missing: usize,
    /// Human-readable summary.
    pub message: String,
    /// Handled file names after the migration.
    pub known: Vec<String>,
}

/// Result of a utility action.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ActionOutcome {
    /// True when the action succeeded.
    pub ok: bool,
    /// Human-readable status message.
    pub message: String,
}

/// Saved Ryuu Discord session state.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RyuuSessionStatus {
    /// True when a non-empty session cookie is saved.
    pub logged_in: bool,
}

/// Result of probing a saved provider API key.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ApiKeyTestResult {
    /// True when the provider accepted the key.
    pub ok: bool,
    /// Human-readable result message.
    pub message: String,
}

/// Preview counts for the anonymous provider key submission flow.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProviderPreview {
    /// Clean valid keys ready to submit.
    pub valid: usize,
    /// Invalid key lines skipped.
    pub invalid: usize,
    /// Duplicate items skipped.
    pub duplicates: usize,
    /// Items already submitted in an earlier run.
    pub already_submitted: usize,
}

/// One depot decryption key extracted from `config.vdf`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VdfDepotKey {
    /// Depot id.
    pub depot_id: String,
    /// Decryption key value.
    pub decryption_key: String,
}

/// One pinned Lua game row in the Auto Update Games modal.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LetUpdatesGame {
    /// Steam app id.
    pub app_id: String,
    /// Display name.
    pub name: String,
    /// Lua file path.
    pub path: String,
    /// True when all pins are commented out.
    pub allow_update: bool,
    /// Active `setManifestid` count.
    pub active_pins: usize,
    /// Commented `setManifestid` count.
    pub commented_pins: usize,
    /// Depot ids referenced by pins.
    pub pin_depots: Vec<String>,
}

/// Auto Update Games modal list payload.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LetUpdatesList {
    /// Discovered pinned games.
    pub games: Vec<LetUpdatesGame>,
    /// True when `00_LetUpdate_override.lua` exists.
    pub helper_exists: bool,
}

/// Result of toggling the global LetUpdate helper Lua.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LetUpdatesHelperResult {
    /// True when the requested state was applied.
    pub ok: bool,
    /// True when the helper file exists afterwards.
    pub helper_exists: bool,
    /// Human-readable summary.
    pub message: String,
}

/// Result of applying selected auto-update games.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LetUpdatesApplyResult {
    /// True when no rewrite error occurred.
    pub ok: bool,
    /// Number of Lua files rewritten.
    pub changed_games: usize,
    /// Number of pin lines rewritten.
    pub changed_lines: usize,
    /// True when the global override was written.
    pub global_override: bool,
    /// True when the global override exists afterwards.
    pub helper_exists: bool,
    /// Games after the change.
    pub games: Vec<LetUpdatesGame>,
    /// Per-file errors.
    pub errors: Vec<String>,
}

fn let_updates_game_from_pin(game: PinGame) -> LetUpdatesGame {
    LetUpdatesGame {
        app_id: game.app_id,
        name: game.name,
        path: game.path,
        allow_update: game.allow_update,
        active_pins: game.active_pins,
        commented_pins: game.commented_pins,
        pin_depots: game.pin_depots,
    }
}

/// Injectable Steam restart hooks.
pub struct RestartHooks<'a> {
    /// Returns true when Steam is currently running.
    pub is_running: &'a dyn Fn() -> bool,
    /// Requests Steam to stop.
    pub kill: &'a dyn Fn(),
    /// Waits for Steam to exit and returns whether it stopped.
    pub wait_stopped: &'a dyn Fn() -> bool,
    /// Launches Steam and returns `(success, message)`.
    pub launch: &'a dyn Fn() -> (bool, String),
    /// Progress log callback.
    pub log: &'a dyn Fn(&str),
}

/// Desktop utility service for AppList, Steam updates, keys and shortcuts.
#[derive(Debug, Clone)]
pub struct UtilityService {
    /// Steam root folder.
    pub steam_path: PathBuf,
    /// SteaMidra data directory.
    pub data_dir: PathBuf,
}

impl UtilityService {
    /// Creates a service bound to a Steam root and data directory.
    pub fn new(steam_path: impl Into<PathBuf>, data_dir: impl Into<PathBuf>) -> UtilityService {
        UtilityService {
            steam_path: steam_path.into(),
            data_dir: data_dir.into(),
        }
    }

    fn settings_store(&self) -> SettingsStore {
        SettingsStore::new(
            self.data_dir.join("settings.bin"),
            self.data_dir.join(".sff_encryption_key"),
        )
    }

    fn provider_cache_dir(&self) -> PathBuf {
        self.data_dir.join("provider_cache")
    }

    fn provider_state_file(&self) -> PathBuf {
        self.provider_cache_dir().join("contributor_state.json")
    }

    fn recent_files_file(&self) -> PathBuf {
        self.data_dir.join("recent_files.json")
    }

    /// Recently used Lua/ZIP files, newest first.
    pub fn recent_files(&self) -> Vec<String> {
        RecentFiles::open(self.recent_files_file())
            .ok()
            .and_then(|recent| recent.get_all().ok())
            .unwrap_or_default()
            .into_iter()
            .map(|path| path.display().to_string())
            .collect()
    }

    /// Adds a file to the recent files list.
    pub fn add_recent_file(&self, file: &Path) -> bool {
        RecentFiles::open(self.recent_files_file())
            .ok()
            .and_then(|recent| recent.add(file).ok())
            .is_some()
    }

    /// Clears the recent files list.
    pub fn clear_recent_files(&self) -> bool {
        RecentFiles::open(self.recent_files_file())
            .ok()
            .and_then(|recent| recent.clear().ok())
            .is_some()
    }

    fn lua_migration_known(&self) -> BTreeSet<String> {
        let mut known = BTreeSet::new();
        let value = self
            .settings_store()
            .get("lua_folder_migration_known")
            .ok()
            .flatten();
        if let Some(rmpv::Value::String(text)) = value
            && let Some(raw) = text.as_str()
            && let Ok(names) = serde_json::from_str::<Vec<String>>(raw)
        {
            for name in names {
                known.insert(name);
            }
        }
        known
    }

    fn write_lua_migration_known(&self, known: &BTreeSet<String>) {
        let names: Vec<&str> = known.iter().map(String::as_str).collect();
        let encoded = serde_json::to_string(&names).unwrap_or_else(|_| "[]".to_string());
        let _ = self.settings_store().set(
            "lua_folder_migration_known",
            rmpv::Value::String(encoded.into()),
        );
    }

    fn merge_lua_migration_known(&self, names: &[String]) -> Vec<String> {
        let mut known = self.lua_migration_known();
        for name in names {
            if let Some(safe) = Path::new(name)
                .file_name()
                .and_then(|value| value.to_str())
                .filter(|value| !value.is_empty())
            {
                known.insert(safe.to_string());
            }
        }
        self.write_lua_migration_known(&known);
        known.into_iter().collect()
    }

    /// Lists unhandled `.lua` files in `Steam/config/lua` (legacy SteamTools/OST).
    pub fn check_lua_folder_migration(&self) -> LuaMigrationCheck {
        let files = steam_tools::list_lua_folder_files(&self.steam_path);
        let known = self.lua_migration_known();
        let new: Vec<String> = files
            .iter()
            .filter(|name| !known.contains(*name))
            .cloned()
            .collect();
        LuaMigrationCheck {
            files,
            known: known.into_iter().collect(),
            new,
        }
    }

    /// Moves selected `config/lua` files into `config/stplug-in`, recording
    /// moved/skipped names in `lua_folder_migration_known`.
    pub fn migrate_lua_folder(&self, names: &[String]) -> LuaMigrationResult {
        if names.is_empty() {
            return LuaMigrationResult {
                ok: false,
                moved: 0,
                skipped: 0,
                missing: 0,
                message: "Nothing to migrate.".to_string(),
                known: self.lua_migration_known().into_iter().collect(),
            };
        }
        match steam_tools::migrate_lua_folder_files(&self.steam_path, names) {
            Ok(report) => {
                let known = self.merge_lua_migration_known(&report.handled);
                let mut message = format!("Migrated {} Lua file(s) to stplug-in", report.moved);
                if report.skipped > 0 {
                    message.push_str(&format!(
                        ", skipped {} (already in stplug-in)",
                        report.skipped
                    ));
                }
                if report.missing > 0 {
                    message.push_str(&format!(", {} no longer present", report.missing));
                }
                LuaMigrationResult {
                    ok: true,
                    moved: report.moved,
                    skipped: report.skipped,
                    missing: report.missing,
                    message,
                    known,
                }
            }
            Err(err) => LuaMigrationResult {
                ok: false,
                moved: 0,
                skipped: 0,
                missing: 0,
                message: format!("Migration failed: {err}"),
                known: self.lua_migration_known().into_iter().collect(),
            },
        }
    }

    /// Marks selected Lua files as handled without moving them.
    pub fn lua_folder_migration_dismiss(&self, names: &[String]) -> Vec<String> {
        self.merge_lua_migration_known(names)
    }

    /// Requests a non-public Steam branch from Ryuu using the saved premium
    /// key, falling back to a saved Discord web session.
    pub fn request_ryuu_branch(
        &self,
        http: &dyn HttpClient,
        app_id: &str,
        branch: &str,
    ) -> Result<String, String> {
        let app_id = app_id.trim();
        if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("Enter a numeric App ID.".to_string());
        }
        let branch = branch.trim();
        if branch.is_empty() || branch == "public" {
            return Err("Select a non-public branch first.".to_string());
        }
        let settings = self.settings_store();
        let key = settings
            .get_hidden("ryuu_api_key")
            .ok()
            .flatten()
            .unwrap_or_default();
        if !key.trim().is_empty() {
            return sff_core::endpoints::ryuu_request_branch(http, app_id, branch, &key);
        }
        let session = settings
            .get_hidden("ryuu_session")
            .ok()
            .flatten()
            .unwrap_or_default();
        if !session.trim().is_empty() {
            return sff_core::endpoints::ryuu_request_branch_with_session(
                http, app_id, branch, &session,
            );
        }
        sff_core::endpoints::ryuu_request_branch(http, app_id, branch, &key)
    }

    /// Reads whether a Ryuu Discord session cookie is saved.
    pub fn ryuu_session_status(&self) -> RyuuSessionStatus {
        let cookie = self
            .settings_store()
            .get_hidden("ryuu_session")
            .ok()
            .flatten()
            .unwrap_or_default();
        RyuuSessionStatus {
            logged_in: !cookie.trim().is_empty(),
        }
    }

    /// Saves a Ryuu Discord session cookie captured from the login window.
    pub fn save_ryuu_session(&self, cookie: &str) -> Result<RyuuSessionStatus, String> {
        let cookie = cookie.trim();
        if cookie.is_empty() {
            return Err("Ryuu login did not return a session cookie.".to_string());
        }
        crate::SettingsService::new(&self.data_dir)
            .set_value("ryuu_session", cookie)
            .map_err(|err| format!("failed to save Ryuu session: {err}"))?;
        Ok(self.ryuu_session_status())
    }

    /// Removes the saved Ryuu Discord session cookie.
    pub fn clear_ryuu_session(&self) -> Result<RyuuSessionStatus, String> {
        self.settings_store()
            .clear("ryuu_session")
            .map_err(|err| format!("failed to clear Ryuu session: {err}"))?;
        Ok(self.ryuu_session_status())
    }

    /// Reads the provider cache state and local provider file availability.
    pub fn provider_cache_status(&self, now: u64) -> ProviderCacheStatus {
        let state = sff_core::lua_provider::provider_update_state(&self.settings_store(), now);
        let paths = sff_core::lua_provider::local_provider_candidates(&self.data_dir);
        let mut available = false;
        let mut size_bytes = 0u64;
        for path in paths {
            if let Ok(meta) = fs::metadata(&path)
                && meta.is_file()
            {
                available = true;
                size_bytes = size_bytes.max(meta.len());
            }
        }
        let number = |key: &str| -> u64 {
            state
                .get(key)
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0)
        };
        ProviderCacheStatus {
            available,
            size_bytes,
            last_attempt_at: number("last_attempt_at"),
            last_success_at: number("last_success_at"),
            last_error: state
                .get("last_error")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string(),
            due: state
                .get("due")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true),
            interval_seconds: number("interval_seconds"),
        }
    }

    /// Tests the saved Ryuu reseller key (or premium API key when
    /// `premium` is true) against the public request-update probe endpoint.
    pub fn test_ryuu_key(&self, http: &dyn HttpClient, premium: bool) -> ApiKeyTestResult {
        let setting = if premium { "ryuu_api_key" } else { "ryuu_key" };
        let settings = self.settings_store();
        let key = settings
            .get_hidden(setting)
            .ok()
            .flatten()
            .unwrap_or_default()
            .trim()
            .to_string();
        if key.is_empty() {
            return ApiKeyTestResult {
                ok: false,
                message: "No Ryuu key saved.".to_string(),
            };
        }
        let result = self.probe_ryuu_key(http, &key, premium);
        if result.ok {
            let _ = settings.clear("ryuu_key_dead");
        }
        result
    }

    fn probe_ryuu_key(&self, http: &dyn HttpClient, key: &str, premium: bool) -> ApiKeyTestResult {
        if !premium {
            let url = format!(
                "https://generator.ryuu.lol/resellerrequestupdate?appid=440&auth_code={}",
                percent_encode(key)
            );
            if let Ok(response) = http.send(&HttpRequest::get(url))
                && response.status == 200
            {
                return ApiKeyTestResult {
                    ok: true,
                    message: "Ryuu key accepted.".to_string(),
                };
            }
        }
        let mut request = HttpRequest::get("https://generator.ryuu.lol/requestupdate?appid=440");
        request
            .headers
            .push(("X-Auth-Key".to_string(), key.to_string()));
        match http.send(&request) {
            Ok(response) if response.status == 200 => ApiKeyTestResult {
                ok: true,
                message: if premium {
                    "Ryuu API key accepted.".to_string()
                } else {
                    "Ryuu key accepted.".to_string()
                },
            },
            Ok(response) if response.status == 400 => ApiKeyTestResult {
                ok: false,
                message: "appid not in db".to_string(),
            },
            Ok(response) => {
                let body = String::from_utf8_lossy(&response.body);
                let preview: String = body.chars().take(300).collect();
                ApiKeyTestResult {
                    ok: false,
                    message: format!("HTTP {}: {preview}", response.status),
                }
            }
            Err(err) => ApiKeyTestResult {
                ok: false,
                message: err.to_string(),
            },
        }
    }

    /// Counts clean provider keys available for anonymous submission.
    pub fn provider_preview(&self) -> ProviderPreview {
        let saved = self.data_dir.join("saved_lua");
        let report =
            collect_submit_candidates(Some(&self.steam_path), &saved, &self.provider_state_file());
        ProviderPreview {
            valid: report.valid,
            invalid: report.invalid,
            duplicates: report.duplicates,
            already_submitted: report.already_submitted,
        }
    }

    /// Downloads the latest provider database into the local cache.
    pub fn provider_update(
        &self,
        http: &dyn HttpClient,
        now: u64,
        log: &dyn Fn(&str),
    ) -> ActionOutcome {
        let dir = self.provider_cache_dir();
        if let Err(err) = fs::create_dir_all(&dir) {
            return ActionOutcome {
                ok: false,
                message: format!("Could not create provider cache: {err}"),
            };
        }
        let targets = [dir.join("fallback_depotkeys.json")];
        let result = download_provider_update(
            http,
            &PROVIDER_URLS,
            30_000,
            &targets,
            &self.settings_store(),
            now,
        );
        let ok = result.get("ok").and_then(serde_json::Value::as_bool) == Some(true);
        let message = if ok {
            let count = result
                .get("count")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            log(&format!("Provider cache updated with {count} entries"));
            format!("Provider cache updated ({count} entries).")
        } else {
            let errors = result
                .get("errors")
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .collect::<Vec<_>>()
                        .join("; ")
                })
                .unwrap_or_default();
            format!("Provider update failed: {errors}")
        };
        ActionOutcome { ok, message }
    }

    /// Submits clean local provider keys anonymously.
    pub fn provider_submit(&self, http: &dyn HttpClient, log: &dyn Fn(&str)) -> ActionOutcome {
        let saved = self.data_dir.join("saved_lua");
        let state = self.provider_state_file();
        let candidates = collect_submit_candidates(Some(&self.steam_path), &saved, &state);
        if candidates.items.is_empty() {
            return ActionOutcome {
                ok: true,
                message: "No new clean provider keys to submit.".to_string(),
            };
        }
        let result = submit_items(http, &candidates.items, env!("CARGO_PKG_VERSION"), &state);
        let ok = result.get("ok").and_then(serde_json::Value::as_bool) == Some(true);
        let message = if ok {
            let accepted = result
                .get("accepted")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            format!("Provider keys submitted ({accepted} accepted).")
        } else {
            let error = result
                .get("error")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("submission failed");
            format!("Provider submit failed: {error}")
        };
        log(&message);
        ActionOutcome { ok, message }
    }

    /// Clears submitted-key tracking so all keys can be submitted again.
    pub fn provider_reset(&self) -> ActionOutcome {
        match reset_contributor_state(&self.provider_state_file()) {
            Ok(()) => ActionOutcome {
                ok: true,
                message: "Submitted-keys tracking reset.".to_string(),
            },
            Err(err) => ActionOutcome {
                ok: false,
                message: format!("Could not reset submitted keys: {err}"),
            },
        }
    }

    /// Builds a Steam protocol URL for launching or installing an app.
    pub fn steam_uri(kind: &str, app_id: &str) -> Result<String, String> {
        let trimmed = app_id.trim();
        if trimmed.is_empty() || !trimmed.chars().all(|ch| ch.is_ascii_digit()) {
            return Err("App ID must be numeric".to_string());
        }
        let action = match kind.trim().to_ascii_lowercase().as_str() {
            "launch" | "run" | "rungameid" => "rungameid",
            "install" => "install",
            other => return Err(format!("Unknown Steam URL action: {other}")),
        };
        Ok(format!("steam://{action}/{trimmed}"))
    }

    /// Current local LumaCore AppList ids.
    pub fn applist_ids(&self) -> Vec<i64> {
        lumacore::get_local_ids(&self.steam_path)
            .into_iter()
            .collect()
    }

    /// Adds comma/space separated ids to the LumaCore AppList folder.
    pub fn add_applist_ids(&self, raw: &str) -> AppListResult {
        let cleaned = raw.replace([',', ';', '\n', '\r', '\t'], " ");
        let ids = parse_ids_input(&cleaned);
        let added = lumacore::add_ids(&self.steam_path, &ids);
        AppListResult {
            ids: self.applist_ids(),
            added,
            removed: 0,
        }
    }

    /// Removes comma/space separated ids from the LumaCore AppList folder.
    pub fn remove_applist_ids(&self, raw: &str) -> AppListResult {
        let cleaned = raw.replace([',', ';', '\n', '\r', '\t'], " ");
        let ids = parse_ids_input(&cleaned);
        let removed = lumacore::remove_ids(&self.steam_path, &ids);
        AppListResult {
            ids: self.applist_ids(),
            added: 0,
            removed,
        }
    }

    /// Reads `steam.cfg` update-block state (`blocked`, `unblocked`, `unknown`).
    pub fn steam_updates_state(&self) -> String {
        steam_updates::get_state(&self.steam_path).to_string()
    }

    /// Blocks or unblocks Steam client auto-updates through `steam.cfg`.
    pub fn set_steam_updates(&self, blocked: bool) -> Result<String, String> {
        let result = if blocked {
            steam_updates::block_updates(&self.steam_path)
        } else {
            steam_updates::unblock_updates(&self.steam_path)
        };
        result.map_err(|err| format!("Failed to update steam.cfg: {err}"))?;
        Ok(self.steam_updates_state())
    }

    /// Extracts depot decryption keys from a `config.vdf` file.
    pub fn list_vdf_depot_keys(&self, path: Option<&Path>) -> Result<Vec<VdfDepotKey>, String> {
        let file = path
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.steam_path.join("config").join("config.vdf"));
        let text = fs::read_to_string(&file)
            .map_err(|err| format!("Could not read {}: {err}", file.display()))?;
        let doc = Vdf::parse(&text).map_err(|err| format!("Invalid VDF: {err}"))?;
        let mut keys = Vec::new();
        let Some(depots) = doc
            .get_block("InstallConfigStore")
            .and_then(|block| block.get_block("Software"))
            .and_then(|block| block.get_block("Valve"))
            .and_then(|block| block.get_block("Steam"))
            .and_then(|block| block.get_block("depots"))
        else {
            return Ok(keys);
        };
        for (depot_id, value) in depots.entries() {
            let Value::Block(entry) = value else {
                continue;
            };
            let Some(key) = entry.get_str("DecryptionKey").filter(|key| !key.is_empty()) else {
                continue;
            };
            keys.push(VdfDepotKey {
                depot_id: depot_id.clone(),
                decryption_key: key.to_string(),
            });
        }
        keys.sort_by(|a, b| a.depot_id.cmp(&b.depot_id));
        Ok(keys)
    }

    /// True when Auto Update Games (LetUpdate override) is enabled for the app.
    pub fn let_updates_enabled(&self, app_id: i64) -> bool {
        game_overrides::is_enabled(&self.settings_store(), app_id)
    }

    /// Enables or disables the per-game LetUpdate override.
    pub fn set_let_updates(&self, app_id: i64, enabled: bool) -> ActionOutcome {
        let ok =
            game_overrides::set_enabled(&self.settings_store(), &self.steam_path, app_id, enabled);
        ActionOutcome {
            ok,
            message: if ok {
                if enabled {
                    format!("Auto Update Games enabled for App {app_id}.")
                } else {
                    format!("Auto Update Games disabled for App {app_id}.")
                }
            } else {
                format!("Could not update LetUpdate override for App {app_id}.")
            },
        }
    }

    fn let_updates_metadata(&self) -> StoreMetadata {
        let mut metadata = StoreMetadata::new();
        metadata.load_cached(&self.data_dir.join("store_metadata"), None);
        metadata
    }

    fn let_updates_helper_path(&self) -> PathBuf {
        self.steam_path
            .join("config")
            .join("stplug-in")
            .join(game_overrides::OVERRIDE_FILENAME)
    }

    fn discover_let_updates_games(&self, metadata: &StoreMetadata) -> Vec<LetUpdatesGame> {
        let lookup = |app_id: &str| metadata.app_name(app_id);
        update_pins::discover_games(Some(&self.steam_path), &lookup)
            .into_iter()
            .map(let_updates_game_from_pin)
            .collect()
    }

    /// Lists stplug-in Lua files that carry manifest pins for Auto Update Games.
    pub fn let_updates_games(&self) -> LetUpdatesList {
        let metadata = self.let_updates_metadata();
        LetUpdatesList {
            games: self.discover_let_updates_games(&metadata),
            helper_exists: self.let_updates_helper_path().exists(),
        }
    }

    /// Installs or removes the global `00_LetUpdate_override.lua` helper.
    pub fn set_let_updates_helper(&self, enabled: bool) -> LetUpdatesHelperResult {
        let ok = if enabled {
            game_overrides::install(&self.steam_path)
        } else {
            game_overrides::remove(&self.steam_path)
        };
        let _ = self
            .settings_store()
            .set("let_update_helper_disabled", rmpv::Value::Boolean(!enabled));
        let helper_exists = self.let_updates_helper_path().exists();
        LetUpdatesHelperResult {
            ok,
            helper_exists,
            message: if ok {
                if enabled {
                    "LetUpdate helper Lua installed.".to_string()
                } else {
                    "LetUpdate helper Lua removed.".to_string()
                }
            } else if enabled {
                "Could not install the LetUpdate helper Lua.".to_string()
            } else {
                "Could not remove the LetUpdate helper Lua.".to_string()
            },
        }
    }

    /// Marks one extra game as allowed to update while keeping existing selections.
    pub fn add_let_updates_game(&self, app_id: &str) -> LetUpdatesApplyResult {
        let target = app_id.trim();
        let metadata = self.let_updates_metadata();
        let mut allow: Vec<String> = self
            .discover_let_updates_games(&metadata)
            .into_iter()
            .filter(|game| game.allow_update)
            .map(|game| game.app_id)
            .collect();
        if !target.is_empty() && !allow.iter().any(|id| id == target) {
            allow.push(target.to_string());
        }
        self.apply_let_updates(&allow)
    }

    /// Rewrites selected games' pins so Steam can update them.
    pub fn apply_let_updates(&self, allow_updates: &[String]) -> LetUpdatesApplyResult {
        let metadata = self.let_updates_metadata();
        let lookup = |app_id: &str| metadata.app_name(app_id);
        let writer = |steam_path: Option<&Path>, depots: &[String]| -> bool {
            let Some(path) = steam_path else {
                return false;
            };
            let ids: Vec<i64> = depots
                .iter()
                .filter_map(|depot| depot.parse::<i64>().ok())
                .collect();
            game_overrides::install_with_exclusions(path, &ids)
        };
        let result =
            update_pins::apply_selection(Some(&self.steam_path), allow_updates, &writer, &lookup);
        LetUpdatesApplyResult {
            ok: result.ok,
            changed_games: result.changed_games,
            changed_lines: result.changed_lines,
            global_override: result.global_override,
            helper_exists: self.let_updates_helper_path().exists(),
            games: result
                .games
                .into_iter()
                .map(let_updates_game_from_pin)
                .collect(),
            errors: result
                .errors
                .into_iter()
                .map(|error| {
                    if error.app_id.is_empty() {
                        format!("{}: {}", error.path, error.error)
                    } else {
                        format!("{} ({}): {}", error.app_id, error.path, error.error)
                    }
                })
                .collect(),
        }
    }

    /// Creates a Start Menu shortcut that launches the app through Steam.
    pub fn create_start_menu_entry(&self, app_id: &str, game_name: &str) -> ActionOutcome {
        match create_start_menu_entry(app_id, game_name, Some(&self.steam_path)) {
            Ok(message) => ActionOutcome { ok: true, message },
            Err(err) => ActionOutcome {
                ok: false,
                message: err,
            },
        }
    }

    /// Restarts Steam using injected process hooks.
    pub fn restart_steam_with(&self, hooks: &RestartHooks<'_>) -> ActionOutcome {
        if (hooks.is_running)() {
            (hooks.log)("Stopping Steam...");
            (hooks.kill)();
            if !(hooks.wait_stopped)() {
                return ActionOutcome {
                    ok: false,
                    message: "Steam did not close in time — try again".to_string(),
                };
            }
        }
        (hooks.log)("Starting Steam...");
        let (ok, message) = (hooks.launch)();
        ActionOutcome { ok, message }
    }

    /// Restarts Steam on the current host.
    pub fn restart_steam(&self, log: &dyn Fn(&str)) -> ActionOutcome {
        #[cfg(windows)]
        {
            let steam_path = &self.steam_path;
            let is_running = || is_proc_running("steam.exe");
            let kill = || {
                let _ = kill_process_by_name("steam.exe");
            };
            let wait_stopped = || {
                let mut waited = 0.0;
                while is_proc_running("steam.exe") && waited < 10.0 {
                    std::thread::sleep(Duration::from_millis(500));
                    waited += 0.5;
                }
                !is_proc_running("steam.exe")
            };
            let launch = || match resolve_steam_exe(steam_path) {
                Some(exe) => launch_steam_unelevated(&exe, Some(steam_path)),
                None => (false, "steam.exe not found in Steam folder".to_string()),
            };
            self.restart_steam_with(&RestartHooks {
                is_running: &is_running,
                kill: &kill,
                wait_stopped: &wait_stopped,
                launch: &launch,
                log,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = log;
            ActionOutcome {
                ok: false,
                message: "Restart Steam is only available on Windows builds".to_string(),
            }
        }
    }

    /// Builds the `reg.exe` commands that install the Explorer context menu.
    pub fn context_menu_install_commands(exe: &Path) -> Vec<Vec<String>> {
        let exe_text = exe.display().to_string();
        let command = format!("\"{exe_text}\" -f \"%V\"");
        let root = "HKCU\\SOFTWARE\\Classes\\*\\shell\\SteaMidra";
        vec![
            vec![
                "add".to_string(),
                root.to_string(),
                "/ve".to_string(),
                "/d".to_string(),
                "Add to SteaMidra".to_string(),
                "/f".to_string(),
            ],
            vec![
                "add".to_string(),
                root.to_string(),
                "/v".to_string(),
                "Icon".to_string(),
                "/d".to_string(),
                exe_text,
                "/f".to_string(),
            ],
            vec![
                "add".to_string(),
                format!("{root}\\command"),
                "/ve".to_string(),
                "/d".to_string(),
                command,
                "/f".to_string(),
            ],
        ]
    }

    /// Builds the `reg.exe` commands that remove the Explorer context menu.
    pub fn context_menu_uninstall_commands() -> Vec<Vec<String>> {
        vec![
            vec![
                "delete".to_string(),
                "HKCU\\SOFTWARE\\Classes\\*\\shell\\SFF".to_string(),
                "/f".to_string(),
            ],
            vec![
                "delete".to_string(),
                "HKCU\\SOFTWARE\\Classes\\*\\shell\\SteaMidra".to_string(),
                "/f".to_string(),
            ],
        ]
    }

    fn run_reg_commands(commands: &[Vec<String>]) -> Result<(), String> {
        for args in commands {
            let request = ProcessRequest::new("reg.exe")
                .args(args)
                .timeout(Duration::from_secs(15));
            let output =
                run_process(&request).map_err(|err| format!("Failed to run reg.exe: {err}"))?;
            if output.timed_out {
                return Err("reg.exe timed out".to_string());
            }
            if output.exit_code != Some(0) {
                let detail = output.stderr.trim();
                return Err(if detail.is_empty() {
                    format!("reg.exe exited with {:?}", output.exit_code)
                } else {
                    detail.to_string()
                });
            }
        }
        Ok(())
    }

    /// Installs the Explorer "Add to SteaMidra" context menu.
    pub fn install_context_menu(&self, exe: &Path) -> Result<String, String> {
        if !cfg!(windows) {
            return Err("Explorer context menu is only supported on Windows".to_string());
        }
        let commands = Self::context_menu_install_commands(exe);
        Self::run_reg_commands(&commands)?;
        Ok("Explorer context menu installed.".to_string())
    }

    /// Removes the Explorer "Add to SteaMidra" context menu.
    pub fn uninstall_context_menu(&self) -> Result<String, String> {
        if !cfg!(windows) {
            return Err("Explorer context menu is only supported on Windows".to_string());
        }
        let commands = Self::context_menu_uninstall_commands();
        Self::run_reg_commands(&commands)?;
        Ok("Explorer context menu removed.".to_string())
    }
}

fn percent_encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}
