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

//! SteaMidra desktop shell (Tauri v2).
//!
//! The shell stays thin: every command validates inputs and delegates to
//! `sff-gui` / `sff-core`, keeping business logic testable without a window.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

use sff_core::http::{HttpClient, ReqwestClient};
use sff_gui::{
    LibraryGame, LibraryService, RemoveMode, RemoveResult, SettingField, SettingsService,
};
use tauri::State;

struct AppState {
    service: RwLock<LibraryService>,
    settings: SettingsService,
    data_dir: PathBuf,
}

#[derive(serde::Serialize)]
struct AppInfo {
    steam_path: String,
    data_dir: String,
    version: String,
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

#[cfg(not(windows))]
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn detect_steam_path() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(path) = sff_core::registry::find_steam_path_from_registry() {
            return path;
        }
        for candidate in [r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"] {
            let path = PathBuf::from(candidate);
            if path.exists() {
                return path;
            }
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(home) = home_dir()
            && let Some(path) = sff_core::steam_path::linux_steam_probe(&home)
        {
            return path;
        }
    }
    PathBuf::new()
}

fn detect_data_dir() -> PathBuf {
    if let Some(value) = std::env::var_os("SFF_DATA_DIR") {
        return PathBuf::from(value);
    }
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("SteaMidra");
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(home) = home_dir() {
            return home.join(".local").join("share").join("SteaMidra");
        }
    }
    PathBuf::from(".")
}

fn service_snapshot(state: &State<'_, AppState>) -> Result<LibraryService, String> {
    state
        .service
        .read()
        .map(|guard| guard.clone())
        .map_err(|_| "app state lock poisoned".to_string())
}

#[tauri::command]
fn app_info(state: State<'_, AppState>) -> Result<AppInfo, String> {
    let service = service_snapshot(&state)?;
    Ok(AppInfo {
        steam_path: service.steam_path.display().to_string(),
        data_dir: state.data_dir.display().to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    })
}

#[tauri::command]
async fn scan_library(state: State<'_, AppState>) -> Result<Vec<LibraryGame>, String> {
    let service = service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || service.scan())
        .await
        .map_err(|err| format!("library scan failed: {err}"))
}

#[tauri::command]
async fn get_cover(
    state: State<'_, AppState>,
    app_id: String,
    download: bool,
) -> Result<Option<String>, String> {
    let service = service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let client = if download {
            ReqwestClient::new().ok()
        } else {
            None
        };
        let http: Option<&dyn HttpClient> = client.as_ref().map(|client| client as &dyn HttpClient);
        service.cover_data_url(&app_id, http, download, now_secs())
    })
    .await
    .map_err(|err| format!("cover lookup failed: {err}"))
}

#[tauri::command]
async fn remove_game(
    state: State<'_, AppState>,
    app_id: String,
    game_path: String,
    mode: String,
) -> Result<RemoveResult, String> {
    let service = service_snapshot(&state)?;
    let remove_mode = RemoveMode::parse(&mode);
    tauri::async_runtime::spawn_blocking(move || {
        service.remove_game(&app_id, &game_path, remove_mode)
    })
    .await
    .map_err(|err| format!("remove failed: {err}"))?
}

#[tauri::command]
fn open_folder(path: String) -> Result<(), String> {
    let target = Path::new(path.trim());
    if target.as_os_str().is_empty() || !target.exists() {
        return Err("folder not found".to_string());
    }
    #[cfg(windows)]
    let result = std::process::Command::new("explorer").arg(target).spawn();
    #[cfg(not(windows))]
    let result = std::process::Command::new("xdg-open").arg(target).spawn();
    result
        .map(|_| ())
        .map_err(|err| format!("could not open folder: {err}"))
}

#[tauri::command]
fn list_settings(state: State<'_, AppState>) -> Result<Vec<SettingField>, String> {
    state.settings.list_settings()
}

#[tauri::command]
fn get_setting(state: State<'_, AppState>, key: String) -> Result<String, String> {
    state.settings.get_value(&key)
}

#[tauri::command]
fn set_setting(state: State<'_, AppState>, key: String, value: String) -> Result<(), String> {
    if key == "steam_path" {
        let trimmed = value.trim();
        if trimmed.is_empty() || !Path::new(trimmed).is_dir() {
            return Err(format!("Steam path does not exist: {trimmed}"));
        }
        state.settings.set_value(&key, trimmed)?;
        let mut guard = state
            .service
            .write()
            .map_err(|_| "app state lock poisoned".to_string())?;
        guard.steam_path = PathBuf::from(trimmed);
        return Ok(());
    }
    state.settings.set_value(&key, &value)
}

fn main() {
    let data_dir = detect_data_dir();
    let settings = SettingsService::new(&data_dir);
    let stored_steam = settings
        .get_value("steam_path")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_dir());
    let steam_path = stored_steam.unwrap_or_else(detect_steam_path);
    let service = LibraryService::new(steam_path, data_dir.clone());
    let state = AppState {
        service: RwLock::new(service),
        settings,
        data_dir,
    };
    let result = tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            app_info,
            scan_library,
            get_cover,
            remove_game,
            open_folder,
            list_settings,
            get_setting,
            set_setting
        ])
        .run(tauri::generate_context!());
    if let Err(err) = result {
        eprintln!("SteaMidra desktop failed: {err}");
        std::process::exit(1);
    }
}
