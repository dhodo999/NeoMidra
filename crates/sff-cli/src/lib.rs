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

//! CLI argument parsing and thin command wiring for `P0.5`.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sff_core::acf_pending_queue::{AcfEdit, AcfPendingQueue};
use sff_core::add_game::{
    AddGameContext, AddGameLuaSource, AddGameOptions, AddGameReport, add_game_with,
};
use sff_core::analytics::AnalyticsTracker;
use sff_core::app_injector::luma_get_local_ids;
use sff_core::archive::safe_extract_zip_with_password;
use sff_core::cache::ApiCache;
use sff_core::cdn_session::SteamCdnSession;
use sff_core::cloud_saves::{
    backup_save_location_gdrive, backup_save_location_rclone, backup_steam_save, list_steam_games,
    rclone_restore_download_command, rclone_scan_command, restore_drive_entry, restore_save_entry,
    restore_steam_save, scan_backup_root_local, scan_backup_root_rclone_dir,
};
use sff_core::crack_fix::{CrackFixContext, apply_crack_fix_with};
use sff_core::desktop_shortcuts::{ShortcutContext, create_shortcut};
use sff_core::disk_utils::find_steam_libraries_on_disk;
use sff_core::dlc::{DlcType, ParsedDlc, classify_dlcs};
use sff_core::dlc_unlockers::{
    creamapi_install, creamapi_is_installed, creamapi_uninstall, detect_platform,
    detect_steam_architecture, smokeapi_install, smokeapi_is_installed, smokeapi_uninstall,
};
use sff_core::download_plan::{DownloadPlan, plan_path, resolve_output};
use sff_core::download_queue::{DownloadQueue, QueueItem};
use sff_core::endpoints::{
    FetchOutcome, FreeluaContext, build_details, get_freelua, resolve_build_details_key,
};
use sff_core::fix_game_service::{DefaultFixGameBackend, FixGameOptions, FixGameService};
use sff_core::game_content::{NativeDepotDownloader, download_plan_content_with};
use sff_core::game_overrides::install_with_exclusions;
use sff_core::game_specific::{GenEmuContext, GenEmuMode, run_gen_emu_with};
use sff_core::google_drive::{
    AuthorizeDriveContext, HttpDriveClient, authorize_drive, ensure_access_token, get_backup_root,
    list_backup_locations, open_browser, resolve_client_config,
};
use sff_core::http::ReqwestClient;
use sff_core::image_cache::{ImageCache, MAX_CACHE_SIZE, cache_dir_for_base};
use sff_core::library_scanner::{LibraryScanner, ReportFormat};
use sff_core::linux_steam_process::{
    BrokenInstall, KillContext, SpawnError, StartContext, StartStatus, kill_steam, start_steam,
};
use sff_core::lua_manager::{
    parse_lua_contents, remove_depots_from_lua, write_manifest_pins_to_lua,
};
use sff_core::manifest_preserver::{existing_watcher_dirs, polling_restore_pass};
use sff_core::native_downloader::{DepotDownloadRequest, download_depot_with};
use sff_core::older_version::{
    OlderVersionContentRequest, OlderVersionContext, OlderVersionReport,
    download_older_version_auto,
};
use sff_core::online_fix::{
    ArchiveExtractContext, MultiplayerFixContext, apply_multiplayer_fix, detect_archiver,
    extract_archive_with_backup,
};
use sff_core::pixeldrain::download_pixeldrain_with;
use sff_core::process_runner::{ProcessRequest, run_process, run_rclone, run_steamstub};
use sff_core::processes::{find_process_pid, is_proc_running};
use sff_core::progress::ProgressTracker;
use sff_core::recent_files::RecentFiles;
use sff_core::remove_game::{RemoveGameReport, RemoveGameScope, remove_game};
use sff_core::resolve::AppInfoProvider;
use sff_core::settings::{SettingsStore, json_to_value, settings_to_json, value_to_json};
use sff_core::sls_manager::get_local_ids as sls_get_local_ids;
use sff_core::slscheevo;
use sff_core::steam_client::{CmClient, SteamInfoProvider};
use sff_core::steam_cm::{CachedCmCredentials, SteamCmClient};
use sff_core::steam_store::get_app_name_from_store;
use sff_core::steam_updates::{block_updates, get_state, unblock_updates};
use sff_core::steamauto::{
    SteamautoOutput, SteamautoRunContext, get_steamauto_cli_path_with, run_steamauto_with,
};
use sff_core::steamstub::{SteamStubRunContext, SteamStubUnpacker, find_steamless_with};
use sff_core::store_metadata::StoreMetadata;
use sff_core::strings::{VERSION, steam_web_api_key};
use sff_core::update_check::{UpdateCheck, UpdateStatus, check_game_updates};
use sff_core::update_pins::{discover_games, games_to_json, set_game_allow_update};
use sff_core::updater::{fetch_release_notes as core_fetch_release_notes, update_available};
use sff_core::uplay_unlockers::{
    UplayVariant, install as uplay_install, is_installed as uplay_is_installed,
    uninstall as uplay_uninstall,
};
use sff_core::worker_pool::{QueuePoolConfig, QueueRunSummary, run_queue_pool};

/// Usage text shown by `--help`.
pub const USAGE: &str = "\
SteaMidra - Steam game setup and manifest tool

Usage:
  SteaMidra [--help | --version]
  SteaMidra covers stats|clear [--data-dir <dir>]
  SteaMidra covers fetch <app_id>... [--data-dir <dir>] [--force]
  SteaMidra analytics dashboard [--data-dir <dir>]
  SteaMidra analytics export <output> [--data-dir <dir>]
  SteaMidra export-ids <steam_path> <export_path> [--sls-config <config.yaml>]
  SteaMidra steam-path
  SteaMidra steam-updates status <steam_path>
  SteaMidra steam-updates block <steam_path>
  SteaMidra steam-updates unblock <steam_path>
  SteaMidra cloud list-games <steam_path> <steam32_id>
  SteaMidra cloud list-backups <backup_root>
  SteaMidra cloud backup-steam <steam_path> <steam32_id> <app_id> <game_name> <backup_root>
  SteaMidra cloud restore-steam <backup_folder> <steam_path> <steam32_id> <app_id> <backup_dir> <timestamp>
  SteaMidra cloud scan-rclone <rclone_exe> <remote_dest> <local_tmp>
  SteaMidra cloud backup-rclone <entry_json> <rclone_exe> <remote_dest> <timestamp>
  SteaMidra cloud authorize-drive <data_dir>
  SteaMidra cloud list-drive <data_dir>
  SteaMidra cloud backup-drive <entry_json> <data_dir>
  SteaMidra cloud restore-drive <entry_json> <data_dir> <backup_root> [timestamp]
  SteaMidra cloud restore-entry <entry_json> [--backup-root <dir>] [--timestamp <ts>]
  SteaMidra cloud restore-rclone <entry_json> <rclone_exe> <local_tmp> <backup_root> [timestamp]
  SteaMidra batch <steam_path> <data_dir> <file>... [--library <dir>] [--dry-run] [--decrypt] [--no-pin] [--no-acf]
  SteaMidra add-game <steam_path> <app_id> [options]
  SteaMidra remove-game <steam_path> <app_id> [--full] [--remove-keys]
  SteaMidra steamauto <app_id> <game_dir> [--mode full|steamless_only] [--cli <path>]
  SteaMidra online-fix <game_name> [--data-dir <dir>]
  SteaMidra unpack <game_dir> [--third-party <dir>] [--steamless <path>] [--experimental] [--restore]
  SteaMidra crack-fix <game_name> <game_folder> [--data-dir <dir>] [--game-index N] [--fix-index N] [--yes]
  SteaMidra pins list <steam_path> [--data-dir <dir>]
  SteaMidra pins set <steam_path> <app_id> (--allow-update|--pin) [--data-dir <dir>]
  SteaMidra lua parse <path>
  SteaMidra lua pin <path> <depot_id=manifest_id>...
  SteaMidra lua remove-depots <path> <depot_id>...
  SteaMidra dlc check <app_id> [--steam <path>]
  SteaMidra dlc status <game_dir>
  SteaMidra dlc install-cream <game_dir> <app_id> <dlc_id>... [--dll-32 <path>] [--dll-64 <path>]
  SteaMidra dlc uninstall-cream <game_dir>
  SteaMidra dlc install-smoke <game_dir> <app_id> <dlc_id>... [--smoke-dir <dir>]
  SteaMidra dlc uninstall-smoke <game_dir>
  SteaMidra dlc install-uplay <r1|r2> <game_dir> [--unlocker-dir <dir>]
  SteaMidra dlc uninstall-uplay <r1|r2> <game_dir>
  SteaMidra manifest check <tracking_dir>
  SteaMidra manifest preserve <steam_root> <staging_dir> [--interval-secs N] [--iterations N] [--disabled]
  SteaMidra update check
  SteaMidra update notes <version>
  SteaMidra older-version <steam_path> <app_id> <build_id> [--library <dir>] [--data-dir <dir>] [--name <name>] [--no-content] [--no-cm] [--no-acf]
  SteaMidra gen-emu <app_id> --steam <steam_root> [--mode steam_settings|user_game_stats|all] [--settings-dir <dir>]
  SteaMidra linux setup <steam_path> [--home <dir>] [--check] [--reinstall] [--restart]
  SteaMidra linux steam kill|status|start [--steam <path>] [--home <dir>] [--sls <path>] [--lib <path>]
  SteaMidra linux achievements <app_id>... [--root <dir>] [--home <dir>] [--python <path>]
  SteaMidra linux shortcut <appid> <game_name> [--home <dir>] [--sgdb-key <key>]
  SteaMidra fix-game <app_id> <game_dir> <gbe_saves_root> <cache_dir> <third_party_dir> [options]
  SteaMidra download depot <app_id> <depot_id> <manifest_gid> <depot_key_hex> <output_dir> [options]
  SteaMidra queue list <data_dir>
  SteaMidra queue enqueue <data_dir> <app_id> <name> [source]
  SteaMidra queue pause <data_dir>
  SteaMidra queue resume <data_dir>
  SteaMidra queue cancel <data_dir> <item_id>
  SteaMidra queue retry <data_dir> <item_id>
  SteaMidra queue clear <data_dir>
  SteaMidra queue requeue <data_dir>
  SteaMidra queue run <data_dir> <plans_dir> <output_root> [--concurrency N] [--max-retries N] [--no-cm]
  SteaMidra settings list <data_dir>
  SteaMidra settings get <data_dir> <key> [--hidden]
  SteaMidra settings set <data_dir> <key> <value> [--hidden]
  SteaMidra settings clear <data_dir> <key>
  SteaMidra settings export <data_dir> <export_path> [--include-sensitive]
  SteaMidra settings import <data_dir> <import_path>
  SteaMidra recent list <data_dir>
  SteaMidra recent add <data_dir> <file>
  SteaMidra recent remove <data_dir> <file>
  SteaMidra recent clear <data_dir>
  SteaMidra library scan <steam_path> <lua_backup_dir> [--all] [--json <path>] [--text <path>]
  SteaMidra acf list <data_dir>
  SteaMidra acf enqueue <data_dir> <app_id> <build_id> [--pin <depot_id=manifest_id>]
  SteaMidra acf apply <data_dir> <steam_path>

add-game options:
  --lua <path> --data-dir <dir> --library <dir> --name <name> --build-id <id>
  --source <freelua|ryuu|hubcap|depotbox> --ryuu-key <key> --ryuu-premium
  --ryuu-branch <name> --ryuu-file-type <zip|lua> --hubcap-key <key>
  --depotbox-key <key> --manifesthub-key <key> --use-hubcap
  --pin <depot_id=manifest_id> --decrypt --no-pin --no-acf
  --download-content --output-root <dir> --no-cm

remove-game options:
  --full             also delete ACF and mounted/installed manifests
  --remove-keys      full clean plus config.vdf decryption keys

fix-game options:
  --mode <mode> (regular|coldclient_loader|coldclient_simple|coldclient_advanced|coldloader_dll)
  --language <lang> --steam-id <id> --player-name <name> --api-key <key>
  --avatar <path> --default-avatar <path>
  --skip-drm --skip-steamstub --no-steamless-experimental --skip-goldberg-update
  --no-launch-script --simple-settings --gse-auth <anonymous|login>
  --gse-username <name> --gse-password <password>
  --linux-native --linux-wine --windows
  --gse-config-exe <path> --gse-run-dir <dir> --steamless <path>
  --dotnet <path> --wine-path <path>

download depot options:
  --manifest <path> --os <all|windows|linux> --include <dir>
  --workers <n> --max-hosts <n> --throttle <bytes_per_sec>
  --cell <id> --max-servers <n> --no-cm

Exit codes:
  0  success
  1  runtime failure
  2  invalid arguments";

/// Parsed configuration for the remove-game CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveGameCliConfig {
    /// Steam root directory.
    pub steam_path: PathBuf,
    /// Numeric Steam app id.
    pub app_id: String,
    /// Cleanup scope.
    pub scope: RemoveGameScope,
}

/// Parsed configuration for the add-game CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddGameCliConfig {
    /// Steam root directory.
    pub steam_path: PathBuf,
    /// Numeric Steam app id.
    pub app_id: String,
    /// Data directory for saved Lua, staging and keys cache.
    pub data_dir: PathBuf,
    /// Optional Steam library root for the ACF.
    pub library_path: Option<PathBuf>,
    /// Local Lua/ZIP source path; when set it overrides `source`.
    pub lua_path: Option<PathBuf>,
    /// Provider source (`freelua`, `ryuu`, `hubcap`, `depotbox`).
    pub source: String,
    /// Ryuu auth key.
    pub ryuu_key: Option<String>,
    /// Use Ryuu premium endpoint ordering.
    pub ryuu_premium: bool,
    /// Optional Ryuu branch.
    pub ryuu_branch: Option<String>,
    /// Optional Ryuu file type.
    pub ryuu_file_type: Option<String>,
    /// Hubcap API key.
    pub hubcap_key: Option<String>,
    /// DepotBox API key.
    pub depotbox_key: Option<String>,
    /// ManifestHub API key.
    pub manifesthub_key: Option<String>,
    /// Prefer Hubcap manifest fetch order.
    pub use_hubcap: bool,
    /// Optional game display name.
    pub game_name: Option<String>,
    /// Optional build id override.
    pub build_id: Option<String>,
    /// Explicit depot -> manifest overrides.
    pub manifest_overrides: BTreeMap<String, String>,
    /// Decrypt opened manifests.
    pub decrypt_manifests: bool,
    /// Pin resolved manifests into the Lua.
    pub pin_manifests: bool,
    /// Write the ACF file.
    pub write_acf: bool,
    /// Download game content immediately after metadata installation.
    pub download_content: bool,
    /// Output root for content downloads (defaults to `<library>/steamapps/common`).
    pub output_root: Option<PathBuf>,
    /// Connect to a Steam CM session for content downloads.
    pub use_cm: bool,
}

/// Parsed configuration for `batch`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchCliConfig {
    /// Steam root directory.
    pub steam_path: PathBuf,
    /// Data directory for saved Lua, staging and keys.
    pub data_dir: PathBuf,
    /// Local Lua/ZIP files to process.
    pub files: Vec<PathBuf>,
    /// Optional Steam library root for the ACF.
    pub library: Option<PathBuf>,
    /// Preview files without changing Steam metadata.
    pub dry_run: bool,
    /// Decrypt opened manifests with the depot key.
    pub decrypt_manifests: bool,
    /// Pin resolved manifests into the Lua.
    pub pin_manifests: bool,
    /// Write ACF files for processed games.
    pub write_acf: bool,
}

/// Summary of a batch processing run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchReport {
    /// Total number of input files.
    pub total: usize,
    /// Whether this was a dry run.
    pub dry_run: bool,
    /// Files processed successfully.
    pub succeeded: Vec<String>,
    /// Failed files with their error message.
    pub failed: Vec<(String, String)>,
}

/// Parsed configuration for `older-version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OlderVersionCliConfig {
    /// Steam root.
    pub steam_path: PathBuf,
    /// Target app id.
    pub app_id: String,
    /// Target build id.
    pub build_id: String,
    /// Optional active Steam library.
    pub library: Option<PathBuf>,
    /// Data directory for staging and pending ACF edits.
    pub data_dir: PathBuf,
    /// Optional game name override.
    pub game_name: Option<String>,
    /// Whether to download the pinned build content.
    pub download_content: bool,
    /// Whether Steam CM credentials may be used for content downloads.
    pub use_cm: bool,
    /// Whether to write the ACF before content download.
    pub write_acf: bool,
}

/// Parsed configuration for `linux setup`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxSetupCliConfig {
    /// Steam root.
    pub steam_path: PathBuf,
    /// Optional user home directory override.
    pub home: Option<PathBuf>,
    /// Check SLSsteam update state.
    pub check: bool,
    /// Force a reinstall/update through headcrab.
    pub reinstall: bool,
    /// Restart Steam after setup.
    pub restart: bool,
}

/// Parsed configuration for `linux steam start`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LinuxSteamStartCliConfig {
    /// Optional Steam root for library fallback and broken-install scan.
    pub steam_path: Option<PathBuf>,
    /// Optional user home directory override.
    pub home: Option<PathBuf>,
    /// Cached SLSteam.so path from a previous kill.
    pub cached_slssteam: Option<String>,
    /// Cached library-inject.so path from a previous kill.
    pub cached_library_inject: Option<String>,
}

/// Parsed configuration for `linux achievements`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxAchievementsCliConfig {
    /// Steam app ids.
    pub app_ids: Vec<i64>,
    /// Application root containing `third_party/`.
    pub root: PathBuf,
    /// User home directory override.
    pub home: Option<PathBuf>,
    /// Python executable fallback.
    pub python: String,
}

/// Parsed configuration for `linux shortcut`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxShortcutCliConfig {
    /// Steam app id.
    pub appid: String,
    /// Game display name.
    pub game_name: String,
    /// User home directory override.
    pub home: Option<PathBuf>,
    /// Optional SteamGridDB API key.
    pub sgdb_api_key: String,
}

/// Parsed configuration for the `gen-emu` CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenEmuCliConfig {
    /// Steam app id (digits).
    pub app_id: String,
    /// Generation mode.
    pub mode: GenEmuMode,
    /// Destination `steam_settings` folder.
    pub dst_steam_settings_folder: Option<PathBuf>,
    /// Application root containing `third_party/`.
    pub root: PathBuf,
    /// Steam root for achievement stats.
    pub steam_root: PathBuf,
    /// Data directory holding saved Steam credentials.
    pub data_dir: PathBuf,
    /// Steam username override.
    pub username: Option<String>,
    /// Steam password override.
    pub password: Option<String>,
    /// Steam32 id override.
    pub steam32_id: Option<String>,
}

/// Parsed configuration for the DLC check CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DlcCheckCliConfig {
    /// Steam app id.
    pub app_id: u64,
    /// Optional Steam root for local AppList ids.
    pub steam_path: Option<PathBuf>,
}

/// Parsed configuration for the crack-fix CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrackFixCliConfig {
    /// Game display name to search for.
    pub game_name: String,
    /// Destination game folder.
    pub game_folder: PathBuf,
    /// Data directory for the pixeldrain proxy cache.
    pub data_dir: PathBuf,
    /// Zero-based game row index.
    pub game_index: u32,
    /// Zero-based fix row index when multiple fixes exist.
    pub fix_index: u32,
    /// Apply without prompting for confirmation.
    pub yes: bool,
}

/// Parsed configuration for the SteamStub unpack CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnpackCliConfig {
    /// Game directory to scan.
    pub game_dir: PathBuf,
    /// Bundled tools root (`third_party`).
    pub third_party_dir: PathBuf,
    /// Explicit Steamless binary path.
    pub steamless_path: Option<PathBuf>,
    /// Explicit .NET executable path.
    pub dotnet_path: Option<PathBuf>,
    /// Explicit Wine executable path.
    pub wine_path: Option<PathBuf>,
    /// Pass `--exp` to Steamless.
    pub experimental: bool,
    /// Restore `.steamstub.bak` backups instead of unpacking.
    pub restore: bool,
}

/// Parsed configuration for the Online-Fix CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnlineFixCliConfig {
    /// Game display name to search for.
    pub game_name: String,
    /// Data directory holding `settings.bin` (one-time notice flag).
    pub data_dir: PathBuf,
}

/// Parsed configuration for the SteamAutoCrack CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamautoCliConfig {
    /// Steam app id.
    pub app_id: String,
    /// Game folder to crack.
    pub game_dir: PathBuf,
    /// Run mode (`full` or `steamless_only`).
    pub mode: String,
    /// Explicit SteamAutoCrack CLI executable.
    pub cli_path: Option<PathBuf>,
    /// Data directory for settings and config fallback.
    pub data_dir: PathBuf,
    /// Bundled tools root (`third_party`).
    pub third_party_dir: PathBuf,
    /// Fallback Steam Web API key.
    pub api_key: String,
}

/// Parsed configuration for the Fix Game CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixGameCliConfig {
    /// Pipeline options.
    pub options: FixGameOptions,
    /// Cache directory (`fix_game_cache` root).
    pub cache_dir: PathBuf,
    /// Bundled tools root (`third_party`).
    pub third_party_dir: PathBuf,
    /// Explicit GSE `generate_emu_config.exe` path.
    pub gse_config_exe: Option<PathBuf>,
    /// Explicit GSE staging/run directory.
    pub gse_run_dir: Option<PathBuf>,
    /// Explicit Steamless binary path.
    pub steamless_path: Option<PathBuf>,
    /// Explicit .NET executable path.
    pub dotnet_path: Option<PathBuf>,
    /// Explicit Wine executable path.
    pub wine_path: Option<PathBuf>,
}

