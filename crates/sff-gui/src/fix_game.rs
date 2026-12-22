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

//! Desktop Fix Game, DRM, DLC and support-tool services.
//!
//! Wraps the core fix-game pipeline, Steam Store DRM probe, PICS DLC
//! classification, restore flow, Online-Fix helper and Crack Fix downloader
//! behind types that serialize cleanly to the Tauri UI.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use sff_core::acf::Acf;
use sff_core::app_injector::luma_get_local_ids;
use sff_core::archive::extract_archive_with_tools;
use sff_core::cache::ApiCache;
use sff_core::config_generator::gbe_saves_root_with;
use sff_core::crack_fix::{
    CrackFixContext, apply_crack_fix_with, fetch_crack_games, find_crack_entry, format_choice,
    pick_crack_fix, search_crack_games,
};
use sff_core::dlc::{DlcType, classify_dlcs};
use sff_core::fix_game_cache::FixGameCache;
use sff_core::fix_game_service::{
    DefaultFixGameBackend, FixGameBackend, FixGameOptions, FixGameService as CoreFixGameService,
    check_drm as core_check_drm, find_gse_exe_with, restore_game as core_restore_game,
    restore_game_with as core_restore_game_with,
};
use sff_core::goldberg_applier::GoldbergApplier;
use sff_core::http::HttpClient;
use sff_core::online_fix::{
    MultiplayerFixContext, apply_multiplayer_fix as core_multiplayer_fix, which,
};
use sff_core::pixeldrain::download_pixeldrain_with;
use sff_core::process_runner::{ProcessRequest, run_process};
use sff_core::resolve::AppInfoProvider;
use sff_core::settings::SettingsStore;
use sff_core::steam_client::{CmClient, SteamInfoProvider};
use sff_core::steamauto::{
    SteamautoCliRunner, SteamautoOutput, SteamautoRunContext, get_steamauto_cli_path_with,
    run_steamauto_with,
};
use sff_core::steamstub::find_steamless_with;
use sff_core::strings::steam_web_api_key;
use sff_core::vdf::Vdf;
use sff_core::writer::{ManifestMap, find_app_manifest_acf, patch_acf_depot_manifests};

fn default_steam_id() -> String {
    "76561198001737783".to_string()
}

/// Crack availability summary for a Store download modal.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CrackInfo {
    /// True when a catalogue entry matched the game name.
    pub found: bool,
    /// Matched catalogue name.
    pub name: String,
    /// Build id the crack targets.
    pub crack_buildid: String,
    /// Latest public build id from cached appinfo.
    pub latest_buildid: String,
    /// Whether the crack build matches the latest public build.
    pub match_latest: Option<bool>,
    /// Preferred downloadable fix entry.
    pub fix: Option<Value>,
    /// First source/instructions URL, when listed.
    pub source_crack: Vec<String>,
}

/// Global GSE Saves identity loaded from `configs.user.ini`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GseIdentity {
    /// Player display name (`account_name`).
    pub name: String,
    /// Steam64 id (`account_steamid`).
    pub steam_id: String,
}

/// Request for running the full Fix Game pipeline from the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FixGameRequest {
    /// Steam app id (digits).
    pub app_id: String,
    /// Game install directory.
    pub game_dir: String,
    /// Emulation mode (`regular`, `coldclient_simple`, ...).
    pub emu_mode: String,
    /// Game language reported by the emulator.
    pub language: String,
    /// Player display name.
    pub player_name: String,
    /// Steam64 id reported by the emulator.
    pub steam_id: String,
    /// Optional Steam Web API key override.
    pub steam_web_api_key: Option<String>,
    /// Skip Steam Store DRM detection.
    pub skip_drm_check: bool,
    /// Skip SteamStub unpacking.
    pub skip_steamstub: bool,
    /// Use Steamless experimental mode.
    pub steamless_experimental: bool,
    /// Skip Goldberg auto-update.
    pub skip_goldberg_update: bool,
    /// Create launch scripts in step 5.
    pub create_launch_bat: bool,
    /// Skip API calls in the config generator.
    pub simple_settings: bool,
    /// Native Linux build flag (false selects Proton/Wine on Linux).
    pub linux_native: bool,
    /// GSE auth mode (`anonymous` or `login`).
    pub gse_auth_mode: String,
    /// GSE login username.
    pub gse_username: String,
    /// GSE login password.
    pub gse_password: String,
    /// Optional custom avatar path.
    pub avatar_path: Option<String>,
}

impl Default for FixGameRequest {
    fn default() -> FixGameRequest {
        FixGameRequest {
            app_id: String::new(),
            game_dir: String::new(),
            emu_mode: "regular".to_string(),
            language: "english".to_string(),
            player_name: "Player".to_string(),
            steam_id: default_steam_id(),
            steam_web_api_key: None,
            skip_drm_check: false,
            skip_steamstub: false,
            steamless_experimental: true,
            skip_goldberg_update: false,
            create_launch_bat: true,
            simple_settings: false,
            linux_native: false,
            gse_auth_mode: "anonymous".to_string(),
            gse_username: String::new(),
            gse_password: String::new(),
            avatar_path: None,
        }
    }
}

