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

//! Shared primitives for the Rust rebuild: storage formats and I/O helpers.
//!
//! Port of `sff/core/storage` and `sff/core/*`. No external dependencies yet.

pub mod acf;
pub mod acf_pending_queue;
pub mod add_game;
pub mod analytics;
pub mod app_injector;
pub mod archive;
pub mod auto_update_defaults;
pub mod backup;
pub mod build_details;
pub mod cache;
pub mod cdn_session;
pub mod chunks;
pub mod cli_utils;
pub mod cloud_save_paths;
pub mod cloud_saves;
pub mod collections;
pub mod config_generator;
pub mod crack_fix;
pub mod ddmod_launcher;
pub mod depot_downloader;
pub mod depot_history;
pub mod depot_keys;
pub mod desktop_shortcuts;
pub mod disk_utils;
pub mod dlc;
pub mod dlc_releases;
pub mod dlc_unlockers;
pub mod dotnet_utils;
pub mod download_manager;
pub mod download_plan;
pub mod download_queue;
pub mod downloader;
pub mod endpoints;
pub mod filetree;
pub mod fix_game_cache;
pub mod fix_game_service;
pub mod flat_file_repair;
pub mod freelua;
pub mod fzf;
pub mod game_content;
pub mod game_overrides;
pub mod game_specific;
pub mod goldberg_applier;
pub mod goldberg_updater;
pub mod google_drive;
pub mod gse_tool_updater;
pub mod hashing;
pub mod html_import;
pub mod http;
pub mod http_utils;
pub mod i18n;
pub mod image_cache;
pub mod ini_config;
pub mod install_guard;
pub mod integrity;
pub mod keyboard_shortcuts;
pub mod launch_options;
pub mod legacy_import;
pub mod library;
pub mod library_scanner;
pub mod linux_download;
pub mod linux_steam_process;
pub mod linux_tools;
pub mod lua;
pub mod lua_choices;
pub mod lua_manager;
pub mod lua_provider;
pub mod lua_text;
pub mod lumacore;
pub mod lumacore_setup;
pub mod manifest;
pub mod manifest_preserver;
pub mod manifesthub_key;
pub mod named_ids;
pub mod native_downloader;
pub mod older_version;
pub mod online_fix;
pub mod permissions;
pub mod pixeldrain;
pub mod process_runner;
pub mod processes;
pub mod progress;
pub mod recent_files;
pub mod registry;
pub mod remove_game;
pub mod resolve;
pub mod secret_store;
pub mod settings;
pub mod settings_keys;
pub mod shortcuts;
pub mod single_instance;
pub mod sls_manager;
pub mod slscheevo;
pub mod slssteam;
pub mod steam_client;
pub mod steam_cm;
pub mod steam_downgrade;
pub mod steam_path;
pub mod steam_store;
pub mod steam_tools;
pub mod steam_updates;
pub mod steamauto;
pub mod steamless;
pub mod steamstub;
pub mod store_browser;
pub mod store_metadata;
pub mod strings;
pub mod update_check;
pub mod update_pins;
pub mod updater;
pub mod uplay_unlockers;
pub mod uri_handler;
pub mod vdf;
pub mod worker_pool;
pub mod writer;
pub mod yaml;
pub mod yaml_config;