/// Parsed configuration for the direct depot download CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadCliConfig {
    /// Owning app id.
    pub app_id: u64,
    /// Depot id.
    pub depot_id: u64,
    /// Manifest GID.
    pub manifest_gid: u64,
    /// Depot key (64 hex chars).
    pub depot_key_hex: String,
    /// Output folder.
    pub output_dir: PathBuf,
    /// Optional provided manifest file.
    pub manifest_path: Option<PathBuf>,
    /// OS filter (`all`, `windows`, `linux`).
    pub os_filter: String,
    /// Selective download directories.
    pub include_dirs: Vec<String>,
    /// Chunk worker count (0 uses default).
    pub max_workers: usize,
    /// Maximum CDN hosts in the active pool.
    pub max_hosts: usize,
    /// Speed limit in bytes/second (0 disables).
    pub throttle_rate: u64,
    /// Steam cell id for server discovery.
    pub cell_id: u32,
    /// Maximum servers requested from the directory.
    pub max_servers: u32,
    /// Connect to a Steam CM session for request codes and CDN tokens.
    pub use_cm: bool,
}

/// Parsed configuration for the queue worker run CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueRunCliConfig {
    /// Data directory holding `download_queue.json`.
    pub data_dir: PathBuf,
    /// Directory containing `<app_id>.json` download plans.
    pub plans_dir: PathBuf,
    /// Output root for downloaded game folders.
    pub output_root: PathBuf,
    /// Parallel queue workers (clamped 1..=10 by the queue snapshot).
    pub concurrency: u32,
    /// Retries after the first failed attempt.
    pub max_retries: u32,
    /// Connect one shared Steam CM session for the whole queue run.
    pub use_cm: bool,
}

/// Parsed CLI command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Show usage.
    Help,
    /// Show version.
    Version,
    /// Report or clear the Steam header image cache.
    CoversStats {
        /// Data directory base.
        data_dir: PathBuf,
    },
    /// Clear cached Steam header images.
    CoversClear {
        /// Data directory base.
        data_dir: PathBuf,
    },
    /// Fetch Steam header images into the cache.
    CoversFetch {
        /// App ids to fetch.
        app_ids: Vec<String>,
        /// Data directory base.
        data_dir: PathBuf,
        /// Redownload existing images.
        force: bool,
    },
    /// Print the analytics dashboard text.
    AnalyticsDashboard {
        /// Data directory containing `analytics.json`.
        data_dir: PathBuf,
    },
    /// Export analytics summary JSON.
    AnalyticsExport {
        /// Output JSON path.
        output: PathBuf,
        /// Data directory containing `analytics.json`.
        data_dir: PathBuf,
    },
    /// Export Steam app ids from Lua stplug-in or SLSsteam config.
    ExportIds {
        /// Steam root.
        steam_path: PathBuf,
        /// Output file receiving one app id per line.
        export_path: PathBuf,
        /// Optional SLSsteam config.yaml to read ids from.
        sls_config: Option<PathBuf>,
    },
    /// Print the detected Steam root.
    SteamPath,
    /// Show update-inhibit state.
    SteamUpdatesStatus(PathBuf),
    /// Block Steam updates.
    SteamUpdatesBlock(PathBuf),
    /// Unblock Steam updates.
    SteamUpdatesUnblock(PathBuf),
    /// List Steam userdata games.
    CloudListGames {
        /// Steam root.
        steam_path: PathBuf,
        /// Steam3 user id folder name.
        steam32_id: String,
    },
    /// List local all-save backups.
    CloudListBackups {
        /// Backup root folder.
        backup_root: PathBuf,
    },
    /// Back up a Steam userdata save folder.
    CloudBackupSteam {
        /// Steam root.
        steam_path: PathBuf,
        /// Steam3 user id folder name.
        steam32_id: String,
        /// Steam app id.
        app_id: i64,
        /// Game display name.
        game_name: String,
        /// Backup destination root.
        backup_root: PathBuf,
    },
    /// Restore a Steam userdata save backup.
    CloudRestoreSteam {
        /// Backup folder containing `remote/`.
        backup_folder: PathBuf,
        /// Steam root.
        steam_path: PathBuf,
        /// Steam3 user id folder name.
        steam32_id: String,
        /// Steam app id.
        app_id: i64,
        /// Safety-backup destination root.
        backup_dir: PathBuf,
        /// Timestamp used for the safety backup folder.
        timestamp: String,
    },
    /// Scan an rclone remote and print the local JSON listing.
    CloudScanRclone {
        /// rclone executable name or path.
        rclone_exe: String,
        /// Remote destination containing `SteaMidraAllSaves`.
        remote_dest: String,
        /// Local temp folder populated with metadata.
        local_tmp: PathBuf,
    },
    /// Back up one save entry JSON file via rclone.
    CloudBackupRclone {
        /// Path to the entry JSON file.
        entry_json: PathBuf,
        /// rclone executable name or path.
        rclone_exe: String,
        /// Remote destination root.
        remote_dest: String,
        /// ISO timestamp for backup metadata.
        timestamp: String,
    },
    /// Restore a local backup entry to its recorded source paths.
    CloudRestoreEntry {
        /// Path to the backup entry JSON file.
        entry_json: PathBuf,
        /// Safety-backup root.
        backup_root: PathBuf,
        /// Timestamp used for the safety backup folder.
        timestamp: String,
    },
    /// Download a remote rclone backup entry and restore it locally.
    CloudRestoreRclone {
        /// Path to the backup entry JSON file.
        entry_json: PathBuf,
        /// rclone executable.
        rclone_exe: String,
        /// Local temporary folder for the downloaded payload.
        local_tmp: PathBuf,
        /// Safety-backup root.
        backup_root: PathBuf,
        /// Timestamp used for the safety backup folder.
        timestamp: String,
    },
    /// Run the Google Drive loopback OAuth flow.
    CloudAuthorizeDrive {
        /// Data directory holding `gdrive_token.json`.
        data_dir: PathBuf,
    },
    /// List Google Drive backup locations.
    CloudListDrive {
        /// Data directory holding `gdrive_token.json`.
        data_dir: PathBuf,
    },
    /// Upload one save entry to Google Drive.
    CloudBackupDrive {
        /// Path to the save entry JSON file.
        entry_json: PathBuf,
        /// Data directory holding `gdrive_token.json`.
        data_dir: PathBuf,
    },
    /// Restore one save entry from Google Drive.
    CloudRestoreDrive {
        /// Path to the backup entry JSON file.
        entry_json: PathBuf,
        /// Data directory holding `gdrive_token.json`.
        data_dir: PathBuf,
        /// Safety-backup root.
        backup_root: PathBuf,
        /// Timestamp used for the safety backup folder.
        timestamp: String,
    },
    /// Run the end-to-end add-game pipeline.
    AddGame(Box<AddGameCliConfig>),
    /// Remove an app's Lua, ACF, manifests and optional decryption keys.
    RemoveGame(Box<RemoveGameCliConfig>),
    /// Run the Fix Game pipeline for a game folder.
    FixGame(Box<FixGameCliConfig>),
    /// Download one depot directly from the Steam CDN.
    DownloadDepot(Box<DownloadCliConfig>),
    /// Print the persisted download queue as JSON.
    QueueList(PathBuf),
    /// Add an app to the download queue.
    QueueEnqueue {
        /// Data directory holding the queue file.
        data_dir: PathBuf,
        /// Numeric Steam app id.
        app_id: String,
        /// Display name.
        name: String,
        /// Lua source label.
        source: String,
    },
    /// Pause the whole queue.
    QueuePause(PathBuf),
    /// Resume the whole queue.
    QueueResume(PathBuf),
    /// Cancel one item.
    QueueCancel {
        /// Data directory holding the queue file.
        data_dir: PathBuf,
        /// Queue item id.
        item_id: String,
    },
    /// Retry one finished item.
    QueueRetry {
        /// Data directory holding the queue file.
        data_dir: PathBuf,
        /// Queue item id.
        item_id: String,
    },
    /// Remove finished rows.
    QueueClear(PathBuf),
    /// Requeue interrupted downloading rows.
    QueueRequeue(PathBuf),
    /// Run queued downloads through the worker pool using persisted plans.
    QueueRun(Box<QueueRunCliConfig>),
    /// Run SteamAutoCrack on a game folder.
    Steamauto(Box<SteamautoCliConfig>),
    /// Search online-fix.me and open the matching page.
    OnlineFix(Box<OnlineFixCliConfig>),
    /// Unpack SteamStub executables or restore backups.
    Unpack(Box<UnpackCliConfig>),
    /// Download and apply a crack fix from the community catalogue.
    CrackFix(Box<CrackFixCliConfig>),
    /// List Lua files with manifest update pins.
    PinsList {
        /// Steam root.
        steam_path: PathBuf,
        /// Data directory for store metadata names.
        data_dir: PathBuf,
    },
    /// Parse a Lua file and print its depot/pin summary.
    LuaParse {
        /// Lua file path.
        path: PathBuf,
    },
    /// Rewrite manifest pins in a Lua file.
    LuaPin {
        /// Lua file path.
        path: PathBuf,
        /// Depot id -> manifest GID pairs.
        pins: Vec<(String, String)>,
    },
    /// Remove depot entries from a Lua file.
    LuaRemoveDepots {
        /// Lua file path.
        path: PathBuf,
        /// Depot ids to remove.
        depots: Vec<String>,
    },
    /// Poll depotcache folders and restore staged manifests.
    ManifestPreserve {
        /// Steam root whose depotcache folders are watched.
        steam_root: PathBuf,
        /// Folder holding canonical staged manifests.
        staging_dir: PathBuf,
        /// Seconds between polls.
        interval_secs: u64,
        /// Number of polls (0 = forever).
        iterations: u64,
        /// Disable restoration while still polling.
        disabled: bool,
    },
    /// Check whether a newer SteaMidra release exists.
    UpdateCheck,
    /// Print rendered release notes for a version.
    UpdateNotes {
        /// Release tag/version.
        version: String,
    },
    /// Check tracked manifest game updates against Steam appinfo.
    ManifestCheck {
        /// Folder containing `<appid>.depot` tracking files.
        tracking_dir: PathBuf,
    },
    /// List and classify DLCs for an app.
    DlcCheck(Box<DlcCheckCliConfig>),
    /// Generate Goldberg emulator config and achievement stats.
    GenEmu(Box<GenEmuCliConfig>),
    /// Process multiple local Lua/ZIP files.
    Batch(Box<BatchCliConfig>),
    /// Downgrade an app to an older build id.
    OlderVersion(Box<OlderVersionCliConfig>),
    /// Install or update Linux dependencies (dotnet, SLSsteam).
    LinuxSetup(Box<LinuxSetupCliConfig>),
    /// Kill the running Linux Steam process.
    LinuxSteamKill,
    /// Report whether Steam is running.
    LinuxSteamStatus,
    /// Start Steam on Linux with optional SLSteam injection.
    LinuxSteamStart(Box<LinuxSteamStartCliConfig>),
    /// Generate achievements through SLScheevo.
    LinuxAchievements(Box<LinuxAchievementsCliConfig>),
    /// Create a Linux desktop shortcut with an icon.
    LinuxShortcut(Box<LinuxShortcutCliConfig>),
    /// Show detected DLC unlocker state for a game folder.
    DlcStatus {
        /// Game folder.
        game_dir: PathBuf,
    },
    /// Install CreamAPI into a game folder.
    DlcInstallCream {
        /// Game folder.
        game_dir: PathBuf,
        /// Steam app id.
        app_id: i64,
        /// DLC app ids to unlock.
        dlc_ids: Vec<i64>,
        /// 32-bit replacement DLL.
        dll32: Option<PathBuf>,
        /// 64-bit replacement DLL.
        dll64: Option<PathBuf>,
    },
    /// Uninstall CreamAPI from a game folder.
    DlcUninstallCream {
        /// Game folder.
        game_dir: PathBuf,
    },
    /// Install SmokeAPI into a game folder.
    DlcInstallSmoke {
        /// Game folder.
        game_dir: PathBuf,
        /// Steam app id.
        app_id: i64,
        /// DLC app ids to unlock.
        dlc_ids: Vec<i64>,
        /// Folder containing SmokeAPI release DLLs.
        smoke_dir: Option<PathBuf>,
    },
    /// Uninstall SmokeAPI from a game folder.
    DlcUninstallSmoke {
        /// Game folder.
        game_dir: PathBuf,
    },
    /// Install a Uplay unlocker into a game folder.
    DlcInstallUplay {
        /// Unlocker variant.
        variant: UplayVariant,
        /// Game folder.
        game_dir: PathBuf,
        /// Folder containing the unlocker DLL.
        unlocker_dir: Option<PathBuf>,
    },
    /// Uninstall a Uplay unlocker from a game folder.
    DlcUninstallUplay {
        /// Unlocker variant.
        variant: UplayVariant,
        /// Game folder.
        game_dir: PathBuf,
    },
    /// Toggle one game's update permission.
    PinsSet {
        /// Steam root.
        steam_path: PathBuf,
        /// Numeric app id.
        app_id: String,
        /// Allow Steam to update the game's depots.
        allow_update: bool,
        /// Data directory for store metadata names.
        data_dir: PathBuf,
    },
    /// List all settings values.
    SettingsList {
        /// Data directory holding `settings.bin`.
        data_dir: PathBuf,
    },
    /// Read one settings value.
    SettingsGet {
        /// Data directory holding `settings.bin`.
        data_dir: PathBuf,
        /// Setting key.
        key: String,
        /// Decrypt a hidden secret value.
        hidden: bool,
    },
    /// Write one settings value.
    SettingsSet {
        /// Data directory holding `settings.bin`.
        data_dir: PathBuf,
        /// Setting key.
        key: String,
        /// Bool (`true`/`false`) or string value.
        value: String,
        /// Encrypt the value as a hidden secret.
        hidden: bool,
    },
    /// Remove one settings value.
    SettingsClear {
        /// Data directory holding `settings.bin`.
        data_dir: PathBuf,
        /// Setting key.
        key: String,
    },
    /// Export known settings to JSON.
    SettingsExport {
        /// Data directory holding `settings.bin`.
        data_dir: PathBuf,
        /// Destination JSON path.
        export_path: PathBuf,
        /// Include decrypted secrets.
        include_sensitive: bool,
    },
    /// Import settings from JSON.
    SettingsImport {
        /// Data directory holding `settings.bin`.
        data_dir: PathBuf,
        /// Source JSON path.
        import_path: PathBuf,
    },
    /// List recent Lua files.
    RecentList {
        /// Data directory holding `recent_files.json`.
        data_dir: PathBuf,
    },
    /// Add a file to the recent list.
    RecentAdd {
        /// Data directory holding `recent_files.json`.
        data_dir: PathBuf,
        /// File path.
        file: PathBuf,
    },
    /// Remove a file from the recent list.
    RecentRemove {
        /// Data directory holding `recent_files.json`.
        data_dir: PathBuf,
        /// File path.
        file: PathBuf,
    },
    /// Clear the recent list.
    RecentClear {
        /// Data directory holding `recent_files.json`.
        data_dir: PathBuf,
    },
    /// Scan Steam libraries and render a report.
    LibraryScan {
        /// Steam root.
        steam_path: PathBuf,
        /// Folder holding saved Lua backups.
        lua_backup_path: PathBuf,
        /// Include on-disk libraries across drives.
        scan_all: bool,
        /// Optional JSON report destination.
        json_out: Option<PathBuf>,
        /// Optional text report destination.
        text_out: Option<PathBuf>,
    },
    /// List queued deferred ACF edits.
    AcfList {
        /// Data directory holding `acf_pending_queue.json`.
        data_dir: PathBuf,
    },
    /// Enqueue a deferred ACF edit.
    AcfEnqueue {
        /// Data directory holding `acf_pending_queue.json`.
        data_dir: PathBuf,
        /// App id (digits).
        app_id: String,
        /// Target build id (digits).
        build_id: String,
        /// Depot id -> manifest GID pins.
        pins: BTreeMap<String, String>,
    },
    /// Apply queued ACF edits that can stick.
    AcfApply {
        /// Data directory holding `acf_pending_queue.json`.
        data_dir: PathBuf,
        /// Steam root.
        steam_path: PathBuf,
    },
}

fn path_arg(value: &str, name: &str) -> Result<PathBuf, String> {
    if value.is_empty() {
        return Err(format!("missing {name}"));
    }
    Ok(PathBuf::from(value))
}

fn string_arg<'a>(args: &'a [String], index: usize, name: &str) -> Result<&'a str, String> {
    let value = args.get(index).ok_or_else(|| format!("missing {name}"))?;
    if value.is_empty() {
        return Err(format!("missing {name}"));
    }
    Ok(value)
}

fn i64_arg(args: &[String], index: usize, name: &str) -> Result<i64, String> {
    let raw = string_arg(args, index, name)?;
    raw.parse::<i64>()
        .map_err(|_| format!("invalid {name}: {raw}"))
}

fn next_flag_value<'a>(
    args: &'a [String],
    index: &mut usize,
    flag: &str,
) -> Result<&'a str, String> {
    *index += 1;
    let value = args
        .get(*index)
        .ok_or_else(|| format!("missing value for {flag}"))?;
    if value.is_empty() {
        return Err(format!("missing value for {flag}"));
    }
    Ok(value)
}

fn parse_remove_game_args(args: &[String]) -> Result<RemoveGameCliConfig, String> {
    let steam_path = path_arg(string_arg(args, 1, "<steam_path>")?, "<steam_path>")?;
    let app_id = string_arg(args, 2, "<app_id>")?;
    if !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("invalid <app_id>: {app_id}"));
    }
    let mut full = false;
    let mut remove_keys = false;
    let mut index = 3usize;
    while index < args.len() {
        match args[index].as_str() {
            "--full" => full = true,
            "--remove-keys" => remove_keys = true,
            other => return Err(format!("unknown remove-game option: {other}")),
        }
        index += 1;
    }
    let scope = if remove_keys {
        RemoveGameScope::FullWithKeys
    } else if full {
        RemoveGameScope::Full
    } else {
        RemoveGameScope::LuaOnly
    };
    Ok(RemoveGameCliConfig {
        steam_path,
        app_id: app_id.to_string(),
        scope,
    })
}

fn parse_add_game_args(args: &[String]) -> Result<AddGameCliConfig, String> {
    let steam_path = path_arg(string_arg(args, 1, "<steam_path>")?, "<steam_path>")?;
    let app_id_raw = string_arg(args, 2, "<app_id>")?;
    if !app_id_raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("invalid <app_id>: {app_id_raw}"));
    }
    let mut data_dir = PathBuf::from(".");
    let mut library_path = None;
    let mut lua_path = None;
    let mut source = "freelua".to_string();
    let mut ryuu_key = None;
    let mut ryuu_premium = false;
    let mut ryuu_branch = None;
    let mut ryuu_file_type = None;
    let mut hubcap_key = None;
    let mut depotbox_key = None;
    let mut manifesthub_key = None;
    let mut use_hubcap = false;
    let mut game_name = None;
    let mut build_id = None;
    let mut manifest_overrides = BTreeMap::new();
    let mut decrypt_manifests = false;
    let mut pin_manifests = true;
    let mut write_acf = true;
    let mut download_content = false;
    let mut output_root = None;
    let mut use_cm = true;
    let mut index = 3usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--lua" => {
                lua_path = Some(path_arg(next_flag_value(args, &mut index, flag)?, "--lua")?);
            }
            "--data-dir" => {
                data_dir = path_arg(next_flag_value(args, &mut index, flag)?, "--data-dir")?;
            }
            "--library" => {
                library_path = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--library",
                )?);
            }
            "--source" => {
                let value = next_flag_value(args, &mut index, flag)?;
                if !matches!(value, "freelua" | "ryuu" | "hubcap" | "depotbox") {
                    return Err(format!("invalid --source: {value}"));
                }
                source = value.to_string();
            }
            "--ryuu-key" => {
                ryuu_key = Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--ryuu-premium" => ryuu_premium = true,
            "--ryuu-branch" => {
                ryuu_branch = Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--ryuu-file-type" => {
                ryuu_file_type = Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--hubcap-key" => {
                hubcap_key = Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--depotbox-key" => {
                depotbox_key = Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--manifesthub-key" => {
                manifesthub_key = Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--use-hubcap" => use_hubcap = true,
            "--name" => {
                game_name = Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--build-id" => {
                build_id = Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--pin" => {
                let value = next_flag_value(args, &mut index, flag)?;
                let Some((depot, gid)) = value.split_once('=') else {
                    return Err(format!("invalid --pin: {value}"));
                };
                if depot.is_empty()
                    || gid.is_empty()
                    || !depot.bytes().all(|b| b.is_ascii_digit())
                    || !gid.bytes().all(|b| b.is_ascii_digit())
                {
                    return Err(format!("invalid --pin: {value}"));
                }
                manifest_overrides.insert(depot.to_string(), gid.to_string());
            }
            "--decrypt" => decrypt_manifests = true,
            "--no-pin" => pin_manifests = false,
            "--no-acf" => write_acf = false,
            "--download-content" => download_content = true,
            "--output-root" => {
                output_root = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--output-root",
                )?);
            }
            "--no-cm" => use_cm = false,
            other => return Err(format!("unknown add-game option: {other}")),
        }
        index += 1;
    }
    Ok(AddGameCliConfig {
        steam_path,
        app_id: app_id_raw.to_string(),
        data_dir,
        library_path,
        lua_path,
        source,
        ryuu_key,
        ryuu_premium,
        ryuu_branch,
        ryuu_file_type,
        hubcap_key,
        depotbox_key,
        manifesthub_key,
        use_hubcap,
        game_name,
        build_id,
        manifest_overrides,
        decrypt_manifests,
        pin_manifests,
        write_acf,
        download_content,
        output_root,
        use_cm,
    })
}