/// Outcome of a Fix Game pipeline run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FixGameResult {
    /// True when every pipeline step succeeded.
    pub ok: bool,
    /// Steam app id.
    pub app_id: i64,
    /// Game directory that was fixed.
    pub game_dir: String,
    /// Emulation mode that ran.
    pub emu_mode: String,
    /// Human-readable summary.
    pub message: String,
}

/// Structured DRM check result for the desktop UI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DrmReport {
    /// Steam app id.
    pub app_id: i64,
    /// Core result code (`clean`, `drm_detected`, `denuvo`, `third_party`, `error`).
    pub result: String,
    /// User-facing explanation.
    pub message: String,
}

/// Maps a DRM result code to its user-facing explanation.
pub fn check_drm_message(result: &str) -> String {
    match result {
        "clean" => "No DRM detected".to_string(),
        "drm_detected" => {
            "DRM detected — coldclient mode will be forced during Fix Game".to_string()
        }
        "denuvo" => "Denuvo DRM detected — cannot be fixed with Goldberg".to_string(),
        "third_party" => "Third-party account required — cannot be fixed with Goldberg".to_string(),
        "error" => "DRM check failed — store lookup unavailable".to_string(),
        _ => "Unknown DRM result".to_string(),
    }
}

/// One DLC row returned by the DLC check.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DlcRow {
    /// DLC app id.
    pub id: u64,
    /// DLC name.
    pub name: String,
    /// Release state from PICS.
    pub release_state: String,
    /// `depot`, `not_depot` or `unreleased`.
    pub kind: String,
    /// True when the DLC is present in the local Lua app list.
    pub in_applist: bool,
}

/// Outcome of restoring a fixed game.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RestoreResult {
    /// True when something was actually reverted.
    pub restored: bool,
    /// Human-readable summary.
    pub message: String,
}

/// Request for the Online-Fix / Multiplayer Fix helper.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MultiplayerFixRequest {
    /// Game display name.
    pub game_name: String,
}

/// Request for applying a catalogue Crack Fix.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CrackFixRequest {
    /// Game display name used to search the catalogue.
    pub game_name: String,
    /// Destination game folder.
    pub game_folder: String,
    /// Zero-based catalogue row.
    pub game_index: u32,
    /// Zero-based fix row when a game has multiple sources.
    pub fix_index: u32,
}

/// Outcome of a Crack Fix run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CrackFixResult {
    /// True when the fix was downloaded and extracted.
    pub ok: bool,
    /// Human-readable summary.
    pub message: String,
}

/// One matching entry from the CrakFiles catalogue.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CrackFixCandidate {
    /// Row index in the prompt options list.
    pub game_index: u32,
    /// Fix source index (first downloadable source).
    pub fix_index: u32,
    /// Catalogue game name.
    pub name: String,
    /// Prompt label with build id and badges.
    pub label: String,
    /// Catalogue build id (may be empty).
    pub build_id: String,
    /// First listed fix filename or URL.
    pub fix_filename: String,
}

/// Outcome of a SteamStub-only unpack run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SteamStubResult {
    /// True when Steamless ran successfully.
    pub ok: bool,
    /// Number of executables unpacked.
    pub unpacked: usize,
    /// Human-readable summary.
    pub message: String,
}

/// Request for running the SteamAutoCrack CLI helper.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct SteamAutoRequest {
    /// Steam app id (digits, or empty for outside-Steam games).
    pub app_id: String,
    /// Game install directory.
    pub game_dir: String,
    /// Run mode: `full` or `steamless_only`.
    pub mode: String,
}

impl Default for SteamAutoRequest {
    fn default() -> SteamAutoRequest {
        SteamAutoRequest {
            app_id: String::new(),
            game_dir: String::new(),
            mode: "full".to_string(),
        }
    }
}

/// Outcome of a SteamAutoCrack CLI run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SteamAutoResult {
    /// True when the CLI exited successfully.
    pub ok: bool,
    /// CLI exit code.
    pub returncode: i32,
    /// Human-readable summary.
    pub message: String,
}

/// Outcome of a Steam CM ACF lure fix.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LureFixResult {
    /// True when the ACF was patched.
    pub ok: bool,
    /// Steam app id.
    pub app_id: u64,
    /// Latest public build id from Steam CM.
    pub cm_buildid: String,
    /// Number of depot manifest ids patched.
    pub depots_patched: usize,
    /// User-facing summary.
    pub message: String,
}

/// Desktop service wrapping core Fix Game, DRM, DLC and support helpers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixService {
    /// Steam root.
    pub steam_path: PathBuf,
    /// SteaMidra data directory.
    pub data_dir: PathBuf,
    /// Application root containing `third_party/`.
    pub root: PathBuf,
    /// Root folder for Goldberg `GSE Saves` data.
    pub gbe_saves_root: PathBuf,
}

