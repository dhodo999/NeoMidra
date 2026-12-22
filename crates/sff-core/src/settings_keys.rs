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

//! Settings registry: storage key, UI label, secrecy and value shape.
//!
//! Port of the `SettingItem`/`Settings` enum in `sff/core/structs.py`.
//! `SettingCustomTypes.DIR`/`FILE` and the language list validate like strings,
//! matching the predecessor's import checks.

/// Value shape a setting accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKind {
    /// `true`/`false`.
    Bool,
    /// String (also covers directory, file and language-list settings).
    Str,
    /// Nested map.
    Map,
}

/// One entry of the settings registry.
#[derive(Debug, Clone, Copy)]
pub struct SettingDef {
    /// Key used inside `settings.bin` and JSON exports.
    pub key: &'static str,
    /// Display label used by the settings UI.
    pub label: &'static str,
    /// Whether the value is sensitive and stored encrypted.
    pub secret: bool,
    /// Accepted value shape.
    pub kind: SettingKind,
}

/// Every known setting, in predecessor order.
pub static SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "advanced_mode",
        label: "Advanced Mode",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "morrenus_key",
        label: "Hubcap API Key",
        secret: true,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "hubcap_disabled",
        label: "Hubcap Store Disabled",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "hubcap_key_dead",
        label: "Hubcap Key Rejected",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "ryuu_key",
        label: "Ryuu Reseller Key",
        secret: true,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "ryuu_api_key",
        label: "Ryuu API Key",
        secret: true,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "ryuu_session",
        label: "Ryuu Session Cookie",
        secret: true,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "ryuu_key_dead",
        label: "Ryuu Key Rejected",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "depotbox_key",
        label: "DepotBox API Key",
        secret: true,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "depotbox_rate_limit",
        label: "DepotBox Rate Limit (requests per minute)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "depotbox_key_dead",
        label: "DepotBox Key Rejected",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "lua_folder_migration_known",
        label: "Lua folder migration — handled file names (JSON list)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "download_queue_concurrency",
        label: "Download queue — max parallel downloads (1-10)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "steam_path",
        label: "Steam Installation Path",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "steam_user",
        label: "Steam Username",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "steam_pass",
        label: "Steam Password",
        secret: true,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "steam32_id",
        label: "Steam32 ID",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "sls_config_loc",
        label: "SLSSteam Config File Location",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "steam_web_api_key",
        label: "Steam Web API Key",
        secret: true,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "play_music",
        label: "Play Music",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "theme",
        label: "Theme",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "custom_background_image",
        label: "Custom UI Background Image",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "custom_accent_color",
        label: "Custom UI Accent Color",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "online_fix_new_system_shown",
        label: "Online-Fix New System Shown",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "parallel_downloads",
        label: "Parallel Download Workers",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "download_concurrency",
        label: "Max concurrent chunk downloads (8-64)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "depot_download_timeout",
        label: "DDMod depot timeout in minutes (0 = no limit)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "download_speed_limit_mb",
        label: "Download speed limit in MB/s (0 = no limit)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "backup_retention",
        label: "Backup Retention Count",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "enable_notifications",
        label: "Enable Desktop Notifications",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "use_parallel_downloads",
        label: "Use Parallel Downloads",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "active_unlocker_per_game",
        label: "Active DLC Unlocker Per Game",
        secret: false,
        kind: SettingKind::Map,
    },
    SettingDef {
        key: "dlc_unlocker_cache",
        label: "DLC Unlocker Cache Directory",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "use_smokeapi",
        label: "Prefer SmokeAPI over CreamAPI (Steam)",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "hide_store_images",
        label: "Hide Store Images",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "use_manifest_pins",
        label: "Use Pinned Manifest Versions from Lua",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "manifest_pins_asked",
        label: "Manifest Pin Prompt Shown (managed automatically)",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "manifesthub_api_key",
        label: "ManifestHub API Key (manifesthub2.filegear-sg.me, 24h)",
        secret: true,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "manifesthub_key_expiry",
        label: "ManifestHub Key Expiry (UTC epoch, managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "language",
        label: "Language (Requires Restart)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "manifest_update_excludes",
        label: "Manifest Update Excluded Games",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "save_watcher_interval",
        label: "Background Save Watcher Interval (minutes, 0=off)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "last_backup_provider_config",
        label: "Last Cloud Save Provider Config (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "cloud_provider",
        label: "Cloud Save Provider",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "cloud_rclone_exe",
        label: "Cloud Save rclone Executable",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "cloud_rclone_remote",
        label: "Cloud Save rclone Remote",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "cloud_local_backup_dest",
        label: "Local Cloud-Save Backup Folder",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "cloud_custom_save_paths",
        label: "Custom Save Paths Per Game (managed via Cloud Saves UI)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "close_to_tray",
        label: "Close button hides to tray (off = quit)",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "steamauto_default_mode",
        label: "SteamAutoCrack default mode (empty = ask each time)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "auto_update_check",
        label: "Check for updates on startup",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "last_skipped_version",
        label: "Last Skipped Update Version (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "bulk_import_mode",
        label: "Bulk Import Mode",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "manifest_preserve",
        label: "Preserve manifests when Steam uninstalls a game (recommended)",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "store_show_software",
        label: "Show software in Store",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "store_block_nsfw",
        label: "Block NSFW content in Store",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "live_log_max_lines",
        label: "Live Log Line Limit",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "lumacore_installed_version",
        label: "LumaCore Installed Version (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "lumacore_latest_version",
        label: "LumaCore Latest Known Version (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "lumacore_last_check",
        label: "LumaCore Last Update Check (UTC epoch, managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "show_update_prompts",
        label: "Show in-Steam 'Update available' prompts on installed games",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "global_update_check",
        label: "Check for game updates (global default)",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "update_check_interval_min",
        label: "Minutes between background update checks (default 60)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "update_check_overrides",
        label: "Per-game update check overrides (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "game_update_override",
        label: "Per-game LetUpdate override flags (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "auto_enable_updates_new_games",
        label: "Auto-enable Steam update prompts for newly added games",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "let_update_helper_disabled",
        label: "LetUpdate helper Lua removed by user (do not re-add at startup)",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "window_geometry",
        label: "Window geometry (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "use_modern_ui",
        label: "Use Modern Web UI",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "older_version_quiet",
        label: "Older-version browser quiet mode (no popup warnings)",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "linux_guide_shown",
        label: "Linux setup guide shown (managed automatically)",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "provider_contribute_keys",
        label: "Contribute clean provider keys every 3 hours",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "provider_enrich_steam_metadata",
        label: "Use Steam appinfo to fill missing provider metadata before submitting",
        secret: false,
        kind: SettingKind::Bool,
    },
    SettingDef {
        key: "provider_last_update_check",
        label: "Provider cache last update check (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "provider_last_update_attempt",
        label: "Provider cache last update attempt (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "provider_last_update_success",
        label: "Provider cache last successful update (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "provider_last_update_error",
        label: "Provider cache last update error (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "tutorial_asked",
        label: "Tutorial opt-in asked (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
    SettingDef {
        key: "tutorial_seen",
        label: "Tutorial completed or skipped (managed automatically)",
        secret: false,
        kind: SettingKind::Str,
    },
];

/// Looks up a setting definition by its storage key.
pub fn find(key: &str) -> Option<&'static SettingDef> {
    SETTINGS.iter().find(|def| def.key == key)
}