fn parse_batch_args(args: &[String]) -> Result<BatchCliConfig, String> {
    let steam_path = path_arg(string_arg(args, 1, "<steam_path>")?, "<steam_path>")?;
    let data_dir = path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?;
    let mut files = Vec::new();
    let mut library = None;
    let mut dry_run = false;
    let mut decrypt_manifests = false;
    let mut pin_manifests = true;
    let mut write_acf = true;
    let mut index = 3usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--library" => {
                library = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--library",
                )?);
            }
            "--dry-run" => dry_run = true,
            "--decrypt" => decrypt_manifests = true,
            "--no-pin" => pin_manifests = false,
            "--no-acf" => write_acf = false,
            other if other.starts_with("--") => {
                return Err(format!("unknown batch option: {other}"));
            }
            other => files.push(path_arg(other, "<file>")?),
        }
        index += 1;
    }
    if files.is_empty() {
        return Err("missing <file>".to_string());
    }
    Ok(BatchCliConfig {
        steam_path,
        data_dir,
        files,
        library,
        dry_run,
        decrypt_manifests,
        pin_manifests,
        write_acf,
    })
}

fn parse_older_version_args(args: &[String]) -> Result<OlderVersionCliConfig, String> {
    let steam_path = path_arg(string_arg(args, 1, "<steam_path>")?, "<steam_path>")?;
    let app_id = string_arg(args, 2, "<app_id>")?.to_string();
    let build_id = string_arg(args, 3, "<build_id>")?.to_string();
    let mut library = None;
    let mut data_dir = PathBuf::from(".");
    let mut game_name = None;
    let mut download_content = true;
    let mut use_cm = true;
    let mut write_acf = !cfg!(windows);
    let mut index = 4usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--library" => {
                library = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--library",
                )?);
            }
            "--data-dir" => {
                data_dir = path_arg(next_flag_value(args, &mut index, flag)?, "--data-dir")?;
            }
            "--name" => {
                game_name = Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--no-content" => download_content = false,
            "--no-cm" => use_cm = false,
            "--no-acf" => write_acf = false,
            other => return Err(format!("unknown older-version option: {other}")),
        }
        index += 1;
    }
    Ok(OlderVersionCliConfig {
        steam_path,
        app_id,
        build_id,
        library,
        data_dir,
        game_name,
        download_content,
        use_cm,
        write_acf,
    })
}

fn parse_linux_steam_args(args: &[String]) -> Result<Command, String> {
    let sub = args
        .get(2)
        .ok_or_else(|| "missing linux steam subcommand".to_string())?;
    match sub.as_str() {
        "kill" => Ok(Command::LinuxSteamKill),
        "status" => Ok(Command::LinuxSteamStatus),
        "start" => {
            let mut config = LinuxSteamStartCliConfig::default();
            let mut index = 3usize;
            while index < args.len() {
                let flag = args[index].as_str();
                match flag {
                    "--steam" => {
                        config.steam_path = Some(path_arg(
                            next_flag_value(args, &mut index, flag)?,
                            "--steam",
                        )?);
                    }
                    "--home" => {
                        config.home = Some(path_arg(
                            next_flag_value(args, &mut index, flag)?,
                            "--home",
                        )?);
                    }
                    "--sls" => {
                        config.cached_slssteam =
                            Some(next_flag_value(args, &mut index, flag)?.to_string());
                    }
                    "--lib" => {
                        config.cached_library_inject =
                            Some(next_flag_value(args, &mut index, flag)?.to_string());
                    }
                    other => return Err(format!("unknown linux steam start option: {other}")),
                }
                index += 1;
            }
            Ok(Command::LinuxSteamStart(Box::new(config)))
        }
        other => Err(format!("unknown linux steam subcommand: {other}")),
    }
}

fn parse_linux_args(args: &[String]) -> Result<Command, String> {
    let sub = args
        .get(1)
        .ok_or_else(|| "missing linux subcommand".to_string())?;
    match sub.as_str() {
        "steam" => parse_linux_steam_args(args),
        "setup" => {
            let steam_path = path_arg(string_arg(args, 2, "<steam_path>")?, "<steam_path>")?;
            let mut home = None;
            let mut check = false;
            let mut reinstall = false;
            let mut restart = false;
            let mut index = 3usize;
            while index < args.len() {
                let flag = args[index].as_str();
                match flag {
                    "--home" => {
                        home = Some(path_arg(
                            next_flag_value(args, &mut index, flag)?,
                            "--home",
                        )?);
                    }
                    "--check" => check = true,
                    "--reinstall" => reinstall = true,
                    "--restart" => restart = true,
                    other => return Err(format!("unknown linux setup option: {other}")),
                }
                index += 1;
            }
            Ok(Command::LinuxSetup(Box::new(LinuxSetupCliConfig {
                steam_path,
                home,
                check,
                reinstall,
                restart,
            })))
        }
        "achievements" => {
            let mut app_ids = Vec::new();
            let mut root = PathBuf::from(".");
            let mut home = None;
            let mut python = "python3".to_string();
            let mut index = 2usize;
            while index < args.len() {
                let arg = args[index].as_str();
                match arg {
                    "--root" => {
                        root = path_arg(next_flag_value(args, &mut index, arg)?, "--root")?;
                    }
                    "--home" => {
                        home = Some(path_arg(next_flag_value(args, &mut index, arg)?, "--home")?);
                    }
                    "--python" => {
                        python = next_flag_value(args, &mut index, arg)?.to_string();
                    }
                    other if other.starts_with("--") => {
                        return Err(format!("unknown linux achievements option: {other}"));
                    }
                    other => {
                        if other.is_empty() || !other.bytes().all(|byte| byte.is_ascii_digit()) {
                            return Err(format!("invalid <app_id>: {other}"));
                        }
                        let id = other
                            .parse::<i64>()
                            .map_err(|_| format!("invalid <app_id>: {other}"))?;
                        app_ids.push(id);
                    }
                }
                index += 1;
            }
            if app_ids.is_empty() {
                return Err("missing <app_id>".to_string());
            }
            Ok(Command::LinuxAchievements(Box::new(
                LinuxAchievementsCliConfig {
                    app_ids,
                    root,
                    home,
                    python,
                },
            )))
        }
        "shortcut" => {
            let appid = string_arg(args, 2, "<appid>")?;
            if appid.is_empty() || !appid.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(format!("invalid <appid>: {appid}"));
            }
            let game_name = string_arg(args, 3, "<game_name>")?.to_string();
            let mut home = None;
            let mut sgdb_api_key = String::new();
            let mut index = 4usize;
            while index < args.len() {
                let flag = args[index].as_str();
                match flag {
                    "--home" => {
                        home = Some(path_arg(
                            next_flag_value(args, &mut index, flag)?,
                            "--home",
                        )?);
                    }
                    "--sgdb-key" => {
                        sgdb_api_key = next_flag_value(args, &mut index, flag)?.to_string();
                    }
                    other => return Err(format!("unknown linux shortcut option: {other}")),
                }
                index += 1;
            }
            Ok(Command::LinuxShortcut(Box::new(LinuxShortcutCliConfig {
                appid: appid.to_string(),
                game_name,
                home,
                sgdb_api_key,
            })))
        }
        other => Err(format!("unknown linux subcommand: {other}")),
    }
}

fn parse_gen_emu_args(args: &[String]) -> Result<GenEmuCliConfig, String> {
    let app_id = string_arg(args, 1, "<app_id>")?;
    if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("invalid <app_id>: {app_id}"));
    }
    let mut mode = GenEmuMode::SteamSettings;
    let mut dst_steam_settings_folder = None;
    let mut root = PathBuf::from(".");
    let mut steam_root = None;
    let mut data_dir = PathBuf::from(".");
    let mut username = None;
    let mut password = None;
    let mut steam32_id = None;
    let mut index = 2usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--mode" => {
                let value = next_flag_value(args, &mut index, flag)?;
                mode =
                    GenEmuMode::parse(value).ok_or_else(|| format!("invalid --mode: {value}"))?;
            }
            "--settings-dir" => {
                dst_steam_settings_folder = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--settings-dir",
                )?);
            }
            "--root" => {
                root = path_arg(next_flag_value(args, &mut index, flag)?, "--root")?;
            }
            "--steam" => {
                steam_root = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--steam",
                )?);
            }
            "--data-dir" => {
                data_dir = path_arg(next_flag_value(args, &mut index, flag)?, "--data-dir")?;
            }
            "--username" => {
                username = Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--password" => {
                password = Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--steam32-id" => {
                steam32_id = Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            other => return Err(format!("unknown gen-emu option: {other}")),
        }
        index += 1;
    }
    let steam_root = steam_root.ok_or_else(|| "missing --steam".to_string())?;
    Ok(GenEmuCliConfig {
        app_id: app_id.to_string(),
        mode,
        dst_steam_settings_folder,
        root,
        steam_root,
        data_dir,
        username,
        password,
        steam32_id,
    })
}

fn parse_manifest_args(args: &[String]) -> Result<Command, String> {
    let sub = args
        .get(1)
        .ok_or_else(|| "missing manifest subcommand".to_string())?;
    match sub.as_str() {
        "check" => Ok(Command::ManifestCheck {
            tracking_dir: path_arg(string_arg(args, 2, "<tracking_dir>")?, "<tracking_dir>")?,
        }),
        "preserve" => {
            let steam_root = path_arg(string_arg(args, 2, "<steam_root>")?, "<steam_root>")?;
            let staging_dir = path_arg(string_arg(args, 3, "<staging_dir>")?, "<staging_dir>")?;
            let mut interval_secs = 5u64;
            let mut iterations = 0u64;
            let mut disabled = false;
            let mut index = 4usize;
            while index < args.len() {
                let flag = args[index].as_str();
                match flag {
                    "--interval-secs" => {
                        let raw = next_flag_value(args, &mut index, flag)?;
                        interval_secs = raw
                            .parse::<u64>()
                            .map_err(|_| format!("invalid --interval-secs: {raw}"))?;
                    }
                    "--iterations" => {
                        let raw = next_flag_value(args, &mut index, flag)?;
                        iterations = raw
                            .parse::<u64>()
                            .map_err(|_| format!("invalid --iterations: {raw}"))?;
                    }
                    "--disabled" => disabled = true,
                    other => return Err(format!("unknown manifest preserve option: {other}")),
                }
                index += 1;
            }
            Ok(Command::ManifestPreserve {
                steam_root,
                staging_dir,
                interval_secs,
                iterations,
                disabled,
            })
        }
        other => Err(format!("unknown manifest subcommand: {other}")),
    }
}

fn parse_update_args(args: &[String]) -> Result<Command, String> {
    let sub = args
        .get(1)
        .ok_or_else(|| "missing update subcommand".to_string())?;
    match sub.as_str() {
        "check" => Ok(Command::UpdateCheck),
        "notes" => Ok(Command::UpdateNotes {
            version: string_arg(args, 2, "<version>")?.to_string(),
        }),
        other => Err(format!("unknown update subcommand: {other}")),
    }
}

fn parse_uplay_variant(raw: &str) -> Result<UplayVariant, String> {
    match raw {
        "r1" => Ok(UplayVariant::R1),
        "r2" => Ok(UplayVariant::R2),
        other => Err(format!("invalid <r1|r2>: {other}")),
    }
}

fn parse_dlc_install_args(args: &[String], cream: bool) -> Result<Command, String> {
    let game_dir = path_arg(string_arg(args, 2, "<game_dir>")?, "<game_dir>")?;
    let app_id = i64_arg(args, 3, "<app_id>")?;
    let mut dlc_ids = Vec::new();
    let mut dll32 = None;
    let mut dll64 = None;
    let mut smoke_dir = None;
    let mut index = 4usize;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "--dll-32" if cream => {
                dll32 = Some(path_arg(
                    next_flag_value(args, &mut index, arg)?,
                    "--dll-32",
                )?);
            }
            "--dll-64" if cream => {
                dll64 = Some(path_arg(
                    next_flag_value(args, &mut index, arg)?,
                    "--dll-64",
                )?);
            }
            "--smoke-dir" if !cream => {
                smoke_dir = Some(path_arg(
                    next_flag_value(args, &mut index, arg)?,
                    "--smoke-dir",
                )?);
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown dlc option: {other}"));
            }
            other => {
                let id = other
                    .parse::<i64>()
                    .map_err(|_| format!("invalid <dlc_id>: {other}"))?;
                dlc_ids.push(id);
            }
        }
        index += 1;
    }
    if dlc_ids.is_empty() {
        return Err("missing <dlc_id>".to_string());
    }
    if cream {
        Ok(Command::DlcInstallCream {
            game_dir,
            app_id,
            dlc_ids,
            dll32,
            dll64,
        })
    } else {
        Ok(Command::DlcInstallSmoke {
            game_dir,
            app_id,
            dlc_ids,
            smoke_dir,
        })
    }
}

fn parse_dlc_args(args: &[String]) -> Result<Command, String> {
    let sub = args
        .get(1)
        .ok_or_else(|| "missing dlc subcommand".to_string())?;
    match sub.as_str() {
        "check" => {
            let raw = string_arg(args, 2, "<app_id>")?;
            if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(format!("invalid <app_id>: {raw}"));
            }
            let app_id = raw
                .parse::<u64>()
                .map_err(|_| format!("invalid <app_id>: {raw}"))?;
            let mut steam_path = None;
            let mut index = 3usize;
            while index < args.len() {
                let flag = args[index].as_str();
                match flag {
                    "--steam" => {
                        steam_path = Some(path_arg(
                            next_flag_value(args, &mut index, flag)?,
                            "--steam",
                        )?);
                    }
                    other => return Err(format!("unknown dlc check option: {other}")),
                }
                index += 1;
            }
            Ok(Command::DlcCheck(Box::new(DlcCheckCliConfig {
                app_id,
                steam_path,
            })))
        }
        "status" => Ok(Command::DlcStatus {
            game_dir: path_arg(string_arg(args, 2, "<game_dir>")?, "<game_dir>")?,
        }),
        "install-cream" => parse_dlc_install_args(args, true),
        "uninstall-cream" => Ok(Command::DlcUninstallCream {
            game_dir: path_arg(string_arg(args, 2, "<game_dir>")?, "<game_dir>")?,
        }),
        "install-smoke" => parse_dlc_install_args(args, false),
        "uninstall-smoke" => Ok(Command::DlcUninstallSmoke {
            game_dir: path_arg(string_arg(args, 2, "<game_dir>")?, "<game_dir>")?,
        }),
        "install-uplay" | "uninstall-uplay" => {
            let variant = parse_uplay_variant(string_arg(args, 2, "<r1|r2>")?)?;
            let game_dir = path_arg(string_arg(args, 3, "<game_dir>")?, "<game_dir>")?;
            if sub == "uninstall-uplay" {
                return Ok(Command::DlcUninstallUplay { variant, game_dir });
            }
            let mut unlocker_dir = None;
            let mut index = 4usize;
            while index < args.len() {
                let flag = args[index].as_str();
                match flag {
                    "--unlocker-dir" => {
                        unlocker_dir = Some(path_arg(
                            next_flag_value(args, &mut index, flag)?,
                            "--unlocker-dir",
                        )?);
                    }
                    other => return Err(format!("unknown dlc option: {other}")),
                }
                index += 1;
            }
            Ok(Command::DlcInstallUplay {
                variant,
                game_dir,
                unlocker_dir,
            })
        }
        other => Err(format!("unknown dlc subcommand: {other}")),
    }
}

fn parse_lua_args(args: &[String]) -> Result<Command, String> {
    let sub = args
        .get(1)
        .ok_or_else(|| "missing lua subcommand".to_string())?;
    match sub.as_str() {
        "parse" => Ok(Command::LuaParse {
            path: path_arg(string_arg(args, 2, "<path>")?, "<path>")?,
        }),
        "pin" => {
            let path = path_arg(string_arg(args, 2, "<path>")?, "<path>")?;
            let mut pins = Vec::new();
            for raw in &args[3..] {
                let Some((depot, gid)) = raw.split_once('=') else {
                    return Err(format!("invalid <depot=gid>: {raw}"));
                };
                if depot.is_empty()
                    || gid.is_empty()
                    || !depot.bytes().all(|byte| byte.is_ascii_digit())
                    || !gid.bytes().all(|byte| byte.is_ascii_digit())
                {
                    return Err(format!("invalid <depot=gid>: {raw}"));
                }
                pins.push((depot.to_string(), gid.to_string()));
            }
            if pins.is_empty() {
                return Err("missing <depot=gid>".to_string());
            }
            Ok(Command::LuaPin { path, pins })
        }
        "remove-depots" => {
            let path = path_arg(string_arg(args, 2, "<path>")?, "<path>")?;
            let mut depots = Vec::new();
            for raw in &args[3..] {
                if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(format!("invalid <depot_id>: {raw}"));
                }
                depots.push(raw.clone());
            }
            if depots.is_empty() {
                return Err("missing <depot_id>".to_string());
            }
            Ok(Command::LuaRemoveDepots { path, depots })
        }
        other => Err(format!("unknown lua subcommand: {other}")),
    }
}

fn parse_pins_args(args: &[String]) -> Result<Command, String> {
    let sub = args
        .get(1)
        .ok_or_else(|| "missing pins subcommand".to_string())?;
    match sub.as_str() {
        "list" => {
            let steam_path = path_arg(string_arg(args, 2, "<steam_path>")?, "<steam_path>")?;
            let mut data_dir = PathBuf::from(".");
            let mut index = 3usize;
            while index < args.len() {
                let flag = args[index].as_str();
                match flag {
                    "--data-dir" => {
                        data_dir =
                            path_arg(next_flag_value(args, &mut index, flag)?, "--data-dir")?;
                    }
                    other => return Err(format!("unknown pins list option: {other}")),
                }
                index += 1;
            }
            Ok(Command::PinsList {
                steam_path,
                data_dir,
            })
        }
        "set" => {
            let steam_path = path_arg(string_arg(args, 2, "<steam_path>")?, "<steam_path>")?;
            let app_id = string_arg(args, 3, "<app_id>")?;
            if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(format!("invalid <app_id>: {app_id}"));
            }
            let mut allow_update = None;
            let mut data_dir = PathBuf::from(".");
            let mut index = 4usize;
            while index < args.len() {
                let flag = args[index].as_str();
                match flag {
                    "--allow-update" => allow_update = Some(true),
                    "--pin" => allow_update = Some(false),
                    "--data-dir" => {
                        data_dir =
                            path_arg(next_flag_value(args, &mut index, flag)?, "--data-dir")?;
                    }
                    other => return Err(format!("unknown pins set option: {other}")),
                }
                index += 1;
            }
            let Some(allow_update) = allow_update else {
                return Err("missing --allow-update or --pin".to_string());
            };
            Ok(Command::PinsSet {
                steam_path,
                app_id: app_id.to_string(),
                allow_update,
                data_dir,
            })
        }
        other => Err(format!("unknown pins subcommand: {other}")),
    }
}

fn parse_crack_fix_args(args: &[String]) -> Result<CrackFixCliConfig, String> {
    let game_name = string_arg(args, 1, "<game_name>")?.to_string();
    let game_folder = path_arg(string_arg(args, 2, "<game_folder>")?, "<game_folder>")?;
    let mut data_dir = PathBuf::from(".");
    let mut game_index = 0u32;
    let mut fix_index = 0u32;
    let mut yes = false;
    let mut index = 3usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--data-dir" => {
                data_dir = path_arg(next_flag_value(args, &mut index, flag)?, "--data-dir")?;
            }
            "--game-index" => {
                game_index =
                    parse_u32_arg(next_flag_value(args, &mut index, flag)?, "--game-index")?;
            }
            "--fix-index" => {
                fix_index = parse_u32_arg(next_flag_value(args, &mut index, flag)?, "--fix-index")?;
            }
            "--yes" => yes = true,
            other => return Err(format!("unknown crack-fix option: {other}")),
        }
        index += 1;
    }
    Ok(CrackFixCliConfig {
        game_name,
        game_folder,
        data_dir,
        game_index,
        fix_index,
        yes,
    })
}

fn parse_unpack_args(args: &[String]) -> Result<UnpackCliConfig, String> {
    let game_dir = path_arg(string_arg(args, 1, "<game_dir>")?, "<game_dir>")?;
    let mut third_party_dir = PathBuf::from("third_party");
    let mut steamless_path = None;
    let mut dotnet_path = None;
    let mut wine_path = None;
    let mut experimental = false;
    let mut restore = false;
    let mut index = 2usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--third-party" => {
                third_party_dir =
                    path_arg(next_flag_value(args, &mut index, flag)?, "--third-party")?;
            }
            "--steamless" => {
                steamless_path = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--steamless",
                )?);
            }
            "--dotnet" => {
                dotnet_path = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--dotnet",
                )?);
            }
            "--wine-path" => {
                wine_path = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--wine-path",
                )?);
            }
            "--experimental" => experimental = true,
            "--restore" => restore = true,
            other => return Err(format!("unknown unpack option: {other}")),
        }
        index += 1;
    }
    Ok(UnpackCliConfig {
        game_dir,
        third_party_dir,
        steamless_path,
        dotnet_path,
        wine_path,
        experimental,
        restore,
    })
}

fn parse_online_fix_args(args: &[String]) -> Result<OnlineFixCliConfig, String> {
    let game_name = string_arg(args, 1, "<game_name>")?.to_string();
    let mut data_dir = PathBuf::from(".");
    let mut index = 2usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--data-dir" => {
                data_dir = path_arg(next_flag_value(args, &mut index, flag)?, "--data-dir")?;
            }
            other => return Err(format!("unknown online-fix option: {other}")),
        }
        index += 1;
    }
    Ok(OnlineFixCliConfig {
        game_name,
        data_dir,
    })
}