impl FixService {
    /// Creates a service with the platform default GSE Saves root.
    pub fn new(
        steam_path: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
        root: impl Into<PathBuf>,
    ) -> FixService {
        FixService::with_gbe_saves_root(steam_path, data_dir, root, default_gbe_saves_root())
    }

    /// Creates a service with an explicit GSE Saves root (used by tests).
    pub fn with_gbe_saves_root(
        steam_path: impl Into<PathBuf>,
        data_dir: impl Into<PathBuf>,
        root: impl Into<PathBuf>,
        gbe_saves_root: impl Into<PathBuf>,
    ) -> FixService {
        FixService {
            steam_path: steam_path.into(),
            data_dir: data_dir.into(),
            root: root.into(),
            gbe_saves_root: gbe_saves_root.into(),
        }
    }

    fn global_settings_dir(&self) -> PathBuf {
        self.gbe_saves_root.join("settings")
    }

    /// Reads the global GSE Saves identity from `configs.user.ini`.
    pub fn gse_identity(&self) -> GseIdentity {
        let Ok(text) = std::fs::read_to_string(self.global_settings_dir().join("configs.user.ini"))
        else {
            return GseIdentity::default();
        };
        let mut identity = GseIdentity::default();
        let mut in_general = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                in_general = trimmed[1..trimmed.len() - 1].trim() == "user::general";
                continue;
            }
            if !in_general {
                continue;
            }
            let Some((key, value)) = trimmed.split_once('=') else {
                continue;
            };
            match key.trim().to_ascii_lowercase().as_str() {
                "account_name" => identity.name = value.trim().to_string(),
                "account_steamid" => identity.steam_id = value.trim().to_string(),
                _ => {}
            }
        }
        identity
    }

    /// Returns the global `account_avatar.*` image as a data URL, or an empty string.
    pub fn global_avatar_data_url(&self) -> String {
        use base64::Engine as _;
        let dir = self.global_settings_dir();
        for (ext, mime) in [
            ("png", "image/png"),
            ("jpg", "image/jpeg"),
            ("jpeg", "image/jpeg"),
        ] {
            let path = dir.join(format!("account_avatar.{ext}"));
            if let Ok(bytes) = std::fs::read(&path) {
                let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
                return format!("data:{mime};base64,{encoded}");
            }
        }
        String::new()
    }

    /// Copies an avatar image to `GSE Saves/settings/account_avatar.<ext>`,
    /// replacing any previous avatar extension.
    pub fn set_global_avatar(&self, source: &Path) -> Result<(), String> {
        if !source.exists() {
            return Err(format!("File not found: {}", source.display()));
        }
        let ext = source
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg") {
            return Err(format!(
                "Unsupported format '{ext}' — use .png, .jpg, or .jpeg"
            ));
        }
        let dir = self.global_settings_dir();
        std::fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
        for old_ext in ["png", "jpg", "jpeg"] {
            if old_ext != ext {
                let old = dir.join(format!("account_avatar.{old_ext}"));
                if old.exists() {
                    let _ = std::fs::remove_file(old);
                }
            }
        }
        let target = dir.join(format!("account_avatar.{ext}"));
        let same_file = source
            .canonicalize()
            .ok()
            .zip(target.canonicalize().ok())
            .is_some_and(|(left, right)| left == right);
        if !same_file {
            std::fs::copy(source, &target).map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    /// Directory holding cached Goldberg files, app info and PICS data.
    pub fn cache_dir(&self) -> PathBuf {
        self.data_dir.join("fix_game_cache")
    }

    fn third_party_root(&self) -> PathBuf {
        self.root.join("third_party")
    }

    fn settings_store(&self) -> SettingsStore {
        SettingsStore::new(
            self.data_dir.join("settings.bin"),
            self.data_dir.join(".sff_encryption_key"),
        )
    }

    /// Runs the full Fix Game pipeline using the default backend.
    pub fn fix_game(
        &self,
        request: &FixGameRequest,
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> Result<FixGameResult, String> {
        let backend = default_fix_backend(&self.root);
        self.fix_game_with(request, http, &backend, log)
    }

    /// Runs the full Fix Game pipeline with an injected backend.
    pub fn fix_game_with(
        &self,
        request: &FixGameRequest,
        http: &dyn HttpClient,
        backend: &dyn FixGameBackend,
        log: &dyn Fn(&str),
    ) -> Result<FixGameResult, String> {
        let app_id = parse_app_id(&request.app_id)?;
        let game_dir_text = request.game_dir.trim();
        let game_dir = PathBuf::from(game_dir_text);
        if game_dir_text.is_empty() || !game_dir.is_dir() {
            return Err(format!("game directory not found: {game_dir_text}"));
        }
        let _ = std::fs::create_dir_all(&self.data_dir);
        let api_key = request
            .steam_web_api_key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .map(str::to_string)
            .or_else(|| {
                self.settings_store()
                    .get_hidden("steam_web_api_key")
                    .ok()
                    .flatten()
                    .map(|key| key.trim().to_string())
                    .filter(|key| !key.is_empty())
            });
        let mut options = FixGameOptions::new(app_id, &game_dir, &self.gbe_saves_root);
        options.steam_web_api_key = api_key;
        options.language = non_empty_or(&request.language, "english");
        options.player_name = non_empty_or(&request.player_name, "Player");
        options.steam_id = non_empty_or(&request.steam_id, &default_steam_id());
        options.emu_mode = non_empty_or(&request.emu_mode, "regular");
        options.skip_drm_check = request.skip_drm_check;
        options.skip_steamstub = request.skip_steamstub;
        options.steamless_experimental = request.steamless_experimental;
        options.skip_goldberg_update = request.skip_goldberg_update;
        options.create_launch_bat = request.create_launch_bat;
        options.simple_settings = request.simple_settings;
        options.linux_native = request.linux_native;
        options.is_linux = !cfg!(windows);
        options.gse_auth_mode = non_empty_or(&request.gse_auth_mode, "anonymous");
        options.gse_username = request.gse_username.trim().to_string();
        options.gse_password = request.gse_password.clone();
        options.avatar_path = request
            .avatar_path
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from);
        let default_avatar = self.root.join("SFF.png");
        options.default_avatar_path = default_avatar.exists().then_some(default_avatar);

        let service = CoreFixGameService::new(&self.cache_dir(), &self.third_party_root());
        let ok = service.fix_game_with(http, backend, &options, None, log);
        let message = if ok {
            "Fix Game completed".to_string()
        } else {
            "Fix Game failed — see log for details".to_string()
        };
        Ok(FixGameResult {
            ok,
            app_id,
            game_dir: game_dir.display().to_string(),
            emu_mode: options.emu_mode,
            message,
        })
    }

    /// Runs Steamless on a game folder with the default backend.
    pub fn unpack_steamstub(
        &self,
        game_dir: &Path,
        experimental: bool,
        log: &dyn Fn(&str),
    ) -> Result<SteamStubResult, String> {
        if !game_dir.is_dir() {
            return Err(format!("game directory not found: {}", game_dir.display()));
        }
        let backend = default_fix_backend(&self.root);
        Ok(self.unpack_steamstub_with(game_dir, experimental, &backend, log))
    }

    /// Runs Steamless with an injected backend.
    pub fn unpack_steamstub_with(
        &self,
        game_dir: &Path,
        experimental: bool,
        backend: &dyn FixGameBackend,
        log: &dyn Fn(&str),
    ) -> SteamStubResult {
        let cache = FixGameCache::new(&self.cache_dir());
        match backend.unpack_steamstub(&cache, game_dir, experimental, log) {
            Some(unpacked) => SteamStubResult {
                ok: true,
                unpacked,
                message: format!("SteamStub unpack finished ({unpacked} executable(s))"),
            },
            None => SteamStubResult {
                ok: false,
                unpacked: 0,
                message: "Steamless is not available".to_string(),
            },
        }
    }

    /// Runs SteamAutoCrack with an injected CLI runner.
    pub fn run_steamauto_with_runner(
        &self,
        request: &SteamAutoRequest,
        run_cli: &SteamautoCliRunner<'_>,
        log: &dyn Fn(&str),
    ) -> Result<SteamAutoResult, String> {
        let game_dir = PathBuf::from(request.game_dir.trim());
        if request.game_dir.trim().is_empty() || !game_dir.is_dir() {
            return Err(format!("game directory not found: {}", request.game_dir));
        }
        let app_id = request.app_id.trim();
        if !app_id.is_empty() && !app_id.chars().all(|ch| ch.is_ascii_digit()) {
            return Err(format!("invalid app id: {app_id}"));
        }
        let mode = match request.mode.trim() {
            "steamless_only" => "steamless_only",
            "" | "full" => "full",
            other => return Err(format!("unknown SteamAutoCrack mode: {other}")),
        };
        let cli = get_steamauto_cli_path_with(None, &self.root)
            .ok_or_else(|| "SteamAutoCrack CLI not found".to_string())?;
        let settings = self.settings_store();
        let ctx = SteamautoRunContext {
            game_path: &game_dir,
            app_id,
            mode,
            cli: &cli,
            settings: &settings,
            default_api_key: steam_web_api_key(),
            fallback_data_dir: Some(&self.data_dir),
            print_func: log,
            run_cli,
        };
        let returncode = run_steamauto_with(&ctx)?;
        let ok = returncode == 0;
        Ok(SteamAutoResult {
            ok,
            returncode,
            message: if ok {
                "SteamAutoCrack completed".to_string()
            } else {
                format!("SteamAutoCrack exited with code {returncode}")
            },
        })
    }

    /// Runs SteamAutoCrack with the real process runner.
    pub fn run_steamauto(
        &self,
        request: &SteamAutoRequest,
        log: &dyn Fn(&str),
    ) -> Result<SteamAutoResult, String> {
        let run_cli = |argv: &[String], cwd: &Path| -> Result<SteamautoOutput, String> {
            let Some(program) = argv.first() else {
                return Err("empty SteamAutoCrack command".to_string());
            };
            let output = run_process(
                &ProcessRequest::new(program.clone())
                    .args(&argv[1..])
                    .current_dir(cwd.to_path_buf())
                    .timeout(Duration::from_secs(600)),
            )
            .map_err(|err| err.to_string())?;
            if output.timed_out {
                return Err("SteamAutoCrack CLI timed out".to_string());
            }
            let mut combined = output.stdout;
            if !output.stderr.is_empty() {
                if !combined.is_empty() && !combined.ends_with('\n') {
                    combined.push('\n');
                }
                combined.push_str(&output.stderr);
            }
            Ok(SteamautoOutput {
                returncode: output.exit_code.unwrap_or(1),
                output: combined,
            })
        };
        self.run_steamauto_with_runner(request, &run_cli, log)
    }

    /// Checks the Steam Store API for DRM notices on `app_id`.
    pub fn check_drm(&self, app_id: i64, http: &dyn HttpClient, log: &dyn Fn(&str)) -> DrmReport {
        let result = core_check_drm(http, app_id, log);
        let code = result.as_str().to_string();
        DrmReport {
            app_id,
            message: check_drm_message(&code),
            result: code,
        }
    }

    /// Classifies DLCs for `app_id` through a live app-info provider.
    pub fn check_dlcs(
        &self,
        app_id: u64,
        http: &dyn HttpClient,
        cm: Option<&dyn CmClient>,
        log: &dyn Fn(&str),
    ) -> Vec<DlcRow> {
        let _ = std::fs::create_dir_all(&self.data_dir);
        let cache_path = self.data_dir.join("appinfo_cache.json");
        let cache =
            ApiCache::open(cache_path.clone()).unwrap_or_else(|_| ApiCache::empty(cache_path));
        let provider = GuiAppInfoProvider {
            info: SteamInfoProvider::new(Arc::new(cache)),
            http,
            cm,
        };
        self.check_dlcs_with_provider(app_id, &provider, log)
    }

    /// Classifies DLCs for `app_id` through an injected provider.
    pub fn check_dlcs_with_provider(
        &self,
        app_id: u64,
        provider: &dyn AppInfoProvider,
        log: &dyn Fn(&str),
    ) -> Vec<DlcRow> {
        let local_ids: Vec<u64> = luma_get_local_ids(&self.steam_path)
            .into_iter()
            .filter_map(|id| u64::try_from(id).ok())
            .collect();
        let rows: Vec<DlcRow> = classify_dlcs(provider, app_id, &local_ids)
            .into_iter()
            .map(|dlc| DlcRow {
                id: dlc.id,
                name: dlc.name,
                release_state: dlc.release_state,
                kind: match dlc.kind {
                    DlcType::Depot => "depot",
                    DlcType::NotDepot => "not_depot",
                    DlcType::Unreleased => "unreleased",
                }
                .to_string(),
                in_applist: dlc.in_applist,
            })
            .collect();
        log(&format!(
            "[dlc] Found {} DLC(s) for app {app_id}",
            rows.len()
        ));
        rows
    }

    /// Patches a game's ACF with the latest public build and manifest ids
    /// from Steam CM without downloading files.
    pub fn lure_fix_acf(
        &self,
        app_id: u64,
        http: &dyn HttpClient,
        cm: Option<&dyn CmClient>,
        log: &dyn Fn(&str),
    ) -> Result<LureFixResult, String> {
        let _ = std::fs::create_dir_all(&self.data_dir);
        let cache_path = self.data_dir.join("appinfo_cache.json");
        let cache =
            ApiCache::open(cache_path.clone()).unwrap_or_else(|_| ApiCache::empty(cache_path));
        let provider = GuiAppInfoProvider {
            info: SteamInfoProvider::new(Arc::new(cache)),
            http,
            cm,
        };
        self.lure_fix_acf_with_provider(app_id, &provider, log)
    }

    /// Patches a game's ACF using an injected app-info provider.
    pub fn lure_fix_acf_with_provider(
        &self,
        app_id: u64,
        provider: &dyn AppInfoProvider,
        log: &dyn Fn(&str),
    ) -> Result<LureFixResult, String> {
        let app_id_text = app_id.to_string();
        let acf_path = find_app_manifest_acf(&self.steam_path, &app_id_text)
            .ok_or_else(|| format!("ACF not found for App ID {app_id}"))?;
        let app_data = provider
            .app_info(app_id)
            .ok_or_else(|| "Could not retrieve app info from Steam".to_string())?;
        let depots_data = app_data
            .get("depots")
            .and_then(Value::as_object)
            .ok_or_else(|| "Steam app info has no depots".to_string())?;
        let cm_buildid = depots_data
            .get("branches")
            .and_then(Value::as_object)
            .and_then(|branches| branches.get("public"))
            .and_then(Value::as_object)
            .and_then(|public| public.get("buildid"))
            .and_then(json_scalar_text)
            .unwrap_or_default();
        if cm_buildid.is_empty() || cm_buildid == "0" {
            return Err("Could not retrieve buildid from Steam CM".to_string());
        }
        let acf_text = std::fs::read_to_string(&acf_path).map_err(|err| err.to_string())?;
        let acf = Acf::parse(&acf_text).map_err(|err| err.to_string())?;
        let mut new_manifest_map: ManifestMap = ManifestMap::new();
        for (depot_id, _) in acf.installed_depots() {
            let Some(gid) = depots_data
                .get(depot_id)
                .and_then(Value::as_object)
                .and_then(|depot| depot.get("manifests"))
                .and_then(Value::as_object)
                .and_then(|manifests| manifests.get("public"))
                .and_then(Value::as_object)
                .and_then(|public| public.get("gid"))
                .and_then(json_scalar_text)
                .filter(|gid| !gid.is_empty())
            else {
                continue;
            };
            new_manifest_map.insert(depot_id.to_string(), gid);
        }
        if !new_manifest_map.is_empty() {
            patch_acf_depot_manifests(&acf_path, &new_manifest_map)
                .map_err(|err| err.to_string())?;
        }
        let updated_text = std::fs::read_to_string(&acf_path).map_err(|err| err.to_string())?;
        let mut document = Vdf::parse(&updated_text).map_err(|err| err.to_string())?;
        let size_on_disk = {
            let installdir = acf.install_dir().to_string();
            let common = acf_path
                .parent()
                .map(|steamapps| steamapps.join("common").join(&installdir));
            match (installdir.is_empty(), common) {
                (false, Some(dir)) if dir.is_dir() => Some(directory_size(&dir)),
                _ => None,
            }
        };
        {
            let state = document.ensure_block("AppState");
            state.set_str("buildid", &cm_buildid);
            state.set_str("StateFlags", "4");
            state.set_str("TargetBuildID", &cm_buildid);
            state.set_str("DownloadType", "0");
            state.set_str("UpdateResult", "0");
            state.set_str("ScheduledAutoUpdate", "0");
            state.set_str("BytesToDownload", "0");
            state.set_str("BytesDownloaded", "0");
            state.set_str("BytesToStage", "0");
            state.set_str("BytesStaged", "0");
            state.set_str("AutoUpdateBehavior", "0");
            if let Some(size) = size_on_disk {
                state.set_str("SizeOnDisk", &size.to_string());
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&acf_path, std::fs::Permissions::from_mode(0o644));
        }
        std::fs::write(&acf_path, document.dump()).map_err(|err| err.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&acf_path, std::fs::Permissions::from_mode(0o444));
        }
        let depots_patched = new_manifest_map.len();
        let message = format!(
            "ACF patched to build {cm_buildid} ({depots_patched} depot(s)). Restart Steam."
        );
        log(&message);
        Ok(LureFixResult {
            ok: true,
            app_id,
            cm_buildid,
            depots_patched,
            message,
        })
    }

    /// Restores backups and launch scripts using the platform process killer.
    pub fn restore_game(&self, game_dir: &Path, log: &dyn Fn(&str)) -> RestoreResult {
        let (cache, applier) = self.cache_and_applier();
        let (restored, message) = core_restore_game(&cache, &applier, game_dir, log);
        RestoreResult { restored, message }
    }

    /// Restores backups and launch scripts with an injected process killer.
    pub fn restore_game_with(
        &self,
        game_dir: &Path,
        log: &dyn Fn(&str),
        killer: &dyn Fn(&str) -> bool,
    ) -> RestoreResult {
        let (cache, applier) = self.cache_and_applier();
        let (restored, message) = core_restore_game_with(&cache, &applier, game_dir, log, killer);
        RestoreResult { restored, message }
    }

    fn cache_and_applier(&self) -> (FixGameCache, GoldbergApplier) {
        let cache = FixGameCache::new(&self.cache_dir());
        let applier = GoldbergApplier::new(cache.goldberg_dir(), &self.third_party_root());
        (cache, applier)
    }

    /// Searches Online-Fix and opens the matching page in the browser.
    pub fn apply_multiplayer_fix(
        &self,
        request: &MultiplayerFixRequest,
        http: &dyn HttpClient,
        open_browser: &dyn Fn(&str) -> Result<(), String>,
        log: &dyn Fn(&str),
    ) -> bool {
        let _ = std::fs::create_dir_all(&self.data_dir);
        let settings = self.settings_store();
        let ctx = MultiplayerFixContext {
            http,
            settings: &settings,
            open_browser,
            print_fn: log,
        };
        core_multiplayer_fix(request.game_name.trim(), &ctx)
    }

    /// Downloads and extracts a catalogue Crack Fix using production I/O.
    pub fn apply_crack_fix(
        &self,
        request: &CrackFixRequest,
        http: &dyn HttpClient,
        log: &dyn Fn(&str),
    ) -> CrackFixResult {
        let _ = std::fs::create_dir_all(&self.data_dir);
        let cache_path = self.data_dir.join("pixeldrain_proxies.json");
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        let download = |file_id: &str, temp_dir: &Path| -> Option<PathBuf> {
            let browser = |url: &str| {
                if let Err(err) = open_in_browser(url) {
                    log(&format!("  [!] Could not open browser: {err}"));
                }
            };
            download_pixeldrain_with(http, file_id, temp_dir, &cache_path, now, log, &browser)
        };
        let extract = |archive: &Path, target: &Path, _game: &str| -> bool {
            log("Extracting archive...");
            let which_fn = |name: &str| which(name);
            let run = |argv: &[String]| -> Result<bool, String> {
                let Some(program) = argv.first() else {
                    return Err("empty archiver command".to_string());
                };
                let output = run_process(
                    &ProcessRequest::new(program.clone())
                        .args(&argv[1..])
                        .timeout(Duration::from_secs(600)),
                )
                .map_err(|err| err.to_string())?;
                if output.timed_out {
                    return Err("archiver timed out".to_string());
                }
                Ok(output.success())
            };
            match extract_archive_with_tools(
                archive,
                target,
                Some("cs.rin.ru"),
                &which_fn,
                &run,
                log,
            ) {
                Ok(_) => {
                    log("Extraction complete.");
                    true
                }
                Err(err) => {
                    log(&format!("Extraction failed: {err}"));
                    false
                }
            }
        };
        self.apply_crack_fix_with_io(request, http, &download, &extract, log)
    }

    /// Builds the Store download modal crack banner summary using cached
    /// appinfo for the latest public build id.
    pub fn crack_info_with(
        &self,
        http: &dyn HttpClient,
        app_id: &str,
        game_name: &str,
    ) -> CrackInfo {
        let all_games = fetch_crack_games(http);
        let Some(entry) = find_crack_entry(game_name, &all_games) else {
            return CrackInfo::default();
        };
        let latest_buildid = app_id
            .trim()
            .parse::<u64>()
            .ok()
            .and_then(|aid| {
                let cache_path = self.data_dir.join("appinfo_cache.json");
                ApiCache::open(cache_path)
                    .ok()?
                    .get_stale(&format!("app_info_{aid}"))
                    .and_then(|info| {
                        info.get("depots")
                            .and_then(|depots| depots.get("branches"))
                            .and_then(|branches| branches.get("public"))
                            .and_then(|public| public.get("buildid"))
                            .and_then(|value| match value {
                                Value::String(text) => Some(text.trim().to_string()),
                                Value::Number(number) => Some(number.to_string()),
                                _ => None,
                            })
                            .filter(|value| !value.is_empty())
                    })
            })
            .unwrap_or_default();
        let crack_buildid = match entry.get("buildid") {
            Some(Value::Number(number)) if number.as_f64() == Some(0.0) => String::new(),
            Some(Value::Number(number)) => number.to_string(),
            Some(Value::String(text)) => text.clone(),
            _ => String::new(),
        };
        let match_latest = if latest_buildid.is_empty() || crack_buildid.is_empty() {
            None
        } else {
            Some(latest_buildid == crack_buildid)
        };
        let source_crack: Vec<String> = entry
            .get("source_crack")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .take(1)
                    .collect()
            })
            .unwrap_or_default();
        CrackInfo {
            found: true,
            name: entry
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            crack_buildid,
            latest_buildid,
            match_latest,
            fix: pick_crack_fix(&entry),
            source_crack,
        }
    }

    /// Searches the CrakFiles catalogue for matches without downloading.
    pub fn crack_fix_candidates_with(
        &self,
        game_name: &str,
        http: &dyn HttpClient,
    ) -> Vec<CrackFixCandidate> {
        let query = game_name.trim();
        if query.is_empty() {
            return Vec::new();
        }
        let all_games = fetch_crack_games(http);
        search_crack_games(query, &all_games)
            .into_iter()
            .enumerate()
            .map(|(index, game)| {
                let name = game
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_string();
                let build_id = match game.get("buildid") {
                    Some(serde_json::Value::Number(number)) if number.as_f64() == Some(0.0) => {
                        String::new()
                    }
                    Some(serde_json::Value::Number(number)) => number.to_string(),
                    Some(serde_json::Value::String(text)) => text.clone(),
                    _ => String::new(),
                };
                let fix_filename = game
                    .get("fixes")
                    .and_then(|fixes| fixes.as_array())
                    .and_then(|fixes| fixes.first())
                    .and_then(|fix| {
                        fix.get("filename")
                            .and_then(|value| value.as_str())
                            .or_else(|| fix.get("href").and_then(|value| value.as_str()))
                    })
                    .unwrap_or_default()
                    .to_string();
                CrackFixCandidate {
                    game_index: index as u32,
                    fix_index: 0,
                    name,
                    label: format_choice(&game),
                    build_id,
                    fix_filename,
                }
            })
            .collect()
    }

    /// Runs Crack Fix orchestration with injected download/extract closures.
    pub fn apply_crack_fix_with_io(
        &self,
        request: &CrackFixRequest,
        http: &dyn HttpClient,
        download: &dyn Fn(&str, &Path) -> Option<PathBuf>,
        extract: &dyn Fn(&Path, &Path, &str) -> bool,
        log: &dyn Fn(&str),
    ) -> CrackFixResult {
        let game_name = request.game_name.trim();
        if game_name.is_empty() {
            return CrackFixResult {
                ok: false,
                message: "Game name is required.".to_string(),
            };
        }
        let folder_text = request.game_folder.trim();
        let game_folder = PathBuf::from(folder_text);
        if folder_text.is_empty() || !game_folder.is_dir() {
            return CrackFixResult {
                ok: false,
                message: format!("Game folder not found: {folder_text}"),
            };
        }
        let game_index = request.game_index as usize;
        let fix_index = request.fix_index as usize;
        let select_game = |labels: &[String]| -> Option<usize> {
            if labels.is_empty() {
                None
            } else {
                Some(game_index.min(labels.len() - 1))
            }
        };
        let select_fix = |labels: &[String]| -> Option<usize> {
            if labels.is_empty() {
                None
            } else {
                Some(fix_index.min(labels.len() - 1))
            }
        };
        let confirm = |prompt: &str| -> bool {
            log(prompt);
            true
        };
        let ctx = CrackFixContext {
            http,
            select_game: &select_game,
            select_fix: &select_fix,
            confirm: &confirm,
            download,
            extract,
            print_fn: log,
        };
        let (ok, message) = apply_crack_fix_with(game_name, &game_folder, &ctx);
        CrackFixResult { ok, message }
    }
}