fn parse_steamauto_args(args: &[String]) -> Result<SteamautoCliConfig, String> {
    let app_id = string_arg(args, 1, "<app_id>")?;
    if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("invalid <app_id>: {app_id}"));
    }
    let game_dir = path_arg(string_arg(args, 2, "<game_dir>")?, "<game_dir>")?;
    let mut mode = "full".to_string();
    let mut cli_path = None;
    let mut data_dir = PathBuf::from(".");
    let mut third_party_dir = PathBuf::from("third_party");
    let mut api_key = steam_web_api_key().to_string();
    let mut index = 3usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--mode" => {
                let value = next_flag_value(args, &mut index, flag)?;
                if !matches!(value, "full" | "steamless_only") {
                    return Err(format!("invalid --mode: {value}"));
                }
                mode = value.to_string();
            }
            "--cli" => {
                cli_path = Some(path_arg(next_flag_value(args, &mut index, flag)?, "--cli")?);
            }
            "--data-dir" => {
                data_dir = path_arg(next_flag_value(args, &mut index, flag)?, "--data-dir")?;
            }
            "--third-party" => {
                third_party_dir =
                    path_arg(next_flag_value(args, &mut index, flag)?, "--third-party")?;
            }
            "--api-key" => {
                api_key = next_flag_value(args, &mut index, flag)?.to_string();
            }
            other => return Err(format!("unknown steamauto option: {other}")),
        }
        index += 1;
    }
    Ok(SteamautoCliConfig {
        app_id: app_id.to_string(),
        game_dir,
        mode,
        cli_path,
        data_dir,
        third_party_dir,
        api_key,
    })
}

fn parse_fix_game_args(args: &[String]) -> Result<FixGameCliConfig, String> {
    let app_id = i64_arg(args, 1, "<app_id>")?;
    let game_dir = path_arg(string_arg(args, 2, "<game_dir>")?, "<game_dir>")?;
    let gbe_saves_root = path_arg(string_arg(args, 3, "<gbe_saves_root>")?, "<gbe_saves_root>")?;
    let cache_dir = path_arg(string_arg(args, 4, "<cache_dir>")?, "<cache_dir>")?;
    let third_party_dir = path_arg(
        string_arg(args, 5, "<third_party_dir>")?,
        "<third_party_dir>",
    )?;
    let mut options = FixGameOptions::new(app_id, &game_dir, &gbe_saves_root);
    let mut gse_config_exe = None;
    let mut gse_run_dir = None;
    let mut steamless_path = None;
    let mut dotnet_path = None;
    let mut wine_path = None;
    let mut index = 6usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--mode" => {
                options.emu_mode = next_flag_value(args, &mut index, flag)?.to_string();
            }
            "--language" => {
                options.language = next_flag_value(args, &mut index, flag)?.to_string();
            }
            "--steam-id" => {
                options.steam_id = next_flag_value(args, &mut index, flag)?.to_string();
            }
            "--player-name" => {
                options.player_name = next_flag_value(args, &mut index, flag)?.to_string();
            }
            "--api-key" => {
                options.steam_web_api_key =
                    Some(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--avatar" => {
                options.avatar_path = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--avatar",
                )?);
            }
            "--default-avatar" => {
                options.default_avatar_path = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--default-avatar",
                )?);
            }
            "--skip-drm" => options.skip_drm_check = true,
            "--skip-steamstub" => options.skip_steamstub = true,
            "--no-steamless-experimental" => options.steamless_experimental = false,
            "--skip-goldberg-update" => options.skip_goldberg_update = true,
            "--no-launch-script" => options.create_launch_bat = false,
            "--simple-settings" => options.simple_settings = true,
            "--gse-auth" => {
                let value = next_flag_value(args, &mut index, flag)?;
                if value != "anonymous" && value != "login" {
                    return Err(format!("invalid --gse-auth: {value}"));
                }
                options.gse_auth_mode = value.to_string();
            }
            "--gse-username" => {
                options.gse_username = next_flag_value(args, &mut index, flag)?.to_string();
            }
            "--gse-password" => {
                options.gse_password = next_flag_value(args, &mut index, flag)?.to_string();
            }
            "--linux-native" => {
                options.is_linux = true;
                options.linux_native = true;
            }
            "--linux-wine" => {
                options.is_linux = true;
                options.linux_native = false;
            }
            "--windows" => options.is_linux = false,
            "--gse-config-exe" => {
                gse_config_exe = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--gse-config-exe",
                )?);
            }
            "--gse-run-dir" => {
                gse_run_dir = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--gse-run-dir",
                )?);
            }
            "--steamless" => {
                steamless_path = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--steamless",
                )?);
            }
            "--dotnet" => {
                dotnet_path = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--dotnet",
                )?);
            }
            "--wine-path" => {
                wine_path = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--wine-path",
                )?);
            }
            other => return Err(format!("unknown fix-game option: {other}")),
        }
        index += 1;
    }
    Ok(FixGameCliConfig {
        options,
        cache_dir,
        third_party_dir,
        gse_config_exe,
        gse_run_dir,
        steamless_path,
        dotnet_path,
        wine_path,
    })
}

fn parse_u64_arg(raw: &str, name: &str) -> Result<u64, String> {
    raw.parse::<u64>()
        .map_err(|_| format!("invalid {name}: {raw}"))
}

fn parse_u32_arg(raw: &str, name: &str) -> Result<u32, String> {
    raw.parse::<u32>()
        .map_err(|_| format!("invalid {name}: {raw}"))
}

fn parse_usize_arg(raw: &str, name: &str) -> Result<usize, String> {
    raw.parse::<usize>()
        .map_err(|_| format!("invalid {name}: {raw}"))
}

fn parse_download_depot_args(args: &[String]) -> Result<DownloadCliConfig, String> {
    let app_id = parse_u64_arg(string_arg(args, 2, "<app_id>")?, "<app_id>")?;
    let depot_id = parse_u64_arg(string_arg(args, 3, "<depot_id>")?, "<depot_id>")?;
    let manifest_gid = parse_u64_arg(string_arg(args, 4, "<manifest_gid>")?, "<manifest_gid>")?;
    let depot_key_hex = string_arg(args, 5, "<depot_key_hex>")?.to_lowercase();
    if depot_key_hex.len() != 64 || !depot_key_hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("invalid depot key: expected 64 hex characters".to_string());
    }
    let output_dir = path_arg(string_arg(args, 6, "<output_dir>")?, "<output_dir>")?;
    let mut manifest_path = None;
    let mut os_filter = "all".to_string();
    let mut include_dirs = Vec::new();
    let mut max_workers = 0usize;
    let mut max_hosts = 4usize;
    let mut throttle_rate = 0u64;
    let mut cell_id = 0u32;
    let mut max_servers = 20u32;
    let mut use_cm = true;
    let mut index = 7usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--manifest" => {
                manifest_path = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--manifest",
                )?);
            }
            "--os" => {
                let value = next_flag_value(args, &mut index, flag)?;
                if !matches!(value, "all" | "windows" | "linux") {
                    return Err(format!("invalid --os: {value}"));
                }
                os_filter = value.to_string();
            }
            "--include" => {
                include_dirs.push(next_flag_value(args, &mut index, flag)?.to_string());
            }
            "--workers" => {
                max_workers =
                    parse_usize_arg(next_flag_value(args, &mut index, flag)?, "--workers")?;
            }
            "--max-hosts" => {
                max_hosts =
                    parse_usize_arg(next_flag_value(args, &mut index, flag)?, "--max-hosts")?;
            }
            "--throttle" => {
                throttle_rate =
                    parse_u64_arg(next_flag_value(args, &mut index, flag)?, "--throttle")?;
            }
            "--cell" => {
                cell_id = parse_u32_arg(next_flag_value(args, &mut index, flag)?, "--cell")?;
            }
            "--max-servers" => {
                max_servers =
                    parse_u32_arg(next_flag_value(args, &mut index, flag)?, "--max-servers")?;
            }
            "--no-cm" => use_cm = false,
            other => return Err(format!("unknown download depot option: {other}")),
        }
        index += 1;
    }
    Ok(DownloadCliConfig {
        app_id,
        depot_id,
        manifest_gid,
        depot_key_hex,
        output_dir,
        manifest_path,
        os_filter,
        include_dirs,
        max_workers,
        max_hosts,
        throttle_rate,
        cell_id,
        max_servers,
        use_cm,
    })
}

fn parse_queue_run_args(args: &[String]) -> Result<QueueRunCliConfig, String> {
    let data_dir = path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?;
    let plans_dir = path_arg(string_arg(args, 3, "<plans_dir>")?, "<plans_dir>")?;
    let output_root = path_arg(string_arg(args, 4, "<output_root>")?, "<output_root>")?;
    let mut concurrency = 2u32;
    let mut max_retries = 1u32;
    let mut use_cm = true;
    let mut index = 5usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--concurrency" => {
                concurrency =
                    parse_u32_arg(next_flag_value(args, &mut index, flag)?, "--concurrency")?;
            }
            "--max-retries" => {
                max_retries =
                    parse_u32_arg(next_flag_value(args, &mut index, flag)?, "--max-retries")?;
            }
            "--no-cm" => use_cm = false,
            other => return Err(format!("unknown queue run option: {other}")),
        }
        index += 1;
    }
    Ok(QueueRunCliConfig {
        data_dir,
        plans_dir,
        output_root,
        concurrency,
        max_retries,
        use_cm,
    })
}

/// Parses arguments excluding the program name.
pub fn parse_args(args: &[String]) -> Result<Command, String> {
    if args.is_empty() {
        return Ok(Command::Help);
    }
    match args[0].as_str() {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "-V" | "--version" | "version" => Ok(Command::Version),
        "steam-path" => Ok(Command::SteamPath),
        "covers" => {
            let sub = args
                .get(1)
                .ok_or_else(|| "missing covers subcommand".to_string())?;
            match sub.as_str() {
                "stats" | "clear" | "fetch" => {
                    let mut app_ids = Vec::new();
                    let mut data_dir = PathBuf::from(".");
                    let mut force = false;
                    let mut index = 2usize;
                    if sub == "fetch" {
                        while index < args.len() && !args[index].starts_with("--") {
                            app_ids.push(args[index].clone());
                            index += 1;
                        }
                        if app_ids.is_empty() {
                            return Err("missing <app_id>".to_string());
                        }
                    }
                    while index < args.len() {
                        let flag = args[index].as_str();
                        match flag {
                            "--data-dir" => {
                                data_dir = path_arg(
                                    next_flag_value(args, &mut index, flag)?,
                                    "--data-dir",
                                )?;
                            }
                            "--force" if sub == "fetch" => force = true,
                            other => return Err(format!("unknown covers option: {other}")),
                        }
                        index += 1;
                    }
                    Ok(match sub.as_str() {
                        "stats" => Command::CoversStats { data_dir },
                        "clear" => Command::CoversClear { data_dir },
                        _ => Command::CoversFetch {
                            app_ids,
                            data_dir,
                            force,
                        },
                    })
                }
                other => Err(format!("unknown covers subcommand: {other}")),
            }
        }
        "analytics" => {
            let sub = args
                .get(1)
                .ok_or_else(|| "missing analytics subcommand".to_string())?;
            match sub.as_str() {
                "dashboard" | "export" => {
                    let mut output = None;
                    let mut data_dir = PathBuf::from(".");
                    let mut index = 2usize;
                    if sub == "export" {
                        output = Some(path_arg(string_arg(args, 2, "<output>")?, "<output>")?);
                        index = 3;
                    }
                    while index < args.len() {
                        let flag = args[index].as_str();
                        match flag {
                            "--data-dir" => {
                                data_dir = path_arg(
                                    next_flag_value(args, &mut index, flag)?,
                                    "--data-dir",
                                )?;
                            }
                            other => {
                                return Err(format!("unknown analytics option: {other}"));
                            }
                        }
                        index += 1;
                    }
                    if let Some(output) = output {
                        Ok(Command::AnalyticsExport { output, data_dir })
                    } else {
                        Ok(Command::AnalyticsDashboard { data_dir })
                    }
                }
                other => Err(format!("unknown analytics subcommand: {other}")),
            }
        }
        "export-ids" => {
            let steam_path = path_arg(string_arg(args, 1, "<steam_path>")?, "<steam_path>")?;
            let export_path = path_arg(string_arg(args, 2, "<export_path>")?, "<export_path>")?;
            let mut sls_config = None;
            let mut index = 3usize;
            while index < args.len() {
                let flag = args[index].as_str();
                match flag {
                    "--sls-config" => {
                        sls_config = Some(path_arg(
                            next_flag_value(args, &mut index, flag)?,
                            "--sls-config",
                        )?);
                    }
                    other => return Err(format!("unknown export-ids option: {other}")),
                }
                index += 1;
            }
            Ok(Command::ExportIds {
                steam_path,
                export_path,
                sls_config,
            })
        }
        "steam-updates" => {
            let sub = args
                .get(1)
                .ok_or_else(|| "missing steam-updates subcommand".to_string())?;
            let raw = args
                .get(2)
                .ok_or_else(|| "missing <steam_path>".to_string())?;
            let steam_path = path_arg(raw, "<steam_path>")?;
            match sub.as_str() {
                "status" => Ok(Command::SteamUpdatesStatus(steam_path)),
                "block" => Ok(Command::SteamUpdatesBlock(steam_path)),
                "unblock" => Ok(Command::SteamUpdatesUnblock(steam_path)),
                other => Err(format!("unknown steam-updates subcommand: {other}")),
            }
        }
        "cloud" => {
            let sub = args
                .get(1)
                .ok_or_else(|| "missing cloud subcommand".to_string())?;
            match sub.as_str() {
                "list-games" => {
                    let steam_raw = args
                        .get(2)
                        .ok_or_else(|| "missing <steam_path>".to_string())?;
                    let steam32_id = args
                        .get(3)
                        .ok_or_else(|| "missing <steam32_id>".to_string())?;
                    if steam32_id.is_empty() {
                        return Err("missing <steam32_id>".to_string());
                    }
                    Ok(Command::CloudListGames {
                        steam_path: path_arg(steam_raw, "<steam_path>")?,
                        steam32_id: steam32_id.clone(),
                    })
                }
                "list-backups" => {
                    let raw = args
                        .get(2)
                        .ok_or_else(|| "missing <backup_root>".to_string())?;
                    Ok(Command::CloudListBackups {
                        backup_root: path_arg(raw, "<backup_root>")?,
                    })
                }
                "backup-steam" => Ok(Command::CloudBackupSteam {
                    steam_path: path_arg(string_arg(args, 2, "<steam_path>")?, "<steam_path>")?,
                    steam32_id: string_arg(args, 3, "<steam32_id>")?.to_string(),
                    app_id: i64_arg(args, 4, "<app_id>")?,
                    game_name: string_arg(args, 5, "<game_name>")?.to_string(),
                    backup_root: path_arg(string_arg(args, 6, "<backup_root>")?, "<backup_root>")?,
                }),
                "restore-steam" => Ok(Command::CloudRestoreSteam {
                    backup_folder: path_arg(
                        string_arg(args, 2, "<backup_folder>")?,
                        "<backup_folder>",
                    )?,
                    steam_path: path_arg(string_arg(args, 3, "<steam_path>")?, "<steam_path>")?,
                    steam32_id: string_arg(args, 4, "<steam32_id>")?.to_string(),
                    app_id: i64_arg(args, 5, "<app_id>")?,
                    backup_dir: path_arg(string_arg(args, 6, "<backup_dir>")?, "<backup_dir>")?,
                    timestamp: string_arg(args, 7, "<timestamp>")?.to_string(),
                }),
                "scan-rclone" => Ok(Command::CloudScanRclone {
                    rclone_exe: string_arg(args, 2, "<rclone_exe>")?.to_string(),
                    remote_dest: string_arg(args, 3, "<remote_dest>")?.to_string(),
                    local_tmp: path_arg(string_arg(args, 4, "<local_tmp>")?, "<local_tmp>")?,
                }),
                "backup-rclone" => Ok(Command::CloudBackupRclone {
                    entry_json: path_arg(string_arg(args, 2, "<entry_json>")?, "<entry_json>")?,
                    rclone_exe: string_arg(args, 3, "<rclone_exe>")?.to_string(),
                    remote_dest: string_arg(args, 4, "<remote_dest>")?.to_string(),
                    timestamp: string_arg(args, 5, "<timestamp>")?.to_string(),
                }),
                "restore-entry" => {
                    let entry_json =
                        path_arg(string_arg(args, 2, "<entry_json>")?, "<entry_json>")?;
                    let mut backup_root = PathBuf::from(".");
                    let mut timestamp = String::new();
                    let mut index = 3usize;
                    while index < args.len() {
                        let flag = args[index].as_str();
                        match flag {
                            "--backup-root" => {
                                backup_root = path_arg(
                                    next_flag_value(args, &mut index, flag)?,
                                    "--backup-root",
                                )?;
                            }
                            "--timestamp" => {
                                timestamp = next_flag_value(args, &mut index, flag)?.to_string();
                            }
                            other => {
                                return Err(format!("unknown cloud restore-entry option: {other}"));
                            }
                        }
                        index += 1;
                    }
                    Ok(Command::CloudRestoreEntry {
                        entry_json,
                        backup_root,
                        timestamp,
                    })
                }
                "restore-rclone" => {
                    let entry_json =
                        path_arg(string_arg(args, 2, "<entry_json>")?, "<entry_json>")?;
                    let rclone_exe = string_arg(args, 3, "<rclone_exe>")?.to_string();
                    let local_tmp = path_arg(string_arg(args, 4, "<local_tmp>")?, "<local_tmp>")?;
                    let backup_root =
                        path_arg(string_arg(args, 5, "<backup_root>")?, "<backup_root>")?;
                    let timestamp = args.get(6).cloned().unwrap_or_default();
                    Ok(Command::CloudRestoreRclone {
                        entry_json,
                        rclone_exe,
                        local_tmp,
                        backup_root,
                        timestamp,
                    })
                }
                "authorize-drive" => Ok(Command::CloudAuthorizeDrive {
                    data_dir: path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?,
                }),
                "list-drive" => Ok(Command::CloudListDrive {
                    data_dir: path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?,
                }),
                "backup-drive" => Ok(Command::CloudBackupDrive {
                    entry_json: path_arg(string_arg(args, 2, "<entry_json>")?, "<entry_json>")?,
                    data_dir: path_arg(string_arg(args, 3, "<data_dir>")?, "<data_dir>")?,
                }),
                "restore-drive" => Ok(Command::CloudRestoreDrive {
                    entry_json: path_arg(string_arg(args, 2, "<entry_json>")?, "<entry_json>")?,
                    data_dir: path_arg(string_arg(args, 3, "<data_dir>")?, "<data_dir>")?,
                    backup_root: path_arg(string_arg(args, 4, "<backup_root>")?, "<backup_root>")?,
                    timestamp: args.get(5).cloned().unwrap_or_default(),
                }),
                other => Err(format!("unknown cloud subcommand: {other}")),
            }
        }
        "add-game" => parse_add_game_args(args).map(|config| Command::AddGame(Box::new(config))),
        "remove-game" => {
            parse_remove_game_args(args).map(|config| Command::RemoveGame(Box::new(config)))
        }
        "steamauto" => {
            parse_steamauto_args(args).map(|config| Command::Steamauto(Box::new(config)))
        }
        "online-fix" => {
            parse_online_fix_args(args).map(|config| Command::OnlineFix(Box::new(config)))
        }
        "unpack" => parse_unpack_args(args).map(|config| Command::Unpack(Box::new(config))),
        "crack-fix" => parse_crack_fix_args(args).map(|config| Command::CrackFix(Box::new(config))),
        "pins" => parse_pins_args(args),
        "lua" => parse_lua_args(args),
        "dlc" => parse_dlc_args(args),
        "manifest" => parse_manifest_args(args),
        "update" => parse_update_args(args),
        "gen-emu" => parse_gen_emu_args(args).map(|config| Command::GenEmu(Box::new(config))),
        "linux" => parse_linux_args(args),
        "batch" => parse_batch_args(args).map(|config| Command::Batch(Box::new(config))),
        "older-version" => {
            parse_older_version_args(args).map(|config| Command::OlderVersion(Box::new(config)))
        }
        "fix-game" => parse_fix_game_args(args).map(|config| Command::FixGame(Box::new(config))),
        "download" => {
            let sub = args
                .get(1)
                .ok_or_else(|| "missing download subcommand".to_string())?;
            if sub != "depot" {
                return Err(format!("unknown download subcommand: {sub}"));
            }
            parse_download_depot_args(args).map(|config| Command::DownloadDepot(Box::new(config)))
        }
        "queue" => {
            let sub = args
                .get(1)
                .ok_or_else(|| "missing queue subcommand".to_string())?;
            match sub.as_str() {
                "list" => Ok(Command::QueueList(path_arg(
                    args.get(2).map(String::as_str).unwrap_or(""),
                    "<data_dir>",
                )?)),
                "enqueue" => {
                    let data_dir =
                        path_arg(args.get(2).map(String::as_str).unwrap_or(""), "<data_dir>")?;
                    let app_id = args.get(3).ok_or_else(|| "missing <app_id>".to_string())?;
                    if app_id.is_empty() {
                        return Err("missing <app_id>".to_string());
                    }
                    let name = args.get(4).ok_or_else(|| "missing <name>".to_string())?;
                    let source = args
                        .get(5)
                        .cloned()
                        .unwrap_or_else(|| "freelua".to_string());
                    Ok(Command::QueueEnqueue {
                        data_dir,
                        app_id: app_id.clone(),
                        name: name.clone(),
                        source,
                    })
                }
                "pause" | "resume" | "clear" | "requeue" => {
                    let data_dir =
                        path_arg(args.get(2).map(String::as_str).unwrap_or(""), "<data_dir>")?;
                    Ok(match sub.as_str() {
                        "pause" => Command::QueuePause(data_dir),
                        "resume" => Command::QueueResume(data_dir),
                        "clear" => Command::QueueClear(data_dir),
                        _ => Command::QueueRequeue(data_dir),
                    })
                }
                "run" => {
                    parse_queue_run_args(args).map(|config| Command::QueueRun(Box::new(config)))
                }
                "cancel" | "retry" => {
                    let data_dir =
                        path_arg(args.get(2).map(String::as_str).unwrap_or(""), "<data_dir>")?;
                    let item_id = args.get(3).ok_or_else(|| "missing <item_id>".to_string())?;
                    if item_id.is_empty() {
                        return Err("missing <item_id>".to_string());
                    }
                    if sub == "cancel" {
                        Ok(Command::QueueCancel {
                            data_dir,
                            item_id: item_id.clone(),
                        })
                    } else {
                        Ok(Command::QueueRetry {
                            data_dir,
                            item_id: item_id.clone(),
                        })
                    }
                }
                other => Err(format!("unknown queue subcommand: {other}")),
            }
        }
        "settings" => parse_settings_args(args),
        "recent" => parse_recent_args(args),
        "library" => parse_library_args(args),
        "acf" => parse_acf_args(args),
        other => Err(format!("unknown command: {other}")),
    }
}

fn parse_settings_args(args: &[String]) -> Result<Command, String> {
    let sub = args
        .get(1)
        .ok_or_else(|| "missing settings subcommand".to_string())?;
    match sub.as_str() {
        "list" => Ok(Command::SettingsList {
            data_dir: path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?,
        }),
        "get" => {
            let data_dir = path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?;
            let key = string_arg(args, 3, "<key>")?.to_string();
            let mut hidden = false;
            for flag in &args[4..] {
                match flag.as_str() {
                    "--hidden" => hidden = true,
                    other => return Err(format!("unknown settings get option: {other}")),
                }
            }
            Ok(Command::SettingsGet {
                data_dir,
                key,
                hidden,
            })
        }
        "set" => {
            let data_dir = path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?;
            let key = string_arg(args, 3, "<key>")?.to_string();
            let value = string_arg(args, 4, "<value>")?.to_string();
            let mut hidden = false;
            for flag in &args[5..] {
                match flag.as_str() {
                    "--hidden" => hidden = true,
                    other => return Err(format!("unknown settings set option: {other}")),
                }
            }
            Ok(Command::SettingsSet {
                data_dir,
                key,
                value,
                hidden,
            })
        }
        "clear" => Ok(Command::SettingsClear {
            data_dir: path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?,
            key: string_arg(args, 3, "<key>")?.to_string(),
        }),
        "export" => {
            let data_dir = path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?;
            let export_path = path_arg(string_arg(args, 3, "<export_path>")?, "<export_path>")?;
            let mut include_sensitive = false;
            for flag in &args[4..] {
                match flag.as_str() {
                    "--include-sensitive" => include_sensitive = true,
                    other => return Err(format!("unknown settings export option: {other}")),
                }
            }
            Ok(Command::SettingsExport {
                data_dir,
                export_path,
                include_sensitive,
            })
        }
        "import" => Ok(Command::SettingsImport {
            data_dir: path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?,
            import_path: path_arg(string_arg(args, 3, "<import_path>")?, "<import_path>")?,
        }),
        other => Err(format!("unknown settings subcommand: {other}")),
    }
}

fn parse_recent_args(args: &[String]) -> Result<Command, String> {
    let sub = args
        .get(1)
        .ok_or_else(|| "missing recent subcommand".to_string())?;
    match sub.as_str() {
        "list" => Ok(Command::RecentList {
            data_dir: path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?,
        }),
        "add" | "remove" => {
            let data_dir = path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?;
            let file = path_arg(string_arg(args, 3, "<file>")?, "<file>")?;
            if sub == "add" {
                Ok(Command::RecentAdd { data_dir, file })
            } else {
                Ok(Command::RecentRemove { data_dir, file })
            }
        }
        "clear" => Ok(Command::RecentClear {
            data_dir: path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?,
        }),
        other => Err(format!("unknown recent subcommand: {other}")),
    }
}

fn parse_library_args(args: &[String]) -> Result<Command, String> {
    let sub = args
        .get(1)
        .ok_or_else(|| "missing library subcommand".to_string())?;
    if sub != "scan" {
        return Err(format!("unknown library subcommand: {sub}"));
    }
    let steam_path = path_arg(string_arg(args, 2, "<steam_path>")?, "<steam_path>")?;
    let lua_backup_path = path_arg(string_arg(args, 3, "<lua_backup_dir>")?, "<lua_backup_dir>")?;
    let mut scan_all = false;
    let mut json_out = None;
    let mut text_out = None;
    let mut index = 4usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--all" => scan_all = true,
            "--json" => {
                json_out = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--json",
                )?);
            }
            "--text" => {
                text_out = Some(path_arg(
                    next_flag_value(args, &mut index, flag)?,
                    "--text",
                )?);
            }
            other => return Err(format!("unknown library scan option: {other}")),
        }
        index += 1;
    }
    Ok(Command::LibraryScan {
        steam_path,
        lua_backup_path,
        scan_all,
        json_out,
        text_out,
    })
}

fn parse_acf_args(args: &[String]) -> Result<Command, String> {
    let sub = args
        .get(1)
        .ok_or_else(|| "missing acf subcommand".to_string())?;
    match sub.as_str() {
        "list" => Ok(Command::AcfList {
            data_dir: path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?,
        }),
        "apply" => Ok(Command::AcfApply {
            data_dir: path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?,
            steam_path: path_arg(string_arg(args, 3, "<steam_path>")?, "<steam_path>")?,
        }),
        "enqueue" => {
            let data_dir = path_arg(string_arg(args, 2, "<data_dir>")?, "<data_dir>")?;
            let app_id = string_arg(args, 3, "<app_id>")?;
            if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(format!("invalid <app_id>: {app_id}"));
            }
            let build_id = string_arg(args, 4, "<build_id>")?;
            if build_id.is_empty() || !build_id.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(format!("invalid <build_id>: {build_id}"));
            }
            let mut pins = BTreeMap::new();
            let mut index = 5usize;
            while index < args.len() {
                let flag = args[index].as_str();
                match flag {
                    "--pin" => {
                        let value = next_flag_value(args, &mut index, flag)?;
                        let Some((depot, gid)) = value.split_once('=') else {
                            return Err(format!("invalid --pin: {value}"));
                        };
                        if depot.is_empty()
                            || gid.is_empty()
                            || !depot.bytes().all(|b| b.is_ascii_digit())
                            || !gid.bytes().all(|b| b.is_ascii_digit())
                        {
                            return Err(format!("invalid --pin: {value}"));
                        }
                        pins.insert(depot.to_string(), gid.to_string());
                    }
                    other => return Err(format!("unknown acf enqueue option: {other}")),
                }
                index += 1;
            }
            Ok(Command::AcfEnqueue {
                data_dir,
                app_id: app_id.to_string(),
                build_id: build_id.to_string(),
                pins,
            })
        }
        other => Err(format!("unknown acf subcommand: {other}")),
    }
}

fn detect_steam_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        sff_core::registry::find_steam_path_from_registry()
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME")?;
        sff_core::steam_path::linux_steam_probe(std::path::Path::new(&home))
    }
}