fn parse_app_id(raw: &str) -> Result<i64, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("invalid app id: {trimmed}"));
    }
    let app_id = trimmed
        .parse::<i64>()
        .map_err(|_| format!("invalid app id: {trimmed}"))?;
    if app_id < 0 {
        return Err(format!("invalid app id: {trimmed}"));
    }
    Ok(app_id)
}

fn non_empty_or(value: &str, fallback: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Platform default GSE Saves root.
pub fn default_gbe_saves_root() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default();
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let xdg = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    gbe_saves_root_with(cfg!(windows), &home, appdata.as_deref(), xdg.as_deref())
}

/// Builds the default Fix Game backend with bundled GSE/Steamless discovery.
pub fn default_fix_backend(root: &Path) -> DefaultFixGameBackend {
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let gse_config_exe = find_gse_exe_with(None, root, appdata.as_deref(), cfg!(windows));
    let gse_run_dir = appdata
        .as_ref()
        .map(|base| base.join("SteaMidra").join("gse_tool"));
    let steamless_path = find_steamless_with(root, cfg!(windows), appdata.as_deref());
    let dotnet_path = resolve_dotnet_path();
    let wine_program = which("wine");
    DefaultFixGameBackend {
        gse_config_exe,
        gse_run_dir,
        steamless_path,
        root: Some(root.to_path_buf()),
        appdata,
        dotnet_path,
        wine_program,
        is_windows: cfg!(windows),
    }
}

#[cfg(windows)]
fn resolve_dotnet_path() -> Option<PathBuf> {
    None
}

#[cfg(not(windows))]
fn resolve_dotnet_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let user = sff_core::linux_tools::user_dotnet_path(false, None, &home);
    let system = which("dotnet");
    let probe = |path: &Path| -> bool {
        let request = ProcessRequest::new(path.display().to_string())
            .arg("--list-runtimes")
            .timeout(Duration::from_secs(10));
        run_process(&request)
            .ok()
            .is_some_and(|output| sff_core::linux_tools::probe_has_dotnet9(&output.stdout))
    };
    sff_core::linux_tools::find_dotnet_with(&user, system.as_deref(), &probe)
}

/// Opens `url` in the platform default browser.
pub fn open_in_browser(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    let mut command = {
        let mut cmd = std::process::Command::new("cmd");
        cmd.args(["/C", "start", "", url]);
        cmd
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut cmd = std::process::Command::new("open");
        cmd.arg(url);
        cmd
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut cmd = std::process::Command::new("xdg-open");
        cmd.arg(url);
        cmd
    };
    sff_core::process_runner::hide_console_window(&mut command);
    command
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("could not open browser: {err}"))
}

fn json_scalar_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.trim().to_string()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn directory_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(metadata) = entry.metadata() {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    total
}

struct GuiAppInfoProvider<'a> {
    info: SteamInfoProvider,
    http: &'a dyn HttpClient,
    cm: Option<&'a dyn CmClient>,
}

impl AppInfoProvider for GuiAppInfoProvider<'_> {
    fn apps_info(&self, app_ids: &[u64]) -> HashMap<u64, Value> {
        let sleep = |seconds: u64| std::thread::sleep(Duration::from_secs(seconds));
        let infos = self
            .info
            .get_app_info(self.http, self.cm, app_ids, false, &sleep);
        infos.into_iter().collect()
    }

    fn app_info(&self, app_id: u64) -> Option<Value> {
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