/// External side-effect boundary used by `run_with`.
pub trait CliRuntime {
    /// Runs an rclone command and returns `(exit_code, stderr_or_stdout)`.
    fn run_rclone(&self, argv: &[String]) -> (i32, String);
    /// Runs the Google Drive OAuth flow for `data_dir`.
    fn authorize_drive(&self, data_dir: &Path, log: &dyn Fn(&str)) -> bool;
    /// Lists Google Drive backup locations.
    fn drive_list(&self, data_dir: &Path, log: &dyn Fn(&str)) -> Result<serde_json::Value, String>;
    /// Uploads one save entry to Google Drive.
    fn drive_backup(
        &self,
        data_dir: &Path,
        entry: &serde_json::Value,
        log: &dyn Fn(&str),
    ) -> Result<bool, String>;
    /// Restores one save entry from Google Drive.
    fn drive_restore(
        &self,
        data_dir: &Path,
        entry: &serde_json::Value,
        backup_root: &Path,
        timestamp: &str,
        log: &dyn Fn(&str),
    ) -> Result<serde_json::Value, String>;
    /// Runs the end-to-end add-game pipeline.
    fn run_add_game(
        &self,
        config: &AddGameCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<AddGameReport, String>;
    /// Removes an app's Steam metadata.
    fn run_remove_game(
        &self,
        config: &RemoveGameCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<RemoveGameReport, String>;
    /// Runs the Fix Game pipeline with the supplied paths and options.
    fn run_fix_game(&self, config: &FixGameCliConfig, log: &dyn Fn(&str)) -> bool;
    /// Runs SteamAutoCrack and returns its exit code.
    fn run_steamauto(&self, config: &SteamautoCliConfig, log: &dyn Fn(&str))
    -> Result<i32, String>;
    /// Searches online-fix.me and opens the matched page.
    fn run_online_fix(&self, config: &OnlineFixCliConfig, log: &dyn Fn(&str)) -> bool;
    /// Unpacks SteamStub executables or restores backups; returns processed count.
    fn run_unpack(&self, config: &UnpackCliConfig, log: &dyn Fn(&str)) -> usize;
    /// Downloads and applies a crack fix; returns `(applied, message)`.
    fn run_crack_fix(&self, config: &CrackFixCliConfig, log: &dyn Fn(&str)) -> (bool, String);
    /// Checks tracked manifest updates.
    fn manifest_check(
        &self,
        tracking_dir: &Path,
        log: &dyn Fn(&str),
    ) -> Result<Vec<UpdateCheck>, String>;
    /// Checks whether a newer SteaMidra release is available.
    fn check_update(&self, log: &dyn Fn(&str))
    -> Result<(bool, Option<serde_json::Value>), String>;
    /// Fetches release notes for a version.
    fn release_notes(&self, version: &str, log: &dyn Fn(&str)) -> Result<String, String>;
    /// Lists and classifies DLCs for an app.
    fn run_dlc_check(
        &self,
        config: &DlcCheckCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<Vec<ParsedDlc>, String>;
    /// Generates Goldberg emulator config and achievement stats.
    fn run_gen_emu(&self, config: &GenEmuCliConfig, log: &dyn Fn(&str)) -> Result<(), String>;
    /// Runs SLScheevo for the given app ids.
    fn run_linux_achievements(
        &self,
        config: &LinuxAchievementsCliConfig,
        log: &dyn Fn(&str),
    ) -> bool;
    /// Creates a Linux desktop shortcut.
    fn run_shortcut(&self, config: &LinuxShortcutCliConfig, log: &dyn Fn(&str)) -> bool;
    /// Sets up .NET and SLSsteam on Linux.
    fn linux_setup(
        &self,
        config: &LinuxSetupCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<serde_json::Value, String>;
    /// Kills the running Steam process on Linux.
    fn linux_steam_kill(&self, log: &dyn Fn(&str)) -> bool;
    /// Reports whether Steam is running.
    fn linux_steam_status(&self) -> bool;
    /// Starts Steam on Linux with optional SLSteam injection.
    fn linux_steam_start(&self, config: &LinuxSteamStartCliConfig, log: &dyn Fn(&str)) -> String;
    /// Processes multiple local Lua/ZIP files.
    fn run_batch(&self, config: &BatchCliConfig, log: &dyn Fn(&str))
    -> Result<BatchReport, String>;
    /// Downgrades an app to an older build id.
    fn run_older_version(
        &self,
        config: &OlderVersionCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<OlderVersionReport, String>;
    /// Downloads one depot through the real CDN transport.
    fn download_depot(
        &self,
        config: &DownloadCliConfig,
        log: &dyn Fn(&str),
        progress: &(dyn Fn(u64, u64) + Sync),
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> bool;
    /// Runs the queue worker pool using persisted per-app download plans.
    fn queue_run(
        &self,
        config: &QueueRunCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<QueueRunSummary, String>;
}

/// Production runtime: real rclone process and Google Drive OAuth.
pub struct DefaultRuntime;

impl DefaultRuntime {
    fn download_depot_with_cm(
        &self,
        config: &DownloadCliConfig,
        log: &dyn Fn(&str),
        progress: &(dyn Fn(u64, u64) + Sync),
        cancel: &(dyn Fn() -> bool + Sync),
        shared_cm: Option<&SteamCmClient>,
        allow_connect: bool,
    ) -> bool {
        let http = match ReqwestClient::new() {
            Ok(client) => client,
            Err(err) => {
                log(&format!("Error: could not initialize HTTP client: {err}"));
                return false;
            }
        };
        let cm_credentials = if config.use_cm {
            let client = match shared_cm {
                Some(client) => Some(client.clone()),
                None if allow_connect => match SteamCmClient::connect(Duration::from_secs(20)) {
                    Ok(client) => {
                        log(
                            "[native] Steam CM connected for manifest request codes and CDN tokens",
                        );
                        Some(client)
                    }
                    Err(err) => {
                        log(&format!(
                            "[native] Steam CM unavailable ({err}); continuing without CM credentials"
                        ));
                        None
                    }
                },
                None => None,
            };
            client.map(|client| {
                CachedCmCredentials::new(
                    Box::new(client),
                    Box::new(|| now_seconds().max(0.0) as u64),
                )
                .with_log(log)
            })
        } else {
            if allow_connect {
                log("[native] Steam CM disabled (--no-cm)");
            }
            None
        };
        let session = SteamCdnSession::new(&http, config.cell_id)
            .with_max_servers(config.max_servers)
            .with_probing(true);
        let session = match cm_credentials.as_ref() {
            Some(credentials) => session.with_credentials(credentials),
            None => session,
        };
        let include_dirs = if config.include_dirs.is_empty() {
            None
        } else {
            Some(config.include_dirs.as_slice())
        };
        let request = DepotDownloadRequest {
            app_id: config.app_id,
            depot_id: config.depot_id,
            manifest_gid: config.manifest_gid,
            depot_key_hex: &config.depot_key_hex,
            output_dir: &config.output_dir,
            manifest_bytes: None,
            manifest_path: config.manifest_path.as_deref(),
            os_filter: &config.os_filter,
            include_dirs,
            throttle_rate: config.throttle_rate,
            max_hosts: config.max_hosts,
            retry_base_delay_ms: 250,
            max_workers: config.max_workers,
            cancel: Some(cancel),
            on_progress: Some(progress),
        };
        download_depot_with(&http, &session, &request, log).ok
    }
}

impl CliRuntime for DefaultRuntime {
    fn run_rclone(&self, argv: &[String]) -> (i32, String) {
        run_rclone(argv)
    }

    fn authorize_drive(&self, data_dir: &Path, log: &dyn Fn(&str)) -> bool {
        let http = match ReqwestClient::new() {
            Ok(client) => client,
            Err(err) => {
                log(&format!("[FAIL] Google Drive auth failed: {err}"));
                return false;
            }
        };
        let env = |name: &str| std::env::var(name).ok();
        let browser = |url: &str| open_browser(url).map_err(|err| err.to_string());
        let ctx = AuthorizeDriveContext {
            http: &http,
            data_dir,
            env: &env,
            open_browser: &browser,
            log,
            now: now_seconds(),
            timeout: Duration::from_secs(300),
        };
        authorize_drive(&ctx)
    }

    fn run_add_game(
        &self,
        config: &AddGameCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<AddGameReport, String> {
        let lua_source = match (&config.lua_path, config.source.as_str()) {
            (Some(path), _) => AddGameLuaSource::Local(path.clone()),
            (None, "freelua") => AddGameLuaSource::Freelua,
            (None, "ryuu") => AddGameLuaSource::Ryuu {
                key: config.ryuu_key.clone().unwrap_or_default(),
                premium: config.ryuu_premium,
                branch: config.ryuu_branch.clone(),
                file_type: config.ryuu_file_type.clone(),
            },
            (None, "hubcap") => AddGameLuaSource::Hubcap {
                key: config.hubcap_key.clone().unwrap_or_default(),
            },
            (None, "depotbox") => AddGameLuaSource::Depotbox {
                key: config.depotbox_key.clone().unwrap_or_default(),
            },
            (None, other) => return Err(format!("unsupported Lua source: {other}")),
        };
        let options = AddGameOptions {
            steam_path: config.steam_path.clone(),
            app_id: Some(config.app_id.clone()),
            data_dir: config.data_dir.clone(),
            library_path: config.library_path.clone(),
            lua_source,
            game_name: config.game_name.clone(),
            build_id: config.build_id.clone(),
            manifest_overrides: config.manifest_overrides.clone(),
            decrypt_manifests: config.decrypt_manifests,
            pin_manifests: config.pin_manifests,
            write_acf: config.write_acf,
            use_hubcap: config.use_hubcap,
            hubcap_key: config.hubcap_key.clone(),
            manifesthub_key: config.manifesthub_key.clone(),
            now_secs: now_seconds() as u64,
        };
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let ctx = AddGameContext { http: &http, log };
        let report = add_game_with(&options, &ctx).map_err(|err| err.to_string())?;
        if config.download_content {
            let plan_path = report.plan_path.as_ref().ok_or_else(|| {
                format!("no download plan was produced for app {}", report.app_id)
            })?;
            let plan = DownloadPlan::load(plan_path)?;
            let library_path = config
                .library_path
                .clone()
                .unwrap_or_else(|| config.steam_path.clone());
            let output_root = config
                .output_root
                .clone()
                .unwrap_or_else(|| library_path.join("steamapps").join("common"));
            let cm_credentials = if config.use_cm {
                match SteamCmClient::connect(Duration::from_secs(20)) {
                    Ok(client) => {
                        log(
                            "[add-game] Steam CM connected for manifest request codes and CDN tokens",
                        );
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
                            "[add-game] Steam CM unavailable ({err}); continuing without CM credentials"
                        ));
                        None
                    }
                }
            } else {
                log("[add-game] Steam CM disabled (--no-cm)");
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
            let content =
                download_plan_content_with(&plan, &output_root, &report.app_id, &downloader, log)
                    .map_err(|err| err.to_string())?;
            log(&format!(
                "[content] Downloaded {}/{} depot(s) to {}",
                content.completed_depots,
                plan.depots.len(),
                content.output_dir.display()
            ));
            if !content.failed_depots.is_empty() {
                return Err(format!(
                    "{} depot(s) failed to download for app {}",
                    content.failed_depots.len(),
                    report.app_id
                ));
            }
        }
        Ok(report)
    }

    fn run_remove_game(
        &self,
        config: &RemoveGameCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<RemoveGameReport, String> {
        let report = remove_game(&config.steam_path, &config.app_id, config.scope)
            .map_err(|err| err.to_string())?;
        if report.lua_removed {
            log("Removed Lua from Steam config");
        } else {
            log(&format!(
                "No Lua file found in Steam config for app {}",
                report.app_id
            ));
        }
        if let Some(path) = &report.acf_path {
            log(&format!(
                "Deleted ACF and {} manifest(s): {}",
                report.manifests_deleted,
                path.display()
            ));
        } else if config.scope.includes_acf() {
            log(&format!("No ACF found for app {}", report.app_id));
        }
        if config.scope.includes_keys() {
            log(&format!(
                "Removed {} decryption key(s) from config.vdf",
                report.keys_removed
            ));
        }
        Ok(report)
    }

    fn run_fix_game(&self, config: &FixGameCliConfig, log: &dyn Fn(&str)) -> bool {
        let http = match ReqwestClient::new() {
            Ok(client) => client,
            Err(err) => {
                log(&format!("Error: could not initialize HTTP client: {err}"));
                return false;
            }
        };
        let service = FixGameService::new(&config.cache_dir, &config.third_party_dir);
        let root = config
            .third_party_dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| config.third_party_dir.clone());
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
        let gse_config_exe = config.gse_config_exe.clone().or_else(|| {
            sff_core::fix_game_service::find_gse_exe_with(
                None,
                &root,
                appdata.as_deref(),
                cfg!(windows),
            )
        });
        let gse_run_dir = config.gse_run_dir.clone().or_else(|| {
            appdata
                .as_ref()
                .map(|base| base.join("SteaMidra").join("gse_tool"))
        });
        let steamless_path = config.steamless_path.clone().or_else(|| {
            sff_core::steamstub::find_steamless_with(&root, cfg!(windows), appdata.as_deref())
        });
        let dotnet_path = config.dotnet_path.clone().or_else(resolve_dotnet_path);
        let wine_program = config
            .wine_path
            .clone()
            .or_else(|| sff_core::online_fix::which("wine"));
        let backend = DefaultFixGameBackend {
            gse_config_exe,
            gse_run_dir,
            steamless_path,
            root: Some(root),
            appdata,
            dotnet_path,
            wine_program,
            is_windows: cfg!(windows),
        };
        service.fix_game_with(&http, &backend, &config.options, None, log)
    }

    fn run_steamauto(
        &self,
        config: &SteamautoCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<i32, String> {
        let root = config
            .third_party_dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| config.third_party_dir.clone());
        let cli = match &config.cli_path {
            Some(path) => path.clone(),
            None => get_steamauto_cli_path_with(None, &root).ok_or_else(|| {
                format!(
                    "SteamAutoCrack CLI not found under {}",
                    config.third_party_dir.display()
                )
            })?,
        };
        let settings = settings_store(&config.data_dir);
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
        let ctx = SteamautoRunContext {
            game_path: &config.game_dir,
            app_id: &config.app_id,
            mode: &config.mode,
            cli: &cli,
            settings: &settings,
            default_api_key: &config.api_key,
            fallback_data_dir: Some(&config.data_dir),
            print_func: log,
            run_cli: &run_cli,
        };
        run_steamauto_with(&ctx)
    }

    fn run_online_fix(&self, config: &OnlineFixCliConfig, log: &dyn Fn(&str)) -> bool {
        let http = match ReqwestClient::new() {
            Ok(client) => client,
            Err(err) => {
                log(&format!("Error: could not initialize HTTP client: {err}"));
                return false;
            }
        };
        let settings = settings_store(&config.data_dir);
        let browser = |url: &str| open_browser(url).map_err(|err| err.to_string());
        let ctx = MultiplayerFixContext {
            http: &http,
            settings: &settings,
            open_browser: &browser,
            print_fn: log,
        };
        apply_multiplayer_fix(&config.game_name, &ctx)
    }

    fn run_unpack(&self, config: &UnpackCliConfig, log: &dyn Fn(&str)) -> usize {
        if config.restore {
            return SteamStubUnpacker::restore_directory_in(&config.game_dir, log);
        }
        let root = config
            .third_party_dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| config.third_party_dir.clone());
        let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
        let steamless = config
            .steamless_path
            .clone()
            .or_else(|| find_steamless_with(&root, cfg!(windows), appdata.as_deref()));
        let dotnet = config.dotnet_path.clone().or_else(resolve_dotnet_path);
        let wine = config
            .wine_path
            .clone()
            .or_else(|| sff_core::online_fix::which("wine"));
        let unpacker = SteamStubUnpacker::new(steamless);
        let runner =
            |request: &sff_core::steamstub::SteamStubRunRequest<'_>| run_steamstub(request);
        let ctx = SteamStubRunContext {
            is_windows: cfg!(windows),
            dotnet_path: dotnet.as_deref(),
            wine_program: wine.as_deref(),
            runner: &runner,
            log,
        };
        unpacker.unpack_directory_with(&config.game_dir, config.experimental, &ctx)
    }

    fn run_crack_fix(&self, config: &CrackFixCliConfig, log: &dyn Fn(&str)) -> (bool, String) {
        let http = match ReqwestClient::new() {
            Ok(client) => client,
            Err(err) => {
                log(&format!("Error: could not initialize HTTP client: {err}"));
                return (false, format!("HTTP client error: {err}"));
            }
        };
        let game_index = config.game_index as usize;
        let fix_index = config.fix_index as usize;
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
        let yes = config.yes;
        let confirm = |prompt: &str| -> bool {
            log(prompt);
            if yes {
                return true;
            }
            let mut line = String::new();
            if std::io::stdin().read_line(&mut line).is_err() {
                return false;
            }
            matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
        };
        let cache_path = config.data_dir.join("pixeldrain_proxies.json");
        let download = |file_id: &str, temp_dir: &Path| -> Option<PathBuf> {
            let browser = |url: &str| {
                let _ = open_browser(url);
            };
            download_pixeldrain_with(
                &http,
                file_id,
                temp_dir,
                &cache_path,
                now_seconds().max(0.0) as u64,
                log,
                &browser,
            )
        };
        let extract = |archive: &Path, target: &Path, _game: &str| -> bool {
            let ext = archive
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "zip" {
                log("Extracting archive...");
                let bytes = match std::fs::read(archive) {
                    Ok(bytes) => bytes,
                    Err(err) => {
                        log(&format!("Extraction failed: {err}"));
                        return false;
                    }
                };
                match safe_extract_zip_with_password(&bytes, target, "cs.rin.ru") {
                    Ok(_) => {
                        log("Extraction complete.");
                        true
                    }
                    Err(err) => {
                        log(&format!("Extraction failed: {err}"));
                        false
                    }
                }
            } else {
                let (Some(archiver_type), Some(archiver_path)) = detect_archiver() else {
                    log("No archiver found. Install 7-Zip or WinRAR.");
                    return false;
                };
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
                let ctx = ArchiveExtractContext {
                    archive,
                    target,
                    archiver_type,
                    archiver_path: &archiver_path,
                    password: "cs.rin.ru",
                    run: &run,
                    print_fn: log,
                };
                extract_archive_with_backup(&ctx)
            }
        };
        let ctx = CrackFixContext {
            http: &http,
            select_game: &select_game,
            select_fix: &select_fix,
            confirm: &confirm,
            download: &download,
            extract: &extract,
            print_fn: log,
        };
        apply_crack_fix_with(&config.game_name, &config.game_folder, &ctx)
    }

    fn manifest_check(
        &self,
        tracking_dir: &Path,
        log: &dyn Fn(&str),
    ) -> Result<Vec<UpdateCheck>, String> {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let cm = match SteamCmClient::connect(Duration::from_secs(15)) {
            Ok(client) => Some(client),
            Err(err) => {
                log(&format!(
                    "[manifest] Steam CM unavailable ({err}); using HTTP appinfo"
                ));
                None
            }
        };
        let provider = cli_app_info_provider(&http, cm.as_ref().map(|c| c as &dyn CmClient));
        log(&format!(
            "[manifest] Checking tracked manifests in {}",
            tracking_dir.display()
        ));
        check_game_updates(tracking_dir, &provider).map_err(|err| err.to_string())
    }

    fn run_dlc_check(
        &self,
        config: &DlcCheckCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<Vec<ParsedDlc>, String> {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let cm = match SteamCmClient::connect(Duration::from_secs(15)) {
            Ok(client) => Some(client),
            Err(err) => {
                log(&format!(
                    "[dlc] Steam CM unavailable ({err}); using HTTP appinfo"
                ));
                None
            }
        };
        let provider = cli_app_info_provider(&http, cm.as_ref().map(|c| c as &dyn CmClient));
        let local_ids: Vec<u64> = config
            .steam_path
            .as_deref()
            .map(|steam_path| {
                luma_get_local_ids(steam_path)
                    .into_iter()
                    .filter_map(|id| u64::try_from(id).ok())
                    .collect()
            })
            .unwrap_or_default();
        let dlcs = classify_dlcs(&provider, config.app_id, &local_ids);
        log(&format!(
            "[dlc] Found {} DLC(s) for app {}",
            dlcs.len(),
            config.app_id
        ));
        Ok(dlcs)
    }

    fn run_gen_emu(&self, config: &GenEmuCliConfig, log: &dyn Fn(&str)) -> Result<(), String> {
        let store = settings_store(&config.data_dir);
        let username = config
            .username
            .clone()
            .or_else(|| settings_string(&store, "steam_user"))
            .unwrap_or_default();
        let password = config
            .password
            .clone()
            .or_else(|| store.get_hidden("steam_pass").ok().flatten())
            .unwrap_or_default();
        let steam32_id = config
            .steam32_id
            .clone()
            .or_else(|| settings_string(&store, "steam32_id"))
            .unwrap_or_default();
        if username.trim().is_empty() || password.trim().is_empty() || steam32_id.trim().is_empty()
        {
            return Err(
                "missing Steam credentials (provide --username, --password, --steam32-id or save them in settings)"
                    .to_string(),
            );
        }
        let inherited: Vec<(String, String)> = std::env::vars().collect();
        let run = |argv: &[String], cwd: &Path, env: &[(String, String)]| -> Result<i32, String> {
            let Some(program) = argv.first() else {
                return Err("empty generate_emu_config command".to_string());
            };
            let mut request = ProcessRequest::new(program.clone())
                .args(&argv[1..])
                .current_dir(cwd.to_path_buf())
                .timeout(Duration::from_secs(3600));
            for (key, value) in env {
                request = request.env(key.clone(), value.clone());
            }
            let output = run_process(&request).map_err(|err| err.to_string())?;
            if output.timed_out {
                return Err("generate_emu_config timed out".to_string());
            }
            Ok(output.exit_code.unwrap_or(1))
        };
        let ctx = GenEmuContext {
            root: &config.root,
            steam_root: &config.steam_root,
            app_id: &config.app_id,
            mode: config.mode,
            dst_steam_settings_folder: config.dst_steam_settings_folder.as_deref(),
            username: &username,
            password: &password,
            steam32_id: &steam32_id,
            inherited_env: &inherited,
            run: &run,
            log,
        };
        run_gen_emu_with(&ctx)
    }

    fn run_linux_achievements(
        &self,
        config: &LinuxAchievementsCliConfig,
        log: &dyn Fn(&str),
    ) -> bool {
        let home = config.home.clone().unwrap_or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from)
                .unwrap_or_default()
        });
        let runner = |argv: &[String], cwd: &Path| -> Result<(i32, Vec<String>), String> {
            let Some(program) = argv.first() else {
                return Err("empty SLScheevo command".to_string());
            };
            let output = run_process(
                &ProcessRequest::new(program.clone())
                    .args(&argv[1..])
                    .current_dir(cwd.to_path_buf())
                    .timeout(Duration::from_secs(3600)),
            )
            .map_err(|err| err.to_string())?;
            if output.timed_out {
                return Err("SLScheevo timed out".to_string());
            }
            let mut lines: Vec<String> = output.stdout.lines().map(str::to_string).collect();
            lines.extend(output.stderr.lines().map(str::to_string));
            Ok((output.exit_code.unwrap_or(1), lines))
        };
        slscheevo::generate(
            &config.root,
            &home,
            &config.python,
            &config.app_ids,
            &runner,
            log,
        )
    }

    fn run_shortcut(&self, config: &LinuxShortcutCliConfig, log: &dyn Fn(&str)) -> bool {
        let home = config.home.clone().unwrap_or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from)
                .unwrap_or_default()
        });
        let http = match ReqwestClient::new() {
            Ok(client) => client,
            Err(err) => {
                log(&format!("Error: could not initialize HTTP client: {err}"));
                return false;
            }
        };
        let ctx = ShortcutContext {
            is_linux: cfg!(target_os = "linux"),
            home: &home,
            http: &http,
            sgdb_api_key: &config.sgdb_api_key,
            print_fn: log,
        };
        create_shortcut(&config.appid, &config.game_name, &ctx)
    }

    fn check_update(
        &self,
        log: &dyn Fn(&str),
    ) -> Result<(bool, Option<serde_json::Value>), String> {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        log(&format!("[update] Current version: {VERSION}"));
        let (available, release) = update_available(&http, VERSION);
        if let Some(release) = &release
            && let Some(tag) = release.get("tag_name").and_then(serde_json::Value::as_str)
        {
            log(&format!("[update] Latest release: {tag}"));
        }
        Ok((available, release))
    }

    fn release_notes(&self, version: &str, log: &dyn Fn(&str)) -> Result<String, String> {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        log(&format!("[update] Fetching release notes for {version}"));
        Ok(core_fetch_release_notes(&http, version))
    }

    fn linux_setup(
        &self,
        config: &LinuxSetupCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<serde_json::Value, String> {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let home = config.home.clone().unwrap_or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from)
                .unwrap_or_default()
        });
        let base_env: Vec<(String, String)> = std::env::vars().collect();
        let user_dotnet = sff_core::linux_tools::user_dotnet_path(false, None, &home);
        let system_dotnet = PathBuf::from("/usr/bin/dotnet");
        let probe_dotnet = |path: &Path| -> bool {
            std::process::Command::new(path)
                .arg("--list-runtimes")
                .output()
                .ok()
                .is_some_and(|output| {
                    sff_core::linux_tools::probe_has_dotnet9(&String::from_utf8_lossy(
                        &output.stdout,
                    ))
                })
        };
        let find_path = || {
            sff_core::linux_tools::find_dotnet_with(
                &user_dotnet,
                Some(&system_dotnet),
                &probe_dotnet,
            )
            .map(|path| path.display().to_string())
        };
        let no_windows_install = |_: &dyn Fn(&str)| false;
        let install_linux = |print: &dyn Fn(&str)| -> bool {
            let script = std::env::temp_dir().join(format!(
                "steamidra_dotnet_install_{}.sh",
                std::process::id()
            ));
            let run_script = |path: &Path,
                              env: &[(String, String)]|
             -> Result<sff_core::dotnet_utils::ScriptRun, String> {
                run_bash_script(path, env, Duration::from_secs(1800))
            };
            sff_core::dotnet_utils::install_dotnet_9_linux(
                &script,
                &home,
                &base_env,
                &http,
                &run_script,
                print,
            )
        };
        let env_apply = |_: &str, _: &str| {};
        let dotnet_ok = sff_core::dotnet_utils::ensure_dotnet_9_with(
            false,
            &find_path,
            &no_windows_install,
            &install_linux,
            "",
            &env_apply,
            log,
        );
        let is_linux = cfg!(target_os = "linux");
        let installed = sff_core::slssteam::is_installed(is_linux, &home);
        let info = sff_core::slssteam::check_update_available(is_linux, &home, &http, log);
        if installed {
            log(&format!(
                "[setup] SLSsteam installed: {}",
                info.installed.as_deref().unwrap_or("unknown")
            ));
        } else {
            log("[setup] SLSsteam is not installed");
        }
        if let Some(latest) = &info.latest {
            log(&format!("[setup] Latest SLSsteam release: {latest}"));
        }
        let mut action = if installed { "check" } else { "install" };
        let need_install = !installed || config.reinstall;
        if need_install {
            if !is_linux {
                return Err("linux setup is only supported on Linux".to_string());
            }
            let temp_dir =
                std::env::temp_dir().join(format!("steamidra_setup_{}", std::process::id()));
            std::fs::create_dir_all(&temp_dir).map_err(|err| err.to_string())?;
            let run_bash = |path: &Path,
                            env: &[(String, String)]|
             -> Result<sff_core::dotnet_utils::ScriptRun, String> {
                run_bash_script(path, env, Duration::from_secs(1800))
            };
            let cleanup_zombies = || {};
            let ctx = sff_core::slssteam::HeadcrabContext {
                is_linux,
                home: &home,
                steam_path: &config.steam_path,
                temp_dir: &temp_dir,
                base_env: &base_env,
                http: &http,
                run_bash: &run_bash,
                cleanup_zombies: &cleanup_zombies,
                print_fn: log,
            };
            let ok = sff_core::slssteam::setup_via_headcrab(&ctx);
            let _ = std::fs::remove_dir_all(&temp_dir);
            if !ok {
                return Err("SLSsteam install failed".to_string());
            }
            action = if installed || config.reinstall {
                "reinstalled"
            } else {
                "installed"
            };
        }
        let mut restarted = false;
        if config.restart {
            self.linux_steam_kill(log);
            let start_config = LinuxSteamStartCliConfig {
                steam_path: Some(config.steam_path.clone()),
                home: Some(home.clone()),
                cached_slssteam: None,
                cached_library_inject: None,
            };
            let status = self.linux_steam_start(&start_config, log);
            if status == StartStatus::Failed.as_str() {
                log("[setup] Steam restart failed");
            } else {
                restarted = true;
            }
        }
        Ok(serde_json::json!({
            "installed": sff_core::slssteam::is_installed(is_linux, &home),
            "action": action,
            "update_available": info.update_available,
            "installed_version": info.installed,
            "latest": info.latest,
            "dotnet_ok": dotnet_ok,
            "restarted": restarted,
        }))
    }

    fn linux_steam_kill(&self, log: &dyn Fn(&str)) -> bool {
        let find_steam_pid = || find_process_pid("steam");
        let read_maps = |pid: u32| -> Result<String, sff_core::linux_steam_process::MapReadError> {
            std::fs::read_to_string(format!("/proc/{pid}/maps")).map_err(|err| {
                if err.kind() == std::io::ErrorKind::PermissionDenied {
                    sff_core::linux_steam_process::MapReadError::PermissionDenied
                } else {
                    sff_core::linux_steam_process::MapReadError::Other(err.to_string())
                }
            })
        };
        let kill = |pid: u32| -> Result<(), String> {
            let output = std::process::Command::new("kill")
                .arg("-9")
                .arg(pid.to_string())
                .output()
                .map_err(|err| err.to_string())?;
            if output.status.success() {
                Ok(())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
            }
        };
        let ctx = KillContext {
            is_linux: cfg!(target_os = "linux"),
            find_steam_pid: &find_steam_pid,
            read_maps: &read_maps,
            kill: &kill,
            print_fn: log,
            log,
        };
        kill_steam(&ctx).killed
    }

    fn linux_steam_status(&self) -> bool {
        is_proc_running("steam")
    }

    fn linux_steam_start(&self, config: &LinuxSteamStartCliConfig, log: &dyn Fn(&str)) -> String {
        let home = config.home.clone().unwrap_or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from)
                .unwrap_or_default()
        });
        let env_pairs: Vec<(String, String)> = std::env::vars().collect();
        let scan_broken = || -> Result<Vec<BrokenInstall>, String> {
            let Some(steam_path) = config.steam_path.as_deref() else {
                return Ok(Vec::new());
            };
            Ok(sff_core::install_guard::scan_broken_installs(steam_path)
                .into_iter()
                .map(|entry| BrokenInstall {
                    appid: entry.appid,
                    problems: entry.problems,
                })
                .collect())
        };
        let spawn = |program: &str, env: &[(String, String)]| -> Result<(), SpawnError> {
            let mut command = std::process::Command::new(program);
            command.env_clear();
            command.envs(env.iter().map(|(key, value)| (key, value)));
            command
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            match command.spawn() {
                Ok(_) => Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Err(SpawnError::NotFound),
                Err(err) => Err(SpawnError::Other(err.to_string())),
            }
        };
        let ctx = StartContext {
            is_linux: cfg!(target_os = "linux"),
            home: &home,
            steam_path: config.steam_path.as_deref(),
            cached_slssteam: config.cached_slssteam.as_deref(),
            cached_library_inject: config.cached_library_inject.as_deref(),
            scan_broken: &scan_broken,
            env: &env_pairs,
            spawn: &spawn,
            print_fn: log,
            log,
        };
        start_steam(&ctx).as_str().to_string()
    }

    fn run_batch(
        &self,
        config: &BatchCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<BatchReport, String> {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let mut succeeded = Vec::new();
        let mut failed = Vec::new();
        for (index, file) in config.files.iter().enumerate() {
            let total = config.files.len();
            let name = file
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("?")
                .to_string();
            log(&format!("[{}/{}] Processing: {name}", index + 1, total));
            if !file.exists() {
                log(&format!("File not found: {}", file.display()));
                failed.push((file.display().to_string(), "File not found".to_string()));
                continue;
            }
            if config.dry_run {
                log(&format!("Would process: {}", file.display()));
                succeeded.push(file.display().to_string());
                continue;
            }
            let options = AddGameOptions {
                steam_path: config.steam_path.clone(),
                app_id: None,
                data_dir: config.data_dir.clone(),
                library_path: config.library.clone(),
                lua_source: AddGameLuaSource::Local(file.clone()),
                game_name: None,
                build_id: None,
                manifest_overrides: BTreeMap::new(),
                decrypt_manifests: config.decrypt_manifests,
                pin_manifests: config.pin_manifests,
                write_acf: config.write_acf,
                use_hubcap: false,
                hubcap_key: None,
                manifesthub_key: None,
                now_secs: now_seconds().max(0.0) as u64,
            };
            let ctx = AddGameContext { http: &http, log };
            match add_game_with(&options, &ctx) {
                Ok(report) => {
                    log(&format!(
                        "Successfully processed: {name} (app {})",
                        report.app_id
                    ));
                    succeeded.push(file.display().to_string());
                }
                Err(err) => {
                    log(&format!("Error processing {name}: {err}"));
                    failed.push((file.display().to_string(), err.to_string()));
                }
            }
        }
        log(&format!(
            "Batch complete: {} succeeded, {} failed",
            succeeded.len(),
            failed.len()
        ));
        Ok(BatchReport {
            total: config.files.len(),
            dry_run: config.dry_run,
            succeeded,
            failed,
        })
    }

    fn run_older_version(
        &self,
        config: &OlderVersionCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<OlderVersionReport, String> {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let app_id = config.app_id.trim();
        let build_id = config.build_id.trim();
        if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(format!("Invalid App ID: '{}'", config.app_id));
        }
        if build_id.is_empty() || !build_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(format!("Invalid Build ID: '{}'", config.build_id));
        }
        let game_name = config.game_name.clone().unwrap_or_else(|| {
            app_id
                .parse::<i64>()
                .ok()
                .and_then(|id| get_app_name_from_store(&http, id))
                .unwrap_or_else(|| format!("App {app_id}"))
        });
        let cm_credentials = if config.use_cm && config.download_content {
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
            if !config.use_cm {
                log("[older-version] Steam CM disabled (--no-cm)");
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
        let data_dir = &config.data_dir;
        let steam_path = &config.steam_path;
        let fetch_lua = |app: &str, dest: &Path| -> Option<PathBuf> {
            let depotcache = steam_path.join("depotcache");
            let staging = data_dir.join("manifests");
            let keys_cache = data_dir.join("depotkeys_cache.json");
            let ctx = FreeluaContext {
                client: &http,
                dest,
                depotcache: Some(&depotcache),
                staging: Some(&staging),
                keys_cache_path: Some(&keys_cache),
                now_secs: now_seconds().max(0.0) as u64,
                local_keys: None,
                provider_refresh: None,
            };
            match get_freelua(&ctx, app) {
                FetchOutcome::Found(path) => Some(path),
                FetchOutcome::NotFound | FetchOutcome::Failed => None,
            }
        };
        let build_key = resolve_build_details_key(None);
        let fetch_pins = |build: &str| build_details(&http, build, &build_key);
        let download_enabled = config.download_content;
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
                depots.push(sff_core::download_plan::DownloadDepotPlan {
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
        let ctx = OlderVersionContext {
            app_id: &config.app_id,
            build_id: &config.build_id,
            steam_path,
            active_library: config.library.as_deref(),
            game_name: &game_name,
            data_dir,
            fetch_lua: &fetch_lua,
            fetch_build_pins: &fetch_pins,
            manifest_overrides: None,
            http: &http,
            hubcap_key: None,
            manifesthub_key: None,
            use_hubcap: true,
            write_acf_enabled: config.write_acf && !cfg!(windows),
            register_sls: None,
            patch_sls: None,
            stop_steam: None,
            stop_steam_for_write: None,
            start_steam_after_write: None,
            download_content: &download_content,
            now_secs: now_seconds().max(0.0) as u64,
            log,
        };
        download_older_version_auto(&ctx)
    }

    fn drive_list(&self, data_dir: &Path, log: &dyn Fn(&str)) -> Result<serde_json::Value, String> {
        let (http, _client, token) = drive_context(data_dir)?;
        log("[drive] Listing backup locations");
        let drive = HttpDriveClient::new(&http, token.access_token);
        Ok(list_backup_locations(&drive))
    }

    fn drive_backup(
        &self,
        data_dir: &Path,
        entry: &serde_json::Value,
        log: &dyn Fn(&str),
    ) -> Result<bool, String> {
        let (http, _client, token) = drive_context(data_dir)?;
        let drive = HttpDriveClient::new(&http, token.access_token);
        let root = get_backup_root(&drive)
            .ok_or_else(|| "Google Drive backup root folder unavailable".to_string())?;
        let now_iso = format!("{}", now_seconds() as u64);
        Ok(backup_save_location_gdrive(
            entry, &drive, &root, &now_iso, log, None,
        ))
    }

    fn drive_restore(
        &self,
        data_dir: &Path,
        entry: &serde_json::Value,
        backup_root: &Path,
        timestamp: &str,
        log: &dyn Fn(&str),
    ) -> Result<serde_json::Value, String> {
        let (http, _client, token) = drive_context(data_dir)?;
        let drive = HttpDriveClient::new(&http, token.access_token);
        let temp_root = std::env::temp_dir();
        Ok(restore_drive_entry(
            entry,
            &drive,
            &temp_root,
            backup_root,
            timestamp,
            log,
        ))
    }

    fn download_depot(
        &self,
        config: &DownloadCliConfig,
        log: &dyn Fn(&str),
        progress: &(dyn Fn(u64, u64) + Sync),
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> bool {
        self.download_depot_with_cm(config, log, progress, cancel, None, true)
    }

    fn queue_run(
        &self,
        config: &QueueRunCliConfig,
        log: &dyn Fn(&str),
    ) -> Result<QueueRunSummary, String> {
        let queue = Arc::new(DownloadQueue::new(&config.data_dir));
        let logs = Arc::new(Mutex::new(Vec::new()));
        let plans_dir = config.plans_dir.clone();
        let output_root = config.output_root.clone();
        let use_cm = config.use_cm;
        let shared_cm = if use_cm {
            match SteamCmClient::connect(Duration::from_secs(20)) {
                Ok(client) => {
                    log("[queue] Steam CM connected for queue workers");
                    Some(client)
                }
                Err(err) => {
                    log(&format!(
                        "[queue] Steam CM unavailable ({err}); continuing without CM credentials"
                    ));
                    None
                }
            }
        } else {
            log("[queue] Steam CM disabled (--no-cm)");
            None
        };
        let shared_for_job = shared_cm.clone();
        let logs_for_job = Arc::clone(&logs);
        let job = move |app_id: &str,
                        _source: &str,
                        progress: &(dyn Fn(u64, u64) + Sync),
                        cancel: &(dyn Fn() -> bool + Sync)|
              -> Result<(), String> {
            let path = plan_path(&plans_dir, app_id);
            let plan = DownloadPlan::load(&path)?;
            let output = resolve_output(&output_root, app_id, &plan);
            let queued_app_id = app_id
                .parse::<u64>()
                .map_err(|_| format!("invalid queued app id: {app_id}"))?;
            for depot in &plan.depots {
                let depot_config = DownloadCliConfig {
                    app_id: depot.app_id.unwrap_or(queued_app_id),
                    depot_id: depot.depot_id,
                    manifest_gid: depot.manifest_gid,
                    depot_key_hex: depot.depot_key_hex.trim().to_string(),
                    output_dir: output.clone(),
                    manifest_path: depot.manifest_path.clone(),
                    os_filter: depot.os_filter.clone(),
                    include_dirs: depot.include_dirs.clone(),
                    max_workers: depot.max_workers,
                    max_hosts: depot.max_hosts,
                    throttle_rate: depot.throttle_rate,
                    cell_id: depot.cell_id,
                    max_servers: depot.max_servers,
                    use_cm,
                };
                let sink = Arc::clone(&logs_for_job);
                let depot_log = move |line: &str| {
                    sink.lock()
                        .unwrap_or_else(|err| err.into_inner())
                        .push(line.to_string());
                };
                if !self.download_depot_with_cm(
                    &depot_config,
                    &depot_log,
                    progress,
                    cancel,
                    shared_for_job.as_ref(),
                    false,
                ) {
                    return Err(format!("depot {} failed", depot.depot_id));
                }
            }
            Ok(())
        };
        let pool_logs = Arc::clone(&logs);
        let now = || now_seconds();
        let sleep = |seconds: u32| {
            std::thread::sleep(Duration::from_secs(u64::from(seconds)));
        };
        let pool_log = |line: &str| {
            pool_logs
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .push(line.to_string());
        };
        let progress_logs = Arc::clone(&logs);
        let on_progress = move |app_id: &str, current: u64, total: u64, pct: u32| {
            if pct >= 100 || pct.is_multiple_of(10) {
                progress_logs
                    .lock()
                    .unwrap_or_else(|err| err.into_inner())
                    .push(format!("[queue] {app_id} {pct}% ({current}/{total})"));
            }
        };
        let pool_config = QueuePoolConfig {
            concurrency: config.concurrency,
            max_retries: config.max_retries,
            now: &now,
            sleep: &sleep,
            log: &pool_log,
            on_progress: &on_progress,
        };
        let result = run_queue_pool(queue, &job, &pool_config).map_err(|err| err.to_string());
        let logged = logs.lock().unwrap_or_else(|err| err.into_inner()).clone();
        for line in logged {
            log(&line);
        }
        result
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
    let system = sff_core::online_fix::which("dotnet");
    let probe = |path: &Path| -> bool {
        let request = sff_core::process_runner::ProcessRequest::new(path.display().to_string())
            .arg("--list-runtimes")
            .timeout(Duration::from_secs(10));
        sff_core::process_runner::run_process(&request)
            .ok()
            .is_some_and(|output| sff_core::linux_tools::probe_has_dotnet9(&output.stdout))
    };
    sff_core::linux_tools::find_dotnet_with(&user, system.as_deref(), &probe)
}

/// Runs one command with injected writers and the production runtime.
pub fn run(args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    run_with(args, stdout, stderr, &DefaultRuntime)
}

/// Runs one command with injected writers and runtime boundary.
pub fn run_with(
    args: &[String],
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
    runtime: &dyn CliRuntime,
) -> i32 {
    let command = match parse_args(args) {
        Ok(command) => command,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}\n\n{USAGE}");
            return 2;
        }
    };
    match execute(&command, stdout, runtime) {
        Ok(()) => 0,
        Err(err) => {
            let _ = writeln!(stderr, "error: {err}");
            1
        }
    }
}

fn execute(
    command: &Command,
    stdout: &mut dyn Write,
    runtime: &dyn CliRuntime,
) -> Result<(), String> {
    match command {
        Command::Help => {
            writeln!(stdout, "{USAGE}").map_err(|err| err.to_string())?;
        }
        Command::CoversStats { data_dir } => {
            let cache_dir = cache_dir_for_base(data_dir);
            let cache = ImageCache::new(&cache_dir, MAX_CACHE_SIZE);
            let summary = serde_json::json!({
                "size": cache.size(),
                "disk_usage": cache.disk_usage(),
                "cache_dir": cache_dir,
            });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::CoversClear { data_dir } => {
            let cache_dir = cache_dir_for_base(data_dir);
            let mut cache = ImageCache::new(&cache_dir, MAX_CACHE_SIZE);
            cache.clear();
            let summary = serde_json::json!({
                "size": cache.size(),
                "disk_usage": cache.disk_usage(),
                "cache_dir": cache_dir,
            });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::CoversFetch {
            app_ids,
            data_dir,
            force,
        } => {
            let http = ReqwestClient::new()
                .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
            let cache_dir = cache_dir_for_base(data_dir);
            let mut cache = ImageCache::new(&cache_dir, MAX_CACHE_SIZE);
            let now = now_seconds();
            let mut results = Vec::new();
            for app_id in app_ids {
                let path = cache.download(&http, app_id, *force, now);
                results.push(serde_json::json!({
                    "app_id": app_id,
                    "path": path.map(|value| value.display().to_string()),
                }));
            }
            let summary = serde_json::json!({
                "size": cache.size(),
                "results": results,
            });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::AnalyticsDashboard { data_dir } => {
            let tracker = AnalyticsTracker::new(&data_dir.join("analytics.json"));
            writeln!(stdout, "{}", tracker.dashboard_text()).map_err(|err| err.to_string())?;
        }
        Command::AnalyticsExport { output, data_dir } => {
            let tracker = AnalyticsTracker::new(&data_dir.join("analytics.json"));
            if !tracker.export_to_json(output) {
                return Err(format!(
                    "failed to export analytics to {}",
                    output.display()
                ));
            }
            writeln!(stdout, "Analytics exported to: {}", output.display())
                .map_err(|err| err.to_string())?;
        }
        Command::ExportIds {
            steam_path,
            export_path,
            sls_config,
        } => {
            let ids: Vec<i64> = match sls_config {
                Some(config) => sls_get_local_ids(config),
                None => luma_get_local_ids(steam_path).into_iter().collect(),
            };
            if let Some(parent) = export_path.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
            let mut text = String::new();
            for id in &ids {
                text.push_str(&id.to_string());
                text.push('\n');
            }
            std::fs::write(export_path, text).map_err(|err| err.to_string())?;
            writeln!(
                stdout,
                "Exported {} IDs to: {}",
                ids.len(),
                export_path.display()
            )
            .map_err(|err| err.to_string())?;
        }
        Command::Version => {
            writeln!(stdout, "SteaMidra {VERSION}").map_err(|err| err.to_string())?;
        }
        Command::SteamPath => {
            let path = detect_steam_path().ok_or_else(|| "Steam path not found".to_string())?;
            writeln!(stdout, "{}", path.display()).map_err(|err| err.to_string())?;
        }
        Command::SteamUpdatesStatus(path) => {
            writeln!(stdout, "{}", get_state(path)).map_err(|err| err.to_string())?;
        }
        Command::SteamUpdatesBlock(path) => {
            block_updates(path).map_err(|err| err.to_string())?;
            writeln!(stdout, "blocked").map_err(|err| err.to_string())?;
        }
        Command::SteamUpdatesUnblock(path) => {
            unblock_updates(path).map_err(|err| err.to_string())?;
            writeln!(stdout, "unblocked").map_err(|err| err.to_string())?;
        }
        Command::CloudListGames {
            steam_path,
            steam32_id,
        } => {
            let games = list_steam_games(steam_path, steam32_id, &|_| None, &|_| None, &|_| None);
            for (app_id, name) in games {
                writeln!(stdout, "{app_id}\t{name}").map_err(|err| err.to_string())?;
            }
        }
        Command::CloudListBackups { backup_root } => {
            let listing = scan_backup_root_local(backup_root);
            let text = serde_json::to_string_pretty(&listing).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::CloudBackupSteam {
            steam_path,
            steam32_id,
            app_id,
            game_name,
            backup_root,
        } => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = backup_steam_save(
                steam_path,
                steam32_id,
                *app_id,
                game_name,
                backup_root,
                &|_| Vec::new(),
                &log,
            );
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            if result.is_none() {
                return Err("steam save backup failed".to_string());
            }
        }
        Command::CloudRestoreSteam {
            backup_folder,
            steam_path,
            steam32_id,
            app_id,
            backup_dir,
            timestamp,
        } => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let ok = restore_steam_save(
                backup_folder,
                steam_path,
                steam32_id,
                *app_id,
                backup_dir,
                timestamp,
                &log,
            );
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            if !ok {
                return Err("steam save restore failed".to_string());
            }
        }
        Command::CloudScanRclone {
            rclone_exe,
            remote_dest,
            local_tmp,
        } => {
            let argv = rclone_scan_command(rclone_exe, remote_dest, local_tmp);
            let (code, stderr) = runtime.run_rclone(&argv);
            if code != 0 {
                let detail = stderr.trim();
                let message = if detail.is_empty() {
                    format!("rclone scan failed with exit code {code}")
                } else {
                    format!("rclone scan failed: {detail}")
                };
                return Err(message);
            }
            let listing = scan_backup_root_rclone_dir(local_tmp, remote_dest);
            let text = serde_json::to_string_pretty(&listing).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::CloudBackupRclone {
            entry_json,
            rclone_exe,
            remote_dest,
            timestamp,
        } => {
            let text = std::fs::read_to_string(entry_json).map_err(|err| err.to_string())?;
            let entry: serde_json::Value =
                serde_json::from_str(&text).map_err(|err| err.to_string())?;
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let run = |argv: &[String]| runtime.run_rclone(argv);
            let ok =
                backup_save_location_rclone(&entry, rclone_exe, remote_dest, timestamp, &run, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            if !ok {
                return Err("rclone backup failed".to_string());
            }
        }
        Command::CloudRestoreEntry {
            entry_json,
            backup_root,
            timestamp,
        } => {
            let text = std::fs::read_to_string(entry_json).map_err(|err| err.to_string())?;
            let entry: serde_json::Value =
                serde_json::from_str(&text).map_err(|err| err.to_string())?;
            let timestamp = if timestamp.is_empty() {
                format!("restore_{}", now_seconds().max(0.0) as u64)
            } else {
                timestamp.clone()
            };
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = restore_save_entry(&entry, backup_root, &timestamp, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let text = serde_json::to_string(&result).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
            if result.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
                return Err(result
                    .get("message")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("restore failed")
                    .to_string());
            }
        }
        Command::CloudRestoreRclone {
            entry_json,
            rclone_exe,
            local_tmp,
            backup_root,
            timestamp,
        } => {
            let text = std::fs::read_to_string(entry_json).map_err(|err| err.to_string())?;
            let entry: serde_json::Value =
                serde_json::from_str(&text).map_err(|err| err.to_string())?;
            let rclone_path = entry
                .get("rclone_path")
                .and_then(serde_json::Value::as_str)
                .filter(|value| !value.is_empty())
                .or_else(|| {
                    entry
                        .get("folder_path")
                        .and_then(serde_json::Value::as_str)
                        .filter(|value| !value.is_empty())
                })
                .ok_or_else(|| "entry has no rclone_path or folder_path".to_string())?;
            let command = rclone_restore_download_command(rclone_exe, rclone_path, local_tmp);
            let (code, stderr) = runtime.run_rclone(&command);
            if code != 0 {
                return Err(format!("rclone restore failed ({code}): {stderr}"));
            }
            let mut local_entry = entry;
            if let Some(object) = local_entry.as_object_mut() {
                object.insert(
                    "folder_path".to_string(),
                    serde_json::Value::String(local_tmp.display().to_string()),
                );
            }
            let timestamp = if timestamp.is_empty() {
                format!("restore_{}", now_seconds().max(0.0) as u64)
            } else {
                timestamp.clone()
            };
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = restore_save_entry(&local_entry, backup_root, &timestamp, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let text = serde_json::to_string(&result).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
            if result.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
                return Err(result
                    .get("message")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("restore failed")
                    .to_string());
            }
        }
        Command::CloudListDrive { data_dir } => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = runtime.drive_list(data_dir, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let listing = result?;
            writeln!(stdout, "{listing}").map_err(|err| err.to_string())?;
        }
        Command::CloudBackupDrive {
            entry_json,
            data_dir,
        } => {
            let entry: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(entry_json).map_err(|err| err.to_string())?,
            )
            .map_err(|err| format!("invalid entry json: {err}"))?;
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = runtime.drive_backup(data_dir, &entry, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let ok = result?;
            if !ok {
                return Err("drive backup failed".to_string());
            }
            writeln!(stdout, "{{\"ok\":true}}").map_err(|err| err.to_string())?;
        }
        Command::CloudRestoreDrive {
            entry_json,
            data_dir,
            backup_root,
            timestamp,
        } => {
            let entry: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(entry_json).map_err(|err| err.to_string())?,
            )
            .map_err(|err| format!("invalid entry json: {err}"))?;
            let timestamp = if timestamp.is_empty() {
                format!("restore_{}", now_seconds() as u64)
            } else {
                timestamp.clone()
            };
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = runtime.drive_restore(data_dir, &entry, backup_root, &timestamp, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let value = result?;
            writeln!(stdout, "{value}").map_err(|err| err.to_string())?;
            if value.get("ok").and_then(serde_json::Value::as_bool) != Some(true) {
                let message = value
                    .get("message")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("drive restore failed");
                return Err(message.to_string());
            }
        }
        Command::CloudAuthorizeDrive { data_dir } => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let ok = runtime.authorize_drive(data_dir, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            if !ok {
                return Err("google drive authorization failed".to_string());
            }
        }
        Command::AddGame(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let report = runtime.run_add_game(config, &log)?;
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let manifest_count = report.manifest_ids.len();
            let manifest_paths: Vec<String> = report
                .manifest_paths
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect();
            let acf_path = report
                .acf_path
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned());
            let plan_path = report
                .plan_path
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned());
            let summary = serde_json::json!({
                "app_id": report.app_id,
                "game_name": report.game_name,
                "lua_installed": report.lua_installed,
                "manifests": manifest_count,
                "manifest_paths": manifest_paths,
                "missing_depots": report.missing_depots,
                "pins_written": report.pins_written,
                "keys_added": report.keys_added,
                "acf_path": acf_path,
                "plan_path": plan_path,
                "library_added": report.library_added,
            });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::RemoveGame(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let report = runtime.run_remove_game(config, &log)?;
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let summary = serde_json::json!({
                "app_id": report.app_id,
                "lua_removed": report.lua_removed,
                "acf_removed": report.acf_path.is_some(),
                "manifests_deleted": report.manifests_deleted,
                "keys_removed": report.keys_removed,
            });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::Steamauto(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = runtime.run_steamauto(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let code = result?;
            let summary = serde_json::json!({ "exit_code": code });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
            if code != 0 {
                return Err(format!("SteamAutoCrack exited with code {code}"));
            }
        }
        Command::OnlineFix(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let ok = runtime.run_online_fix(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            if !ok {
                return Err("online fix failed".to_string());
            }
        }
        Command::Unpack(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let count = runtime.run_unpack(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let summary = serde_json::json!({
                "count": count,
                "mode": if config.restore { "restore" } else { "unpack" },
            });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::CrackFix(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let (ok, message) = runtime.run_crack_fix(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let summary = serde_json::json!({ "ok": ok, "message": message });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
            if !ok {
                return Err(message);
            }
        }
        Command::ManifestPreserve {
            steam_root,
            staging_dir,
            interval_secs,
            iterations,
            disabled,
        } => {
            let directories = existing_watcher_dirs(steam_root);
            if directories.is_empty() {
                return Err(format!(
                    "no depotcache folder found under {}",
                    steam_root.display()
                ));
            }
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            for directory in &directories {
                log(&format!(
                    "[preserve] Watching {} (staging: {})",
                    directory.display(),
                    staging_dir.display()
                ));
            }
            let enabled = !*disabled;
            let mut seen: std::collections::BTreeMap<PathBuf, std::collections::BTreeSet<String>> =
                directories
                    .iter()
                    .map(|directory| (directory.clone(), std::collections::BTreeSet::new()))
                    .collect();
            for directory in &directories {
                if let Some(entry) = seen.get_mut(directory) {
                    polling_restore_pass(directory, entry, staging_dir, enabled, &log);
                }
            }
            let mut total_restored = 0usize;
            let mut done = 0u64;
            while *iterations == 0 || done < *iterations {
                if *interval_secs > 0 {
                    std::thread::sleep(Duration::from_secs(*interval_secs));
                }
                for directory in &directories {
                    if let Some(entry) = seen.get_mut(directory) {
                        total_restored +=
                            polling_restore_pass(directory, entry, staging_dir, enabled, &log);
                    }
                }
                done += 1;
            }
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let summary = serde_json::json!({
                "iterations": done,
                "restored": total_restored,
                "directories": directories.len(),
                "enabled": enabled,
            });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::UpdateCheck => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = runtime.check_update(&log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let (available, release) = result?;
            let latest = release
                .as_ref()
                .and_then(|value| value.get("tag_name"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string();
            let url = release
                .as_ref()
                .and_then(|value| value.get("html_url"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string();
            let summary = serde_json::json!({
                "current": VERSION,
                "available": available,
                "latest": latest,
                "url": url,
            });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::UpdateNotes { version } => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = runtime.release_notes(version, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            writeln!(stdout, "{}", result?).map_err(|err| err.to_string())?;
        }
        Command::ManifestCheck { tracking_dir } => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = runtime.manifest_check(tracking_dir, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let checks = result?;
            let rows: Vec<serde_json::Value> = checks
                .iter()
                .map(|check| {
                    let status = match check.status {
                        UpdateStatus::UpToDate => "up_to_date",
                        UpdateStatus::UpdateAvailable => "update_available",
                        UpdateStatus::CannotDetermine => "cannot_determine",
                    };
                    serde_json::json!({
                        "app_id": check.app_id,
                        "status": status,
                        "detail": check.detail,
                    })
                })
                .collect();
            let text = serde_json::to_string(&rows).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::DlcCheck(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = runtime.run_dlc_check(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let dlcs = result?;
            let rows: Vec<serde_json::Value> = dlcs
                .iter()
                .map(|dlc| {
                    let kind = match dlc.kind {
                        DlcType::Depot => "depot",
                        DlcType::NotDepot => "not_depot",
                        DlcType::Unreleased => "unreleased",
                    };
                    serde_json::json!({
                        "id": dlc.id,
                        "name": dlc.name,
                        "release_state": dlc.release_state,
                        "kind": kind,
                        "in_applist": dlc.in_applist,
                    })
                })
                .collect();
            let text = serde_json::to_string(&rows).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::LinuxSetup(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = runtime.linux_setup(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let summary = result?;
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::LinuxSteamKill => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let killed = runtime.linux_steam_kill(&log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let summary = serde_json::json!({"killed": killed});
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::LinuxSteamStatus => {
            let running = runtime.linux_steam_status();
            let summary = serde_json::json!({"running": running});
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::LinuxSteamStart(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let status = runtime.linux_steam_start(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let summary = serde_json::json!({"status": status});
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
            if status == StartStatus::Failed.as_str() {
                return Err("failed to start Steam".to_string());
            }
        }
        Command::Batch(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = runtime.run_batch(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let report = result?;
            let summary = serde_json::json!({
                "total": report.total,
                "dry_run": report.dry_run,
                "succeeded": report.succeeded,
                "failed": report.failed.iter().map(|(path, error)| {
                    serde_json::json!({"path": path, "error": error})
                }).collect::<Vec<_>>(),
            });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::OlderVersion(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = runtime.run_older_version(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let report = result?;
            let summary = serde_json::json!({
                "ok": true,
                "app_id": report.app_id,
                "build_id": report.build_id,
                "game_name": report.game_name,
                "status": report.status,
                "pinned": report.pinned,
                "removed": report.removed,
                "manifest_count": report.manifest_count,
                "acf_applied": report.acf_applied,
                "content_ok": report.content_ok,
            });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::LinuxAchievements(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let ok = runtime.run_linux_achievements(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            if !ok {
                return Err("achievement generation failed".to_string());
            }
            writeln!(stdout, "{{\"ok\":true}}").map_err(|err| err.to_string())?;
        }
        Command::LinuxShortcut(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let ok = runtime.run_shortcut(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            if !ok {
                return Err("shortcut creation failed".to_string());
            }
            writeln!(stdout, "{{\"ok\":true}}").map_err(|err| err.to_string())?;
        }
        Command::GenEmu(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let result = runtime.run_gen_emu(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            result?;
            writeln!(stdout, "{{\"ok\":true}}").map_err(|err| err.to_string())?;
        }
        Command::DlcStatus { game_dir } => {
            let platform = detect_platform(game_dir);
            let architecture = detect_steam_architecture(game_dir, "_o");
            let status = serde_json::json!({
                "platform": platform.as_str(),
                "architecture": architecture,
                "cream_installed": creamapi_is_installed(game_dir),
                "smoke_installed": smokeapi_is_installed(game_dir),
                "uplay_r1_installed": uplay_is_installed(UplayVariant::R1, game_dir),
                "uplay_r2_installed": uplay_is_installed(UplayVariant::R2, game_dir),
            });
            let text = serde_json::to_string_pretty(&status).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::DlcInstallCream {
            game_dir,
            app_id,
            dlc_ids,
            dll32,
            dll64,
        } => {
            let provider = |arch: &str| match arch {
                "32" => dll32.clone(),
                "64" => dll64.clone(),
                _ => None,
            };
            creamapi_install(game_dir, dlc_ids, *app_id, &provider)?;
            let summary = serde_json::json!({"ok": true, "unlocker": "creamapi"});
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::DlcUninstallCream { game_dir } => {
            creamapi_uninstall(game_dir)?;
            let summary = serde_json::json!({"ok": true, "unlocker": "creamapi"});
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::DlcInstallSmoke {
            game_dir,
            app_id,
            dlc_ids,
            smoke_dir,
        } => {
            smokeapi_install(game_dir, dlc_ids, *app_id, smoke_dir.as_deref())?;
            let summary = serde_json::json!({"ok": true, "unlocker": "smokeapi"});
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::DlcUninstallSmoke { game_dir } => {
            smokeapi_uninstall(game_dir)?;
            let summary = serde_json::json!({"ok": true, "unlocker": "smokeapi"});
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::DlcInstallUplay {
            variant,
            game_dir,
            unlocker_dir,
        } => {
            uplay_install(*variant, game_dir, unlocker_dir.as_deref())?;
            let summary = serde_json::json!({"ok": true, "unlocker": variant.config_filename()});
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::DlcUninstallUplay { variant, game_dir } => {
            uplay_uninstall(*variant, game_dir)?;
            let summary = serde_json::json!({"ok": true, "unlocker": variant.config_filename()});
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::LuaParse { path } => {
            let text = std::fs::read_to_string(path).map_err(|err| err.to_string())?;
            let parsed = parse_lua_contents(&text, Some(path))
                .ok_or_else(|| format!("not a valid Lua file: {}", path.display()))?;
            let depots: Vec<serde_json::Value> = parsed
                .depots
                .iter()
                .map(|pair| {
                    serde_json::json!({
                        "depot_id": pair.depot_id,
                        "key": pair.key,
                    })
                })
                .collect();
            let summary = serde_json::json!({
                "app_id": parsed.app_id,
                "depots": depots,
                "manifest_overrides": parsed.manifest_overrides,
                "token_overrides": parsed.token_overrides,
            });
            let text = serde_json::to_string_pretty(&summary).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::LuaPin { path, pins } => {
            let updated = write_manifest_pins_to_lua(path, pins);
            let summary = serde_json::json!({ "updated": updated });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::LuaRemoveDepots { path, depots } => {
            let removed = remove_depots_from_lua(path, depots);
            let summary = serde_json::json!({ "removed": removed });
            writeln!(stdout, "{summary}").map_err(|err| err.to_string())?;
        }
        Command::PinsList {
            steam_path,
            data_dir,
        } => {
            let mut metadata = StoreMetadata::new();
            metadata.load_cached(data_dir, None);
            let name_lookup = |app_id: &str| metadata.app_name(app_id);
            let games = discover_games(Some(steam_path), &name_lookup);
            let text = serde_json::to_string_pretty(&games_to_json(&games))
                .map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::PinsSet {
            steam_path,
            app_id,
            allow_update,
            data_dir,
        } => {
            let mut metadata = StoreMetadata::new();
            metadata.load_cached(data_dir, None);
            let name_lookup = |id: &str| metadata.app_name(id);
            let global_writer = |path: Option<&Path>, depots: &[String]| -> bool {
                let Some(steam) = path else {
                    return false;
                };
                let ids: Vec<i64> = depots
                    .iter()
                    .filter_map(|depot| depot.parse::<i64>().ok())
                    .collect();
                install_with_exclusions(steam, &ids)
            };
            let result = set_game_allow_update(
                Some(steam_path),
                app_id,
                *allow_update,
                &global_writer,
                &name_lookup,
            );
            let summary = serde_json::json!({
                "ok": result.ok,
                "error": result.error,
                "target_app_id": result.target_app_id,
                "target_found": result.target_found,
                "target_allow_update": result.target_allow_update,
                "changed_games": result.selection.changed_games,
                "changed_lines": result.selection.changed_lines,
                "global_override": result.selection.global_override,
                "games": games_to_json(&result.games),
            });
            let text = serde_json::to_string(&summary).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
            if !result.ok {
                return Err(result
                    .error
                    .unwrap_or_else(|| "failed to update pins".to_string()));
            }
        }
        Command::FixGame(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let ok = runtime.run_fix_game(config, &log);
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            if !ok {
                return Err("fix game failed".to_string());
            }
        }
        Command::DownloadDepot(config) => {
            let logs = std::sync::Mutex::new(Vec::new());
            let log = |line: &str| {
                logs.lock()
                    .unwrap_or_else(|err| err.into_inner())
                    .push(line.to_string());
            };
            let tracker =
                std::sync::Mutex::new(ProgressTracker::new(0, "Downloading depot", "bytes", true));
            let last_bucket = std::sync::atomic::AtomicU64::new(u64::MAX);
            let progress = |current: u64, total: u64| {
                let mut guard = tracker.lock().unwrap_or_else(|err| err.into_inner());
                if total > guard.total() {
                    *guard = ProgressTracker::new(total, "Downloading depot", "bytes", true);
                }
                let previous = guard.current();
                if current >= previous {
                    guard.update(current - previous);
                }
                let bucket = current
                    .saturating_mul(10)
                    .checked_div(total.max(1))
                    .unwrap_or(10)
                    .min(10);
                let last = last_bucket.swap(bucket, std::sync::atomic::Ordering::Relaxed);
                let should_emit = current >= total || last == u64::MAX || bucket != last;
                if should_emit {
                    logs.lock()
                        .unwrap_or_else(|err| err.into_inner())
                        .push(format!("[progress] {current}/{total}"));
                }
            };
            let no_cancel = || false;
            let ok = runtime.download_depot(config, &log, &progress, &no_cancel);
            let mut guard = logs.lock().unwrap_or_else(|err| err.into_inner());
            if ok {
                let tracker = tracker.lock().unwrap_or_else(|err| err.into_inner());
                if tracker.total() > 0 {
                    guard.push(tracker.close());
                }
            }
            for line in guard.iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            drop(guard);
            if !ok {
                return Err("download failed".to_string());
            }
        }
        Command::QueueRun(config) => {
            let logs = std::cell::RefCell::new(Vec::new());
            let log = |line: &str| logs.borrow_mut().push(line.to_string());
            let summary = runtime.queue_run(config, &log)?;
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let text = serde_json::json!({
                "started": summary.started,
                "completed": summary.completed,
                "failed": summary.failed,
                "cancelled": summary.cancelled,
                "paused": summary.paused,
            });
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
            if summary.failed > 0 {
                return Err(format!("{} queue item(s) failed", summary.failed));
            }
        }
        Command::QueueList(data_dir) => {
            let queue = DownloadQueue::new(data_dir);
            let items: Vec<serde_json::Value> =
                queue.load().into_iter().map(queue_item_json).collect();
            let listing = serde_json::json!({
                "items": items,
                "paused": queue.queue_paused(),
            });
            let text = serde_json::to_string_pretty(&listing).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::QueueEnqueue {
            data_dir,
            app_id,
            name,
            source,
        } => {
            let queue = DownloadQueue::new(data_dir);
            let item = queue
                .enqueue(app_id, name, source, now_seconds())
                .map_err(|err| err.to_string())?
                .ok_or_else(|| "invalid app id".to_string())?;
            writeln!(stdout, "{}", item.id).map_err(|err| err.to_string())?;
        }
        Command::QueuePause(data_dir) => {
            DownloadQueue::new(data_dir)
                .set_queue_paused(true)
                .map_err(|err| err.to_string())?;
            writeln!(stdout, "paused").map_err(|err| err.to_string())?;
        }
        Command::QueueResume(data_dir) => {
            DownloadQueue::new(data_dir)
                .set_queue_paused(false)
                .map_err(|err| err.to_string())?;
            writeln!(stdout, "resumed").map_err(|err| err.to_string())?;
        }
        Command::QueueCancel { data_dir, item_id } => {
            let queue = DownloadQueue::new(data_dir);
            match queue.cancel_item(item_id).map_err(|err| err.to_string())? {
                Some(_) => writeln!(stdout, "cancelled").map_err(|err| err.to_string())?,
                None => return Err(format!("queue item not found: {item_id}")),
            }
        }
        Command::QueueRetry { data_dir, item_id } => {
            let queue = DownloadQueue::new(data_dir);
            if !queue.retry_item(item_id).map_err(|err| err.to_string())? {
                return Err(format!("queue item not found or not retryable: {item_id}"));
            }
            writeln!(stdout, "requeued").map_err(|err| err.to_string())?;
        }
        Command::QueueClear(data_dir) => {
            DownloadQueue::new(data_dir)
                .clear_finished()
                .map_err(|err| err.to_string())?;
            writeln!(stdout, "cleared").map_err(|err| err.to_string())?;
        }
        Command::QueueRequeue(data_dir) => {
            DownloadQueue::new(data_dir)
                .requeue_interrupted()
                .map_err(|err| err.to_string())?;
            writeln!(stdout, "requeued").map_err(|err| err.to_string())?;
        }
        Command::SettingsList { data_dir } => {
            let store = settings_store(data_dir);
            let all = store.load_all().map_err(|err| err.to_string())?;
            let text = serde_json::to_string_pretty(&settings_to_json(&all))
                .map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::SettingsGet {
            data_dir,
            key,
            hidden,
        } => {
            let store = settings_store(data_dir);
            let hidden = *hidden || setting_is_secret(key);
            let value = if hidden {
                match store.get_hidden(key).map_err(|err| err.to_string())? {
                    Some(secret) => serde_json::Value::String(secret),
                    None => return Err(format!("setting not found: {key}")),
                }
            } else {
                match store.get(key).map_err(|err| err.to_string())? {
                    Some(value) => value_to_json(&value)
                        .unwrap_or_else(|| serde_json::Value::String("<hidden>".to_string())),
                    None => return Err(format!("setting not found: {key}")),
                }
            };
            let text = serde_json::to_string(&value).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::SettingsSet {
            data_dir,
            key,
            value,
            hidden,
        } => {
            let store = settings_store(data_dir);
            let hidden = *hidden || setting_is_secret(key);
            let mut object = serde_json::Map::new();
            if hidden {
                store
                    .set_hidden(key, value)
                    .map_err(|err| err.to_string())?;
                object.insert(
                    key.clone(),
                    serde_json::Value::String("<hidden>".to_string()),
                );
            } else {
                let json_value = match value.as_str() {
                    "true" => serde_json::Value::Bool(true),
                    "false" => serde_json::Value::Bool(false),
                    _ => serde_json::Value::String(value.clone()),
                };
                let stored = json_to_value(&json_value)
                    .ok_or_else(|| format!("unsupported setting value: {value}"))?;
                store.set(key, stored).map_err(|err| err.to_string())?;
                object.insert(key.clone(), json_value);
            }
            let text = serde_json::to_string(&serde_json::Value::Object(object))
                .map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::SettingsClear { data_dir, key } => {
            let store = settings_store(data_dir);
            if !store.clear(key).map_err(|err| err.to_string())? {
                return Err(format!("setting not found: {key}"));
            }
            writeln!(stdout, "{{\"cleared\":true}}").map_err(|err| err.to_string())?;
        }
        Command::SettingsExport {
            data_dir,
            export_path,
            include_sensitive,
        } => {
            let store = settings_store(data_dir);
            let report = store
                .export_settings(export_path, *include_sensitive)
                .map_err(|err| err.to_string())?;
            let text = serde_json::json!({
                "exported": report.exported,
                "warnings": report.warnings,
            });
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::SettingsImport {
            data_dir,
            import_path,
        } => {
            let store = settings_store(data_dir);
            let report = store
                .import_settings(import_path)
                .map_err(|err| err.to_string())?;
            let text = serde_json::json!({
                "imported": report.imported,
                "errors": report.errors,
            });
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
            if !report.errors.is_empty() {
                return Err(format!(
                    "{} setting(s) failed to import",
                    report.errors.len()
                ));
            }
        }
        Command::RecentList { data_dir } => {
            let store = open_recent(data_dir)?;
            let files = store.get_all().map_err(|err| err.to_string())?;
            let items: Vec<String> = files
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect();
            let text = serde_json::to_string(&items).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::RecentAdd { data_dir, file } => {
            let store = open_recent(data_dir)?;
            store.add(file).map_err(|err| err.to_string())?;
            writeln!(stdout, "added").map_err(|err| err.to_string())?;
        }
        Command::RecentRemove { data_dir, file } => {
            let store = open_recent(data_dir)?;
            if !store.remove(file).map_err(|err| err.to_string())? {
                return Err(format!("recent file not found: {}", file.display()));
            }
            writeln!(stdout, "removed").map_err(|err| err.to_string())?;
        }
        Command::RecentClear { data_dir } => {
            let store = open_recent(data_dir)?;
            store.clear().map_err(|err| err.to_string())?;
            writeln!(stdout, "cleared").map_err(|err| err.to_string())?;
        }
        Command::LibraryScan {
            steam_path,
            lua_backup_path,
            scan_all,
            json_out,
            text_out,
        } => {
            let applist_ids: std::collections::BTreeSet<u64> = luma_get_local_ids(steam_path)
                .into_iter()
                .filter_map(|id| u64::try_from(id).ok())
                .collect();
            let extra_libraries = if *scan_all {
                find_steam_libraries_on_disk()
            } else {
                Vec::new()
            };
            let scanner = LibraryScanner {
                steam_path: steam_path.as_path(),
                lua_backup_path: lua_backup_path.as_path(),
                extra_libraries: &extra_libraries,
            };
            let games = scanner.scan(&applist_ids, *scan_all);
            if let Some(path) = json_out.as_deref() {
                scanner
                    .export_report(&games, path, ReportFormat::Json)
                    .map_err(|err| err.to_string())?;
            }
            if let Some(path) = text_out.as_deref() {
                scanner
                    .export_report(&games, path, ReportFormat::Text)
                    .map_err(|err| err.to_string())?;
            }
            if json_out.is_none() && text_out.is_none() {
                writeln!(stdout, "{}", scanner.report_text(&games))
                    .map_err(|err| err.to_string())?;
            }
        }
        Command::AcfList { data_dir } => {
            let queue = AcfPendingQueue::new(data_dir);
            let rows: Vec<serde_json::Value> = queue.load().iter().map(acf_edit_json).collect();
            let text = serde_json::to_string_pretty(&rows).map_err(|err| err.to_string())?;
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
        Command::AcfEnqueue {
            data_dir,
            app_id,
            build_id,
            pins,
        } => {
            let queue = AcfPendingQueue::new(data_dir);
            let queued = queue
                .enqueue_acf_edit(app_id, build_id, pins, now_seconds())
                .map_err(|err| err.to_string())?;
            if !queued {
                return Err("invalid app_id or build_id".to_string());
            }
            writeln!(stdout, "{{\"queued\":true}}").map_err(|err| err.to_string())?;
        }
        Command::AcfApply {
            data_dir,
            steam_path,
        } => {
            let queue = AcfPendingQueue::new(data_dir);
            let logs = std::cell::RefCell::new(Vec::new());
            let callback = |app_id: &str, build_id: &str| {
                logs.borrow_mut().push(format!(
                    "Applied ACF edit for app {app_id} (build {build_id})"
                ));
            };
            let applied = queue
                .process_pending(steam_path, now_seconds(), Some(&callback))
                .map_err(|err| err.to_string())?;
            for line in logs.borrow().iter() {
                writeln!(stdout, "{line}").map_err(|err| err.to_string())?;
            }
            let text = serde_json::json!({ "applied": applied });
            writeln!(stdout, "{text}").map_err(|err| err.to_string())?;
        }
    }
    Ok(())
}

struct CliAppInfoProvider<'a> {
    http: &'a dyn sff_core::http::HttpClient,
    cm: Option<&'a dyn CmClient>,
    info: SteamInfoProvider,
}

fn cli_app_info_provider<'a>(
    http: &'a dyn sff_core::http::HttpClient,
    cm: Option<&'a dyn CmClient>,
) -> CliAppInfoProvider<'a> {
    let cache_path = std::env::temp_dir().join("steamidra_appinfo_cache.json");
    let cache = ApiCache::open(cache_path.clone()).unwrap_or_else(|_| ApiCache::empty(cache_path));
    CliAppInfoProvider {
        http,
        cm,
        info: SteamInfoProvider::new(std::sync::Arc::new(cache)),
    }
}

impl AppInfoProvider for CliAppInfoProvider<'_> {
    fn apps_info(&self, app_ids: &[u64]) -> std::collections::HashMap<u64, serde_json::Value> {
        let sleep = |seconds: u64| std::thread::sleep(Duration::from_secs(seconds));
        let infos = self
            .info
            .get_app_info(self.http, self.cm, app_ids, false, &sleep);
        infos.into_iter().collect()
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

fn drive_context(
    data_dir: &Path,
) -> Result<
    (
        ReqwestClient,
        sff_core::google_drive::OAuthClient,
        sff_core::google_drive::DriveToken,
    ),
    String,
> {
    let http =
        ReqwestClient::new().map_err(|err| format!("could not initialize HTTP client: {err}"))?;
    let client = resolve_client_config(data_dir, &|key| std::env::var(key).ok())
        .ok_or_else(|| "Google Drive OAuth client configuration not found".to_string())?;
    let token = ensure_access_token(&http, data_dir, &client, now_seconds())
        .map_err(|err| format!("Google Drive token unavailable: {err}"))?;
    Ok((http, client, token))
}

fn run_bash_script(
    path: &Path,
    env: &[(String, String)],
    timeout: Duration,
) -> Result<sff_core::dotnet_utils::ScriptRun, String> {
    let mut request = ProcessRequest::new("bash").arg(path.display().to_string());
    for (key, value) in env {
        request = request.env(key.clone(), value.clone());
    }
    let output = run_process(&request.timeout(timeout)).map_err(|err| err.to_string())?;
    if output.timed_out {
        return Err("script timed out".to_string());
    }
    let mut lines: Vec<String> = output.stdout.lines().map(str::to_string).collect();
    lines.extend(output.stderr.lines().map(str::to_string));
    Ok(sff_core::dotnet_utils::ScriptRun {
        lines,
        returncode: output.exit_code.unwrap_or(1),
    })
}

fn settings_store(data_dir: &Path) -> SettingsStore {
    SettingsStore::new(
        data_dir.join("settings.bin"),
        data_dir.join(".sff_encryption_key"),
    )
}

fn settings_string(store: &SettingsStore, key: &str) -> Option<String> {
    store
        .get(key)
        .ok()
        .flatten()
        .and_then(|value| value_to_json(&value))
        .and_then(|value| value.as_str().map(str::to_string))
}

fn setting_is_secret(key: &str) -> bool {
    sff_core::settings_keys::find(key).is_some_and(|def| def.secret)
}

fn open_recent(data_dir: &Path) -> Result<RecentFiles, String> {
    RecentFiles::open(data_dir.join("recent_files.json")).map_err(|err| err.to_string())
}

fn acf_edit_json(entry: &AcfEdit) -> serde_json::Value {
    serde_json::json!({
        "app_id": entry.app_id,
        "build_id": entry.build_id,
        "pins": entry.pins,
        "queued_at": entry.queued_at,
        "attempts": entry.attempts,
    })
}

fn queue_item_json(item: QueueItem) -> serde_json::Value {
    serde_json::json!({
        "id": item.id,
        "app_id": item.app_id,
        "name": item.name,
        "source": item.source,
        "state": item.state.as_str(),
        "paused": item.paused,
        "progress": item.progress,
        "error": item.error,
    })
}

fn now_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}
