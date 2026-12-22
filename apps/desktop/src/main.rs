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

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sff_core::download_queue::DownloadQueue;
use sff_core::game_content::PlanDownloadProgress;
use sff_core::http::{HttpClient, ReqwestClient};
use sff_core::recent_files::RecentFiles;
use sff_core::steam_client::CmClient;
use sff_core::steam_cm::SteamCmClient;
use sff_gui::{
    ActionOutcome, AddGameRequest, AddGameResult, AddGameService, ApiKeyTestResult, AppBranch,
    AppListGame, AppListResult, AppUpdateStatus, AutoBackupConfig, AutoBackupResult,
    AutoBackupSettings, BatchImportReport, CloudBackupProgress, CloudBackupResult,
    CloudSavesService, CloudStatus, CrackFixCandidate, CrackFixRequest, CrackFixResult, CrackInfo,
    DesktopNotification, DlcRow, DlcStatus, DlcUnlockerRequest, DownloadHistoryItem,
    DownloadHistoryService, DriveStatus, DrmReport, FixGameRequest, FixGameResult, FixService,
    GameUpdateResult, GseIdentity, INSTANCE_PORT, LanguageOption, LaunchRequest,
    LegacyDataCandidate, LegacyImportReport, LetUpdatesApplyResult, LetUpdatesHelperResult,
    LetUpdatesList, LibraryGame, LibraryService, LinuxStatus, LocaleBundle, LocaleService,
    LuaMigrationCheck, LuaMigrationResult, LumaCoreService, LumacoreResult, LumacoreStatus,
    LureFixResult, ManifestUpdateReport, MultiplayerFixRequest, NotificationService,
    OlderVersionRequest, OlderVersionResult, OlderVersionService, OnlineFixResult,
    ProviderCacheStatus, ProviderPreview, QueueItemView, QueueRunResult, QueueService, QueueView,
    RcloneCheck, RcloneRemotes, RemoveMode, RemoveResult, RestoreResult, RyuuSessionStatus,
    SettingField, SettingsService, ShellService, SteamAccount, SteamAutoRequest, SteamAutoResult,
    SteamDowngradeService, SteamDowngradeStatus, SteamStubResult, StorePage, StoreRequest,
    StoreService, StoreStatus, TcpInstanceTransport, ToolsService, UriStatus, UtilityService,
    VdfDepotKey, forward_instance_message, open_in_browser, parse_launch_args,
    serve_instance_messages_with_uri,
};
use sff_gui::{
    AppDepotList, DepotFiletreeResult, QueueEnqueueResult, StoreDownloadOutcome,
    StoreDownloadRequest, StoreDownloadService,
};
use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_notification::NotificationExt;

struct AppState {
    service: RwLock<LibraryService>,
    settings: SettingsService,
    data_dir: PathBuf,
    root: PathBuf,
    cancel_flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
    queue: Arc<DownloadQueue>,
    queue_running: Arc<AtomicBool>,
    quitting: AtomicBool,
    tray_hint_shown: AtomicBool,
    store: StoreService,
    shell: ShellService,
    locales: LocaleService,
    launch: Mutex<Option<LaunchRequest>>,
}

#[derive(serde::Serialize, Clone)]
struct AddGameStateEvent {
    app_id: String,
    game_name: String,
    stage: String,
    status: String,
}

#[derive(serde::Serialize, Clone)]
struct DiskUsageView {
    total: u64,
    used: u64,
    free: u64,
}

#[derive(serde::Serialize, Clone)]
struct QueueProgressEvent {
    app_id: String,
    percent: u32,
}

#[derive(serde::Serialize, Clone)]
struct DownloadProgressEvent {
    app_id: String,
    completed_depots: u64,
    total_depots: u64,
    depot_id: u64,
    bytes_current: u64,
    bytes_total: u64,
    percent: u32,
}

#[derive(serde::Serialize, Clone)]
struct RyuuLoginEvent {
    ok: bool,
    message: String,
}

#[derive(serde::Serialize)]
struct AppInfo {
    steam_path: String,
    data_dir: String,
    version: String,
    platform: &'static str,
}

fn is_ryuu_login_home(url: &tauri::Url) -> bool {
    url.host_str() == Some("generator.ryuu.lol") && url.path() == "/"
}

fn ryuu_session_cookie(cookies: &[tauri::webview::Cookie<'static>]) -> Option<String> {
    cookies
        .iter()
        .find(|cookie| {
            cookie.name() == "session"
                && cookie
                    .domain()
                    .is_none_or(|domain| domain.trim_start_matches('.').ends_with("ryuu.lol"))
        })
        .map(|cookie| cookie.value().to_string())
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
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

fn detect_locales_dir(root: &Path) -> PathBuf {
    if let Some(value) = std::env::var_os("SFF_LOCALES_DIR") {
        return PathBuf::from(value);
    }
    let candidate = root.join("locales");
    if candidate.is_dir() {
        return candidate;
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("locales")
}

fn app_root_has_resources(dir: &Path) -> bool {
    dir.join("third_party").is_dir() || dir.join("locales").is_dir()
}

fn canonical_or_original(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn resolve_app_root(
    env_root: Option<PathBuf>,
    cwd: Option<&Path>,
    exe: Option<&Path>,
    appdir: Option<&Path>,
) -> PathBuf {
    if let Some(root) = env_root.filter(|path| !path.as_os_str().is_empty()) {
        return root;
    }
    if let Some(cwd) = cwd {
        for dir in cwd.ancestors() {
            if app_root_has_resources(dir) {
                return canonical_or_original(dir);
            }
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(exe) = exe
        && let Some(exe_dir) = exe.parent()
    {
        candidates.push(exe_dir.to_path_buf());
        candidates.push(exe_dir.join("resources"));
        if let Some(parent) = exe_dir.parent() {
            candidates.push(parent.to_path_buf());
            candidates.push(parent.join("resources"));
        }
        let stem = exe
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or("steamidra")
            .to_string();
        for name in [
            stem,
            "steamidra".to_string(),
            "steamidra-desktop".to_string(),
        ] {
            if let Some(parent) = exe_dir.parent() {
                candidates.push(parent.join("lib").join(&name));
                candidates.push(parent.join("share").join(&name));
            }
            if let Some(appdir) = appdir {
                candidates.push(appdir.join("usr").join("lib").join(&name));
                candidates.push(appdir.join("usr").join("share").join(&name));
            }
        }
    }
    if let Some(appdir) = appdir {
        candidates.push(appdir.to_path_buf());
        candidates.push(appdir.join("usr").join("lib").join("steamidra"));
        candidates.push(appdir.join("usr").join("lib").join("steamidra-desktop"));
    }
    for candidate in candidates {
        if app_root_has_resources(&candidate) {
            return canonical_or_original(&candidate);
        }
    }
    if let Some(cwd) = cwd {
        return cwd.to_path_buf();
    }
    PathBuf::from(".")
}

fn detect_app_root() -> PathBuf {
    let cwd = std::env::current_dir().ok();
    let exe = std::env::current_exe().ok();
    let appdir = std::env::var_os("APPDIR").map(PathBuf::from);
    resolve_app_root(
        std::env::var_os("SFF_ROOT").map(PathBuf::from),
        cwd.as_deref(),
        exe.as_deref(),
        appdir.as_deref(),
    )
}

fn fix_service_snapshot(state: &State<'_, AppState>) -> Result<FixService, String> {
    let service = service_snapshot(state)?;
    Ok(FixService::new(
        service.steam_path,
        state.data_dir.clone(),
        state.root.clone(),
    ))
}

fn tools_service_snapshot(state: &State<'_, AppState>) -> Result<ToolsService, String> {
    let service = service_snapshot(state)?;
    Ok(ToolsService::new(
        service.steam_path,
        state.data_dir.clone(),
        state.root.clone(),
    ))
}

fn lumacore_service_snapshot(state: &State<'_, AppState>) -> Result<LumaCoreService, String> {
    let service = service_snapshot(state)?;
    Ok(LumaCoreService::new(
        service.steam_path,
        state.data_dir.clone(),
    ))
}

fn steam_downgrade_service_snapshot(
    state: &State<'_, AppState>,
) -> Result<SteamDowngradeService, String> {
    let service = service_snapshot(state)?;
    Ok(SteamDowngradeService::new(
        service.steam_path,
        state.data_dir.clone(),
    ))
}

fn utility_service_snapshot(state: &State<'_, AppState>) -> Result<UtilityService, String> {
    let service = service_snapshot(state)?;
    Ok(UtilityService::new(
        service.steam_path,
        state.data_dir.clone(),
    ))
}

fn cloud_service_snapshot(state: &State<'_, AppState>) -> Result<CloudSavesService, String> {
    let service = service_snapshot(state)?;
    Ok(CloudSavesService::new(
        service.steam_path,
        state.data_dir.clone(),
        state.root.clone(),
    ))
}

fn queue_service_snapshot(state: &State<'_, AppState>) -> Result<QueueService, String> {
    let service = service_snapshot(state)?;
    Ok(QueueService::with_queue(
        service.steam_path,
        state.data_dir.clone(),
        Arc::clone(&state.queue),
    ))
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
        platform: std::env::consts::OS,
    })
}

#[tauri::command]
fn get_disk_usage(
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<DiskUsageView, String> {
    let target = match path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(path) => std::path::PathBuf::from(path),
        None => service_snapshot(&state)?.steam_path,
    };
    let usage = sff_core::disk_utils::disk_usage(&target)
        .ok_or_else(|| format!("Could not read disk usage for {}", target.display()))?;
    Ok(DiskUsageView {
        total: usage.total,
        used: usage.used,
        free: usage.free,
    })
}

#[tauri::command]
async fn scan_library_local(state: State<'_, AppState>) -> Result<Vec<LibraryGame>, String> {
    let service = service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || service.scan())
        .await
        .map_err(|err| format!("local library scan failed: {err}"))
}

#[tauri::command]
async fn scan_library(state: State<'_, AppState>) -> Result<Vec<LibraryGame>, String> {
    let service = service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut games = service.scan();
        if let Ok(http) = ReqwestClient::new() {
            service.apply_official_names(&mut games, &http);
        }
        games
    })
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
async fn add_game(
    state: State<'_, AppState>,
    app: AppHandle,
    request: AddGameRequest,
) -> Result<AddGameResult, String> {
    let service = service_snapshot(&state)?;
    let app_id = request.app_id.trim().to_string();
    if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("invalid app id: {app_id}"));
    }
    let add_service = AddGameService::new(&service.steam_path, &state.data_dir);
    let cancel = Arc::new(AtomicBool::new(false));
    state
        .cancel_flags
        .lock()
        .map_err(|_| "cancel state lock poisoned".to_string())?
        .insert(app_id.clone(), Arc::clone(&cancel));
    let job_app_id = app_id.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let notifications = NotificationService::new(add_service.data_dir.clone());
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("add-game-log", line.to_string());
        };
        let state_app = app.clone();
        let state_app_id = job_app_id.clone();
        let initial_name = request
            .game_name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| format!("App {state_app_id}"));
        let game_label = initial_name.clone();
        let _ = state_app.emit(
            "add-game-state",
            AddGameStateEvent {
                app_id: state_app_id.clone(),
                game_name: initial_name,
                stage: "metadata".to_string(),
                status: "Resolving Lua, manifests and keys...".to_string(),
            },
        );
        let progress_app = app.clone();
        let progress_app_id = job_app_id.clone();
        let progress = move |event: PlanDownloadProgress| {
            let total_depots = event.total_depots.max(1) as f64;
            let depot_fraction = if event.depot_bytes_total > 0 {
                (event.depot_bytes_done as f64 / event.depot_bytes_total as f64).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let percent = (((event.completed_depots as f64) + depot_fraction) / total_depots
                * 100.0)
                .clamp(0.0, 100.0) as u32;
            let _ = progress_app.emit(
                "download-progress",
                DownloadProgressEvent {
                    app_id: progress_app_id.clone(),
                    completed_depots: event.completed_depots,
                    total_depots: event.total_depots,
                    depot_id: event.depot_id,
                    bytes_current: event.depot_bytes_done,
                    bytes_total: event.depot_bytes_total,
                    percent,
                },
            );
        };
        let mut result = match add_service.add_game_with(&request, &http, &log) {
            Ok(result) => result,
            Err(err) => {
                show_notification(
                    &app,
                    notifications.download_finished(&game_label, false, &err),
                );
                return Err(err);
            }
        };
        if request.download_content {
            if result.plan_path.is_none() {
                let message = "Added to your Steam library — direct download skipped because no manifest was available from mirrors. Install the game through Steam instead.";
                log(&format!("[add-game] {message}"));
                result.download_skipped = Some(message.to_string());
            } else {
                let _ = app.emit(
                    "add-game-state",
                    AddGameStateEvent {
                        app_id: result.app_id.clone(),
                        game_name: result.game_name.clone(),
                        stage: "downloading".to_string(),
                        status: "Downloading game content...".to_string(),
                    },
                );
                let cancel_ref = &cancel;
                let cancel_fn = || cancel_ref.load(Ordering::Relaxed);
                let output_root = request.output_root.as_deref().map(Path::new);
                match add_service.download_game_with(
                    &request.app_id,
                    output_root,
                    request.use_cm,
                    &cancel_fn,
                    &progress,
                    &log,
                ) {
                    Ok(download) => {
                        if let Err(err) = add_service.record_download_history(
                            &request.app_id,
                            &result.game_name,
                            "native",
                            Ok(&download),
                        ) {
                            log(&format!("[history] Could not record download history: {err}"));
                        }
                        if download.failed_depots.is_empty() {
                            show_notification(
                                &app,
                                notifications.download_finished(&game_label, true, ""),
                            );
                        } else {
                            show_notification(
                                &app,
                                notifications.download_finished(
                                    &game_label,
                                    false,
                                    &format!(
                                        "{} depot(s) failed",
                                        download.failed_depots.len()
                                    ),
                                ),
                            );
                        }
                        result.download = Some(download);
                    }
                    Err(err) => {
                        if let Err(history_err) = add_service.record_download_history(
                            &request.app_id,
                            &result.game_name,
                            "native",
                            Err(&err),
                        ) {
                            log(&format!(
                                "[history] Could not record download history: {history_err}"
                            ));
                        }
                        show_notification(
                            &app,
                            notifications.download_finished(&game_label, false, &err),
                        );
                        return Err(err);
                    }
                }
            }
        }
        if result.download.is_none() {
            let detail = result
                .download_skipped
                .as_deref()
                .unwrap_or("Added to your Steam library.");
            show_notification(&app, notifications.game_added(&game_label, detail));
        }
        Ok(result)
    })
    .await
    .map_err(|err| format!("add game failed: {err}"))?;
    if let Ok(mut flags) = state.cancel_flags.lock() {
        flags.remove(&app_id);
    }
    result
}

#[tauri::command]
fn cancel_download(state: State<'_, AppState>, app_id: String) -> bool {
    let Ok(flags) = state.cancel_flags.lock() else {
        return false;
    };
    let Some(flag) = flags.get(&app_id) else {
        return false;
    };
    flag.store(true, Ordering::Relaxed);
    true
}

#[tauri::command]
async fn fix_game(
    state: State<'_, AppState>,
    app: AppHandle,
    request: FixGameRequest,
) -> Result<FixGameResult, String> {
    let service = fix_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("fix-log", line.to_string());
        };
        service.fix_game(&request, &http, &log)
    })
    .await
    .map_err(|err| format!("fix game failed: {err}"))?
}

#[tauri::command]
async fn restore_fix(
    state: State<'_, AppState>,
    app: AppHandle,
    game_dir: String,
) -> Result<RestoreResult, String> {
    let service = fix_service_snapshot(&state)?;
    let path = PathBuf::from(game_dir.trim());
    if game_dir.trim().is_empty() || !path.is_dir() {
        return Err(format!("game directory not found: {}", game_dir.trim()));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("fix-log", line.to_string());
        };
        Ok(service.restore_game(&path, &log))
    })
    .await
    .map_err(|err| format!("restore failed: {err}"))?
}

#[tauri::command]
async fn check_drm(
    state: State<'_, AppState>,
    app: AppHandle,
    app_id: String,
) -> Result<DrmReport, String> {
    let trimmed = app_id.trim();
    let id = trimmed
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| format!("invalid app id: {trimmed}"))?;
    let service = fix_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("fix-log", line.to_string());
        };
        Ok(service.check_drm(id, &http, &log))
    })
    .await
    .map_err(|err| format!("DRM check failed: {err}"))?
}

#[tauri::command]
async fn check_dlc(
    state: State<'_, AppState>,
    app: AppHandle,
    app_id: String,
    use_cm: bool,
) -> Result<Vec<DlcRow>, String> {
    let trimmed = app_id.trim();
    let id = trimmed
        .parse::<u64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| format!("invalid app id: {trimmed}"))?;
    let service = fix_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("fix-log", line.to_string());
        };
        let cm = if use_cm {
            match SteamCmClient::connect(std::time::Duration::from_secs(15)) {
                Ok(client) => {
                    log("[dlc] Steam CM connected");
                    Some(client)
                }
                Err(err) => {
                    log(&format!(
                        "[dlc] Steam CM unavailable ({err}); using HTTP appinfo"
                    ));
                    None
                }
            }
        } else {
            log("[dlc] Steam CM disabled");
            None
        };
        let cm_ref: Option<&dyn CmClient> = cm.as_ref().map(|client| client as &dyn CmClient);
        Ok(service.check_dlcs(id, &http, cm_ref, &log))
    })
    .await
    .map_err(|err| format!("DLC check failed: {err}"))?
}

#[tauri::command]
async fn crack_fix_candidates(
    state: State<'_, AppState>,
    game_name: String,
) -> Result<Vec<CrackFixCandidate>, String> {
    let service = fix_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        Ok(service.crack_fix_candidates_with(&game_name, &http))
    })
    .await
    .map_err(|err| format!("crack fix search failed: {err}"))?
}

#[tauri::command]
async fn crack_fix_info(
    state: State<'_, AppState>,
    app_id: String,
    game_name: String,
) -> Result<CrackInfo, String> {
    let service = fix_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        Ok(service.crack_info_with(&http, &app_id, &game_name))
    })
    .await
    .map_err(|err| format!("crack info lookup failed: {err}"))?
}

#[tauri::command]
async fn apply_crack_fix(
    state: State<'_, AppState>,
    app: AppHandle,
    request: CrackFixRequest,
) -> Result<CrackFixResult, String> {
    let service = fix_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("fix-log", line.to_string());
        };
        Ok(service.apply_crack_fix(&request, &http, &log))
    })
    .await
    .map_err(|err| format!("crack fix failed: {err}"))?
}

#[tauri::command]
async fn multiplayer_fix(
    state: State<'_, AppState>,
    app: AppHandle,
    request: MultiplayerFixRequest,
) -> Result<bool, String> {
    if request.game_name.trim().is_empty() {
        return Err("game name is required".to_string());
    }
    let service = fix_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("fix-log", line.to_string());
        };
        let open_browser = |url: &str| open_in_browser(url);
        Ok(service.apply_multiplayer_fix(&request, &http, &open_browser, &log))
    })
    .await
    .map_err(|err| format!("multiplayer fix failed: {err}"))?
}

#[tauri::command]
async fn check_game_update(
    state: State<'_, AppState>,
    app: AppHandle,
    app_id: String,
) -> Result<GameUpdateResult, String> {
    let service = service_snapshot(&state)?;
    let add_service = AddGameService::new(&service.steam_path, &state.data_dir);
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("utility-log", line.to_string());
        };
        let cm = match SteamCmClient::connect(std::time::Duration::from_secs(15)) {
            Ok(client) => {
                log("[update] Steam CM connected");
                Some(client)
            }
            Err(err) => {
                log(&format!(
                    "[update] Steam CM unavailable ({err}); using HTTP appinfo"
                ));
                None
            }
        };
        let cm_ref: Option<&dyn CmClient> = cm.as_ref().map(|client| client as &dyn CmClient);
        add_service.check_game_update(&app_id, &http, cm_ref, &log)
    })
    .await
    .map_err(|err| format!("game update check failed: {err}"))?
}

#[tauri::command]
async fn lure_fix_acf(
    state: State<'_, AppState>,
    app: AppHandle,
    app_id: String,
) -> Result<LureFixResult, String> {
    let trimmed = app_id.trim();
    let id = trimmed
        .parse::<u64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| format!("invalid app id: {trimmed}"))?;
    let service = fix_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("fix-log", line.to_string());
        };
        let cm = match SteamCmClient::connect(std::time::Duration::from_secs(15)) {
            Ok(client) => {
                log("[lure] Steam CM connected");
                Some(client)
            }
            Err(err) => {
                log(&format!(
                    "[lure] Steam CM unavailable ({err}); using HTTP appinfo"
                ));
                None
            }
        };
        let cm_ref: Option<&dyn CmClient> = cm.as_ref().map(|client| client as &dyn CmClient);
        service.lure_fix_acf(id, &http, cm_ref, &log)
    })
    .await
    .map_err(|err| format!("lure fix failed: {err}"))?
}

#[tauri::command]
async fn fix_unpack_steamstub(
    state: State<'_, AppState>,
    app: AppHandle,
    game_dir: String,
    experimental: bool,
) -> Result<SteamStubResult, String> {
    let service = fix_service_snapshot(&state)?;
    let path = PathBuf::from(game_dir.trim());
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("fix-log", line.to_string());
        };
        service.unpack_steamstub(&path, experimental, &log)
    })
    .await
    .map_err(|err| format!("steamstub unpack failed: {err}"))?
}

#[tauri::command]
async fn fix_steamauto(
    state: State<'_, AppState>,
    app: AppHandle,
    request: SteamAutoRequest,
) -> Result<SteamAutoResult, String> {
    let service = fix_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("fix-log", line.to_string());
        };
        service.run_steamauto(&request, &log)
    })
    .await
    .map_err(|err| format!("SteamAutoCrack failed: {err}"))?
}

#[tauri::command]
fn queue_state(state: State<'_, AppState>) -> Result<QueueView, String> {
    queue_service_snapshot(&state)?.snapshot()
}

#[derive(serde::Deserialize)]
struct QueueEnqueueEntry {
    app_id: String,
    #[serde(default)]
    name: String,
}

#[tauri::command]
fn queue_enqueue(
    state: State<'_, AppState>,
    app_id: String,
    name: String,
    source: String,
) -> Result<QueueItemView, String> {
    queue_service_snapshot(&state)?.enqueue(&app_id, &name, &source)
}

#[tauri::command]
fn queue_enqueue_many(
    state: State<'_, AppState>,
    entries: Vec<QueueEnqueueEntry>,
    source: String,
) -> Result<QueueEnqueueResult, String> {
    let entries: Vec<(String, String)> = entries
        .into_iter()
        .map(|entry| (entry.app_id, entry.name))
        .collect();
    queue_service_snapshot(&state)?.enqueue_many(&entries, &source)
}

#[tauri::command]
fn queue_pause_all(state: State<'_, AppState>) -> Result<QueueView, String> {
    queue_service_snapshot(&state)?.pause_queue()
}

#[tauri::command]
fn queue_resume_all(state: State<'_, AppState>) -> Result<QueueView, String> {
    queue_service_snapshot(&state)?.resume_queue()
}

#[tauri::command]
fn queue_pause_item(state: State<'_, AppState>, item_id: String) -> Result<QueueView, String> {
    queue_service_snapshot(&state)?.pause_item(&item_id)
}

#[tauri::command]
fn queue_resume_item(state: State<'_, AppState>, item_id: String) -> Result<QueueView, String> {
    queue_service_snapshot(&state)?.resume_item(&item_id)
}

#[tauri::command]
fn queue_cancel_item(state: State<'_, AppState>, item_id: String) -> Result<QueueView, String> {
    queue_service_snapshot(&state)?.cancel_item(&item_id)
}

#[tauri::command]
fn queue_retry_item(state: State<'_, AppState>, item_id: String) -> Result<QueueView, String> {
    queue_service_snapshot(&state)?.retry_item(&item_id)
}

#[tauri::command]
fn queue_remove_item(state: State<'_, AppState>, item_id: String) -> Result<QueueView, String> {
    queue_service_snapshot(&state)?.remove_item(&item_id)
}

#[tauri::command]
fn queue_clear_finished(state: State<'_, AppState>) -> Result<QueueView, String> {
    queue_service_snapshot(&state)?.clear_finished()
}

#[tauri::command]
fn queue_requeue_interrupted(state: State<'_, AppState>) -> Result<QueueView, String> {
    queue_service_snapshot(&state)?.requeue_interrupted()
}

#[tauri::command]
async fn queue_run(
    state: State<'_, AppState>,
    app: AppHandle,
    use_cm: bool,
) -> Result<QueueRunResult, String> {
    let service = queue_service_snapshot(&state)?;
    let running = Arc::clone(&state.queue_running);
    if running.swap(true, Ordering::SeqCst) {
        return Err("queue is already running".to_string());
    }
    let result = tauri::async_runtime::spawn_blocking(move || {
        let notifications = NotificationService::new(service.data_dir.clone());
        if let Ok(view) = service.snapshot() {
            let _ = app.emit("queue-state", view);
        }
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("queue-log", line.to_string());
        };
        let progress_app = app.clone();
        let progress_service = service.clone();
        let progress = move |app_id: &str, _current: u64, _total: u64, percent: u32| {
            let _ = progress_app.emit(
                "queue-progress",
                QueueProgressEvent {
                    app_id: app_id.to_string(),
                    percent,
                },
            );
            if let Ok(view) = progress_service.snapshot() {
                let _ = progress_app.emit("queue-state", view);
            }
        };
        let outcome = service.run_queue(use_cm, &log, &progress);
        if let Ok(view) = service.snapshot() {
            let _ = app.emit("queue-state", view);
        }
        match &outcome {
            Ok(summary) => show_notification(&app, notifications.queue_finished(summary)),
            Err(err) => show_notification(&app, notifications.queue_failed(err)),
        }
        outcome
    })
    .await
    .map_err(|err| format!("queue run failed: {err}"));
    running.store(false, Ordering::SeqCst);
    result?
}

#[tauri::command]
fn download_history(state: State<'_, AppState>) -> Vec<DownloadHistoryItem> {
    DownloadHistoryService::new(state.data_dir.clone()).list()
}

#[tauri::command]
fn download_history_clear(state: State<'_, AppState>) -> Result<Vec<DownloadHistoryItem>, String> {
    DownloadHistoryService::new(state.data_dir.clone()).clear()
}

#[tauri::command]
fn tools_dlc_status(
    state: State<'_, AppState>,
    app_id: String,
    game_dir: String,
) -> Result<DlcStatus, String> {
    Ok(tools_service_snapshot(&state)?.dlc_status(&app_id, Path::new(game_dir.trim())))
}

#[tauri::command]
async fn tools_dlc_install(
    state: State<'_, AppState>,
    app: AppHandle,
    request: DlcUnlockerRequest,
) -> Result<DlcStatus, String> {
    let tools = tools_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("tools-log", line.to_string());
        };
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        tools.install_dlc_unlocker(&request, &http, &log)
    })
    .await
    .map_err(|err| format!("DLC unlocker install failed: {err}"))?
}

#[tauri::command]
async fn tools_dlc_uninstall(
    state: State<'_, AppState>,
    request: DlcUnlockerRequest,
) -> Result<DlcStatus, String> {
    let tools = tools_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || tools.uninstall_dlc_unlocker(&request))
        .await
        .map_err(|err| format!("DLC unlocker uninstall failed: {err}"))?
}

#[tauri::command]
fn tools_linux_status(state: State<'_, AppState>) -> Result<LinuxStatus, String> {
    Ok(tools_service_snapshot(&state)?.linux_status())
}

#[tauri::command]
async fn tools_linux_setup(state: State<'_, AppState>, app: AppHandle) -> Result<(), String> {
    let tools = tools_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("tools-log", line.to_string());
        };
        tools.linux_setup(&log)
    })
    .await
    .map_err(|err| format!("Linux setup failed: {err}"))?
}

#[tauri::command]
async fn tools_linux_fix_hash(state: State<'_, AppState>, app: AppHandle) -> Result<(), String> {
    let tools = tools_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("tools-log", line.to_string());
        };
        tools.linux_fix_slssteam_hash(&log)
    })
    .await
    .map_err(|err| format!("SLSsteam hash fix failed: {err}"))?
}

#[tauri::command]
fn tools_linux_set_updates(state: State<'_, AppState>, blocked: bool) -> Result<String, String> {
    tools_service_snapshot(&state)?.linux_set_updates_blocked(blocked)
}

#[tauri::command]
async fn tools_linux_fix_permissions(
    state: State<'_, AppState>,
    app: AppHandle,
    game_dir: String,
) -> Result<usize, String> {
    let tools = tools_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("tools-log", line.to_string());
        };
        let game_dir = PathBuf::from(game_dir.trim());
        if game_dir.as_os_str().is_empty() || !game_dir.is_dir() {
            return Err(format!("Game directory not found: {}", game_dir.display()));
        }
        let changed = tools.linux_fix_permissions(&game_dir, &log);
        log(&format!("Set executable permissions on {changed} file(s)"));
        Ok(changed)
    })
    .await
    .map_err(|err| format!("Permission fix failed: {err}"))?
}

#[tauri::command]
async fn tools_linux_repair_flat_files(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<serde_json::Value, String> {
    let tools = tools_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("tools-log", line.to_string());
        };
        let summary = tools.linux_repair_flat_files(&log);
        log(&format!(
            "Flat-file repair: {} repaired, {} skipped, {} failed across {} game(s)",
            summary.repaired, summary.skipped, summary.failed, summary.scanned_games
        ));
        Ok(serde_json::json!({
            "scanned_games": summary.scanned_games,
            "repaired": summary.repaired,
            "skipped": summary.skipped,
            "failed": summary.failed,
        }))
    })
    .await
    .map_err(|err| format!("Flat-file repair failed: {err}"))?
}

#[tauri::command]
fn cloud_status(state: State<'_, AppState>) -> Result<CloudStatus, String> {
    Ok(cloud_service_snapshot(&state)?.status())
}

#[tauri::command]
async fn cloud_accounts(state: State<'_, AppState>) -> Result<Vec<SteamAccount>, String> {
    let cloud = cloud_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || cloud.steam_accounts())
        .await
        .map_err(|err| format!("cloud account scan failed: {err}"))
}

#[tauri::command]
async fn cloud_scan_locations(
    state: State<'_, AppState>,
    app: AppHandle,
    steam32_id: String,
) -> Result<Vec<serde_json::Value>, String> {
    let cloud = cloud_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("cloud-log", line.to_string());
        };
        let account = steam32_id.trim().to_string();
        log(&format!("Scanning save locations for account {account}..."));
        let entries = cloud.scan_locations(if account.is_empty() {
            None
        } else {
            Some(account.as_str())
        });
        log(&format!("Found {} save folder(s)", entries.len()));
        entries
    })
    .await
    .map_err(|err| format!("cloud save scan failed: {err}"))
}

#[tauri::command]
async fn cloud_backup_locations(
    state: State<'_, AppState>,
    app: AppHandle,
    entries: Vec<serde_json::Value>,
    provider: String,
    dest_path: String,
    rclone_exe: Option<String>,
) -> Result<CloudBackupResult, String> {
    let cloud = cloud_service_snapshot(&state)?;
    let settings = state.settings.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("cloud-log", line.to_string());
        };
        let progress_app = app.clone();
        let progress = move |item: CloudBackupProgress| {
            let _ = progress_app.emit("cloud-backup-progress", item);
        };
        let dest_text = dest_path.trim().to_string();
        let dest = if dest_text.is_empty() {
            None
        } else {
            Some(PathBuf::from(&dest_text))
        };
        let exe_override = rclone_exe
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let result = if provider.trim().eq_ignore_ascii_case("rclone") {
            cloud.backup_locations_rclone_progress(
                &entries,
                &dest_text,
                exe_override,
                &progress,
                &log,
            )?
        } else {
            cloud.backup_locations_with_progress(
                &entries,
                &provider,
                dest.as_deref(),
                &progress,
                &log,
            )?
        };
        if result.ok
            && matches!(
                provider.trim().to_ascii_lowercase().as_str(),
                "" | "local" | "gdrive_sync"
            )
            && let Some(path) = dest
            && let Err(err) =
                settings.set_value("cloud_local_backup_dest", &path.display().to_string())
        {
            log(&format!("Could not save backup folder setting: {err}"));
        }
        Ok(result)
    })
    .await
    .map_err(|err| format!("cloud backup failed: {err}"))?
}

#[tauri::command]
async fn cloud_scan_backup_root(
    state: State<'_, AppState>,
    app: AppHandle,
    provider: String,
    backup_root: String,
    rclone_exe: Option<String>,
) -> Result<serde_json::Value, String> {
    let cloud = cloud_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("cloud-log", line.to_string());
        };
        let root_text = backup_root.trim().to_string();
        let root = if root_text.is_empty() {
            None
        } else {
            Some(PathBuf::from(&root_text))
        };
        let exe_override = rclone_exe
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let locations = if provider.trim().eq_ignore_ascii_case("rclone") {
            cloud.scan_backup_root_rclone_for(&root_text, exe_override, &log)?
        } else {
            cloud.scan_backup_root(&provider, root.as_deref(), &log)?
        };
        let games = locations
            .as_object()
            .map(|map| {
                map.values()
                    .filter_map(|location| location.get("games").and_then(|g| g.as_array()))
                    .map(Vec::len)
                    .sum::<usize>()
            })
            .unwrap_or(0);
        log(&format!("Found {games} backup game(s)"));
        Ok(locations)
    })
    .await
    .map_err(|err| format!("cloud backup scan failed: {err}"))?
}

#[tauri::command]
async fn cloud_restore_entry(
    state: State<'_, AppState>,
    app: AppHandle,
    entry: serde_json::Value,
    provider: String,
    rclone_exe: Option<String>,
) -> Result<serde_json::Value, String> {
    let cloud = cloud_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("cloud-log", line.to_string());
        };
        let exe_override = rclone_exe
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if provider.trim().eq_ignore_ascii_case("rclone") {
            cloud.restore_entry_rclone_for(&entry, exe_override, &log)
        } else {
            cloud.restore_entry(&entry, &provider, &log)
        }
    })
    .await
    .map_err(|err| format!("cloud restore failed: {err}"))?
}

#[tauri::command]
fn cloud_rclone_list_remotes(
    state: State<'_, AppState>,
    rclone_exe: Option<String>,
) -> Result<RcloneRemotes, String> {
    let exe_override = rclone_exe
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    Ok(cloud_service_snapshot(&state)?.rclone_list_remotes_for(exe_override))
}

#[tauri::command]
fn cloud_rclone_test_remote(
    state: State<'_, AppState>,
    remote: String,
    rclone_exe: Option<String>,
) -> Result<RcloneCheck, String> {
    let exe_override = rclone_exe
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    Ok(cloud_service_snapshot(&state)?.rclone_test_remote_for(&remote, exe_override))
}

#[tauri::command]
fn cloud_rclone_open_config(
    state: State<'_, AppState>,
    rclone_exe: Option<String>,
) -> Result<ActionOutcome, String> {
    let exe_override = rclone_exe
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    match cloud_service_snapshot(&state)?.open_rclone_config_for(exe_override) {
        Ok(()) => Ok(ActionOutcome {
            ok: true,
            message: "rclone config opened".to_string(),
        }),
        Err(err) => Ok(ActionOutcome {
            ok: false,
            message: err,
        }),
    }
}

#[tauri::command]
fn cloud_auto_backup_settings(state: State<'_, AppState>) -> Result<AutoBackupSettings, String> {
    Ok(cloud_service_snapshot(&state)?.auto_backup_settings())
}

#[tauri::command]
fn cloud_save_auto_backup(
    state: State<'_, AppState>,
    interval_minutes: u32,
    config: AutoBackupConfig,
) -> Result<AutoBackupSettings, String> {
    cloud_service_snapshot(&state)?.save_auto_backup_settings(interval_minutes, &config)
}

#[tauri::command]
async fn cloud_run_auto_backup(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<AutoBackupResult, String> {
    let service = cloud_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("cloud-log", line.to_string());
        };
        service.run_auto_backup(&log)
    })
    .await
    .map_err(|err| format!("auto backup failed: {err}"))?
}

#[tauri::command]
fn cloud_set_custom_path(
    state: State<'_, AppState>,
    app_id: String,
    path: String,
) -> Result<BTreeMap<String, String>, String> {
    cloud_service_snapshot(&state)?.set_custom_save_path(&app_id, &path)
}

#[tauri::command]
async fn cloud_drive_authorize(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<DriveStatus, String> {
    let cloud = cloud_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("cloud-log", line.to_string());
        };
        if !cloud.authorize_drive(&log) {
            log("Google Drive authorization did not complete");
        }
        cloud.drive_status()
    })
    .await
    .map_err(|err| format!("Google Drive authorization failed: {err}"))
}

#[tauri::command]
fn cloud_drive_disconnect(state: State<'_, AppState>) -> Result<DriveStatus, String> {
    let cloud = cloud_service_snapshot(&state)?;
    cloud.drive_disconnect()?;
    Ok(cloud.drive_status())
}

#[tauri::command]
async fn older_version(
    state: State<'_, AppState>,
    app: AppHandle,
    request: OlderVersionRequest,
) -> Result<OlderVersionResult, String> {
    let service = service_snapshot(&state)?;
    let older = OlderVersionService::new(service.steam_path, state.data_dir.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("older-version-log", line.to_string());
        };
        older.run(&request, &log)
    })
    .await
    .map_err(|err| format!("older-version downgrade failed: {err}"))?
}

#[tauri::command]
async fn older_import_html(
    state: State<'_, AppState>,
    path: String,
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let trimmed = path.trim().to_string();
    if trimmed.is_empty() {
        return Err("Enter the path to a saved SteamDB depot HTML file".to_string());
    }
    let service = service_snapshot(&state)?;
    let steam_path = service.steam_path;
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let service = OlderVersionService::new(steam_path, data_dir);
        service.import_manifest_html(std::path::Path::new(&trimmed))
    })
    .await
    .map_err(|err| format!("HTML import failed: {err}"))?
}

#[tauri::command]
fn open_older_version_steamdb(app_id: String) -> Result<(), String> {
    let trimmed = app_id.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("invalid app id: {trimmed}"));
    }
    open_in_browser(&sff_core::older_version::steamdb_depots_url(trimmed))
}

fn store_download_service(state: &State<'_, AppState>) -> Result<StoreDownloadService, String> {
    let service = service_snapshot(state)?;
    Ok(StoreDownloadService::new(
        service.steam_path,
        state.data_dir.clone(),
    ))
}

#[tauri::command]
async fn store_game_platforms(
    state: State<'_, AppState>,
    app_id: String,
) -> Result<Vec<String>, String> {
    let service = store_download_service(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        Ok(service.app_platforms(&app_id, &http))
    })
    .await
    .map_err(|err| format!("platform list failed: {err}"))?
}

#[tauri::command]
async fn store_game_branches(
    state: State<'_, AppState>,
    app_id: String,
    force_refresh: Option<bool>,
) -> Result<Vec<AppBranch>, String> {
    let service = store_download_service(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        Ok(service.app_branches(&app_id, &http, force_refresh.unwrap_or(false)))
    })
    .await
    .map_err(|err| format!("branch list failed: {err}"))?
}

#[tauri::command]
async fn ryuu_request_branch(
    state: State<'_, AppState>,
    app_id: String,
    branch: String,
) -> Result<String, String> {
    let service = utility_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        service.request_ryuu_branch(&http, &app_id, &branch)
    })
    .await
    .map_err(|err| format!("branch request failed: {err}"))?
}

#[tauri::command]
async fn store_app_depots(
    state: State<'_, AppState>,
    app_id: String,
) -> Result<AppDepotList, String> {
    let service = store_download_service(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        Ok(service.app_depots(&app_id, &http))
    })
    .await
    .map_err(|err| format!("depot list failed: {err}"))?
}

#[tauri::command]
async fn store_depot_filetree(
    state: State<'_, AppState>,
    app: AppHandle,
    app_id: String,
    depot_id: String,
    lua_path: Option<String>,
) -> Result<DepotFiletreeResult, String> {
    let service = store_download_service(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("store-log", line.to_string());
        };
        Ok(service.depot_filetree(
            &app_id,
            &depot_id,
            lua_path.as_deref().unwrap_or(""),
            &http,
            &log,
        ))
    })
    .await
    .map_err(|err| format!("depot filetree failed: {err}"))?
}

#[tauri::command]
async fn store_download(
    state: State<'_, AppState>,
    app: AppHandle,
    request: StoreDownloadRequest,
) -> Result<StoreDownloadOutcome, String> {
    let service = store_download_service(&state)?;
    let app_id = request.app_id.trim().to_string();
    if app_id.is_empty() || !app_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("invalid app id: {app_id}"));
    }
    let cancel = Arc::new(AtomicBool::new(false));
    state
        .cancel_flags
        .lock()
        .map_err(|_| "cancel state lock poisoned".to_string())?
        .insert(app_id.clone(), Arc::clone(&cancel));
    let job_app_id = app_id.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let notifications = NotificationService::new(service.data_dir.clone());
        let game_label = request
            .game_name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| format!("App {}", request.app_id));
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("store-download-log", line.to_string());
        };
        let progress_app = app.clone();
        let progress_app_id = job_app_id;
        let progress = move |event: PlanDownloadProgress| {
            let total_depots = event.total_depots.max(1) as f64;
            let depot_fraction = if event.depot_bytes_total > 0 {
                (event.depot_bytes_done as f64 / event.depot_bytes_total as f64).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let percent = (((event.completed_depots as f64) + depot_fraction) / total_depots
                * 100.0)
                .clamp(0.0, 100.0) as u32;
            let _ = progress_app.emit(
                "store-download-progress",
                DownloadProgressEvent {
                    app_id: progress_app_id.clone(),
                    completed_depots: event.completed_depots,
                    total_depots: event.total_depots,
                    depot_id: event.depot_id,
                    bytes_current: event.depot_bytes_done,
                    bytes_total: event.depot_bytes_total,
                    percent,
                },
            );
        };
        let cancel_ref = &cancel;
        let cancel_fn = || cancel_ref.load(Ordering::Relaxed);
        let outcome = service.store_download(&request, &http, &cancel_fn, &progress, &log);
        match &outcome {
            Ok(result) => {
                if let Some(download) = &result.download {
                    let success = download.failed_depots.is_empty();
                    show_notification(
                        &app,
                        notifications.download_finished(&game_label, success, &result.message),
                    );
                } else {
                    show_notification(&app, notifications.game_added(&game_label, &result.message));
                }
            }
            Err(err) => show_notification(
                &app,
                notifications.download_finished(&game_label, false, err),
            ),
        }
        outcome
    })
    .await
    .map_err(|err| format!("store download failed: {err}"))?;
    if let Ok(mut flags) = state.cancel_flags.lock() {
        flags.remove(&app_id);
    }
    result
}

#[tauri::command]
async fn store_status(state: State<'_, AppState>) -> Result<StoreStatus, String> {
    let store = state.store.clone();
    tauri::async_runtime::spawn_blocking(move || store.status())
        .await
        .map_err(|err| format!("store status failed: {err}"))
}

#[tauri::command]
async fn store_browse(
    state: State<'_, AppState>,
    app: AppHandle,
    request: StoreRequest,
) -> Result<StorePage, String> {
    let store = state.store.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("store-log", line.to_string());
        };
        store.browse(&request, &http, unix_now_secs(), &log)
    })
    .await
    .map_err(|err| format!("store browse failed: {err}"))?
}

#[tauri::command]
async fn lumacore_status(
    state: State<'_, AppState>,
    force: Option<bool>,
) -> Result<LumacoreStatus, String> {
    let service = lumacore_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        Ok(service.status(&http, force.unwrap_or(false), now_secs()))
    })
    .await
    .map_err(|err| format!("lumacore status failed: {err}"))?
}

#[tauri::command]
async fn lumacore_install(
    state: State<'_, AppState>,
    app: AppHandle,
    variant: Option<String>,
) -> Result<LumacoreResult, String> {
    let service = lumacore_service_snapshot(&state)?;
    let picked = variant.unwrap_or_else(|| "release".to_string());
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("lumacore-log", line.to_string());
        };
        Ok(service.install_lumacore(&picked, &http, &log))
    })
    .await
    .map_err(|err| format!("lumacore install failed: {err}"))?
}

#[tauri::command]
async fn lumacore_deactivate(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<LumacoreResult, String> {
    let service = lumacore_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("lumacore-log", line.to_string());
        };
        Ok(service.deactivate_lumacore(&log))
    })
    .await
    .map_err(|err| format!("lumacore deactivate failed: {err}"))?
}

#[tauri::command]
async fn lumacore_toggle_online_fix(
    state: State<'_, AppState>,
    app: AppHandle,
    app_id: String,
) -> Result<OnlineFixResult, String> {
    let service = lumacore_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("lumacore-log", line.to_string());
        };
        Ok(service.toggle_online_fix(&app_id, &log))
    })
    .await
    .map_err(|err| format!("lumacore online fix failed: {err}"))?
}

#[tauri::command]
fn lumacore_online_fix_status(state: State<'_, AppState>, app_id: String) -> Result<bool, String> {
    Ok(lumacore_service_snapshot(&state)?.online_fix_enabled(&app_id))
}

#[tauri::command]
fn lumacore_status_banner(state: State<'_, AppState>) -> Result<Option<String>, String> {
    Ok(lumacore_service_snapshot(&state)?.status_banner())
}

#[tauri::command]
async fn steam_downgrade_status(
    state: State<'_, AppState>,
    force: Option<bool>,
) -> Result<SteamDowngradeStatus, String> {
    let service = steam_downgrade_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        service.status(&http, force.unwrap_or(false))
    })
    .await
    .map_err(|err| format!("steam downgrade status failed: {err}"))?
}

#[tauri::command]
async fn steam_downgrade_apply(
    state: State<'_, AppState>,
    app: AppHandle,
    date: String,
) -> Result<ActionOutcome, String> {
    let service = steam_downgrade_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("steam-downgrade-log", line.to_string());
        };
        Ok(service.downgrade(&date, &log))
    })
    .await
    .map_err(|err| format!("steam downgrade failed: {err}"))?
}

#[tauri::command]
async fn steam_downgrade_restore(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<ActionOutcome, String> {
    let service = steam_downgrade_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("steam-downgrade-log", line.to_string());
        };
        Ok(service.restore_updates(&log))
    })
    .await
    .map_err(|err| format!("steam downgrade restore failed: {err}"))?
}

#[tauri::command]
async fn store_cover(state: State<'_, AppState>, app_id: i64) -> Result<String, String> {
    let store = state.store.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        Ok(store.cover_url(app_id, &http))
    })
    .await
    .map_err(|err| format!("store cover failed: {err}"))?
}

#[tauri::command]
async fn store_refresh_metadata(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<StoreStatus, String> {
    let store = state.store.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("store-log", line.to_string());
        };
        Ok(store.refresh_metadata(&http, unix_now_secs(), &log))
    })
    .await
    .map_err(|err| format!("store metadata refresh failed: {err}"))?
}

#[tauri::command]
async fn store_connect(
    state: State<'_, AppState>,
    app: AppHandle,
    key: String,
) -> Result<StoreStatus, String> {
    let store = state.store.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("store-log", line.to_string());
        };
        store.connect_hubcap(&key, &http, &log)
    })
    .await
    .map_err(|err| format!("store connect failed: {err}"))?
}

#[tauri::command]
fn store_disconnect(state: State<'_, AppState>) -> Result<StoreStatus, String> {
    state.store.disconnect_hubcap()
}

#[tauri::command]
fn take_launch_request(state: State<'_, AppState>) -> Result<Option<LaunchRequest>, String> {
    state
        .launch
        .lock()
        .map(|mut guard| guard.take())
        .map_err(|_| "launch state lock poisoned".to_string())
}

#[tauri::command]
fn i18n_languages(state: State<'_, AppState>) -> Vec<LanguageOption> {
    state.locales.languages()
}

#[tauri::command]
fn i18n_bundle(
    state: State<'_, AppState>,
    language: Option<String>,
) -> Result<LocaleBundle, String> {
    let requested = language
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            state
                .settings
                .get_value("language")
                .unwrap_or_else(|_| "Auto".to_string())
        });
    Ok(state.locales.bundle(&requested))
}

#[tauri::command]
fn uri_protocol_status(state: State<'_, AppState>) -> Result<UriStatus, String> {
    Ok(state.shell.uri_status())
}

#[tauri::command]
fn register_uri_protocol(state: State<'_, AppState>) -> Result<UriStatus, String> {
    let exe =
        std::env::current_exe().map_err(|err| format!("could not locate executable: {err}"))?;
    state.shell.register_uri(&exe.display().to_string())
}

#[tauri::command]
fn unregister_uri_protocol(state: State<'_, AppState>) -> Result<UriStatus, String> {
    state.shell.unregister_uri()
}

#[tauri::command]
async fn app_update_check() -> Result<AppUpdateStatus, String> {
    let version = env!("CARGO_PKG_VERSION").to_string();
    tauri::async_runtime::spawn_blocking(move || ShellService::new().check_app_update(&version))
        .await
        .map_err(|err| format!("update check failed: {err}"))?
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        return Err("only http(s) URLs are allowed".to_string());
    }
    open_in_browser(trimmed)
}

#[tauri::command]
fn open_release_page(url: String) -> Result<(), String> {
    if !ShellService::is_release_url(&url) {
        return Err("invalid release URL".to_string());
    }
    open_in_browser(url.trim())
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

fn focus_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn show_notification(app: &AppHandle, notification: Option<DesktopNotification>) {
    let Some(notification) = notification else {
        return;
    };
    if let Err(err) = app
        .notification()
        .builder()
        .title(notification.title)
        .body(notification.body)
        .show()
    {
        eprintln!("[notifications] could not show notification: {err}");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrayMenuAction {
    Show,
    Quit,
    Recent(usize),
    Ignore,
}

fn parse_tray_menu_action(id: &str) -> TrayMenuAction {
    match id {
        "tray-show" => TrayMenuAction::Show,
        "tray-quit" => TrayMenuAction::Quit,
        _ => id
            .strip_prefix("tray-recent-")
            .and_then(|raw| raw.parse::<usize>().ok())
            .map(TrayMenuAction::Recent)
            .unwrap_or(TrayMenuAction::Ignore),
    }
}

fn setup_tray(app: &mut tauri::App) -> tauri::Result<()> {
    let data_dir = app.state::<AppState>().data_dir.clone();
    let show_item = MenuItemBuilder::with_id("tray-show", "Show SteaMidra").build(app)?;
    let quit_item = MenuItemBuilder::with_id("tray-quit", "Quit SteaMidra").build(app)?;
    let mut recent_menu = SubmenuBuilder::new(app, "Recent Games");
    let recent = RecentFiles::open(data_dir.join("recent_files.json"))
        .ok()
        .and_then(|files| files.get_all().ok())
        .unwrap_or_default();
    if recent.is_empty() {
        let none = MenuItemBuilder::with_id("tray-recent-none", "(none)")
            .enabled(false)
            .build(app)?;
        recent_menu = recent_menu.item(&none);
    } else {
        for (index, path) in recent.into_iter().take(5).enumerate() {
            let label = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("Recent file")
                .to_string();
            let item =
                MenuItemBuilder::with_id(format!("tray-recent-{index}"), label).build(app)?;
            recent_menu = recent_menu.item(&item);
        }
    }
    let recent_submenu = recent_menu.build()?;
    let separator = PredefinedMenuItem::separator(app)?;
    let separator_after_recent = PredefinedMenuItem::separator(app)?;
    let menu = MenuBuilder::new(app)
        .item(&show_item)
        .item(&separator)
        .item(&recent_submenu)
        .item(&separator_after_recent)
        .item(&quit_item)
        .build()?;
    let mut builder = TrayIconBuilder::with_id("main-tray")
        .tooltip("SteaMidra")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(
            |app, event| match parse_tray_menu_action(event.id().as_ref()) {
                TrayMenuAction::Show => focus_main_window(app),
                TrayMenuAction::Quit => {
                    if let Some(state) = app.try_state::<AppState>() {
                        state.quitting.store(true, Ordering::SeqCst);
                    }
                    app.exit(0);
                }
                TrayMenuAction::Recent(index) => {
                    let Some(state) = app.try_state::<AppState>() else {
                        return;
                    };
                    let recent = RecentFiles::open(state.data_dir.join("recent_files.json"))
                        .ok()
                        .and_then(|files| files.get_all().ok())
                        .unwrap_or_default();
                    if let Some(path) = recent.into_iter().take(5).nth(index) {
                        deliver_launch_request(
                            app,
                            LaunchRequest::File {
                                path: path.display().to_string(),
                            },
                        );
                    }
                }
                TrayMenuAction::Ignore => {}
            },
        )
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                focus_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn deliver_launch_request(app: &AppHandle, request: LaunchRequest) {
    if let Some(state) = app.try_state::<AppState>()
        && let Ok(mut guard) = state.launch.lock()
    {
        *guard = Some(request.clone());
    }
    let _ = app.emit("launch-request", &request);
    focus_main_window(app);
}

#[tauri::command]
fn open_steam_url(kind: String, app_id: String) -> Result<String, String> {
    let url = UtilityService::steam_uri(&kind, &app_id)?;
    open_in_browser(&url)?;
    Ok(url)
}

#[tauri::command]
fn applist_ids(state: State<'_, AppState>) -> Result<Vec<i64>, String> {
    Ok(utility_service_snapshot(&state)?.applist_ids())
}

#[tauri::command]
fn applist_add(state: State<'_, AppState>, raw: String) -> Result<AppListResult, String> {
    Ok(utility_service_snapshot(&state)?.add_applist_ids(&raw))
}

#[tauri::command]
fn legacy_data_candidates(state: State<'_, AppState>) -> Result<Vec<LegacyDataCandidate>, String> {
    Ok(state.settings.legacy_data_candidates())
}

#[tauri::command]
fn import_legacy_data(
    state: State<'_, AppState>,
    source: String,
    overwrite: Option<bool>,
) -> Result<LegacyImportReport, String> {
    state
        .settings
        .import_legacy_data(Path::new(source.trim()), overwrite.unwrap_or(false))
}

#[tauri::command]
fn provider_cache_status(state: State<'_, AppState>) -> Result<ProviderCacheStatus, String> {
    Ok(utility_service_snapshot(&state)?.provider_cache_status(unix_now_secs()))
}

#[tauri::command]
fn check_lua_folder_migration(state: State<'_, AppState>) -> Result<LuaMigrationCheck, String> {
    Ok(utility_service_snapshot(&state)?.check_lua_folder_migration())
}

#[tauri::command]
fn migrate_lua_folder(
    state: State<'_, AppState>,
    files: Vec<String>,
) -> Result<LuaMigrationResult, String> {
    Ok(utility_service_snapshot(&state)?.migrate_lua_folder(&files))
}

#[tauri::command]
fn lua_folder_migration_dismiss(
    state: State<'_, AppState>,
    files: Vec<String>,
) -> Result<Vec<String>, String> {
    Ok(utility_service_snapshot(&state)?.lua_folder_migration_dismiss(&files))
}

#[tauri::command]
fn applist_remove(state: State<'_, AppState>, raw: String) -> Result<AppListResult, String> {
    Ok(utility_service_snapshot(&state)?.remove_applist_ids(&raw))
}

#[tauri::command]
fn update_manifests_games(state: State<'_, AppState>) -> Result<Vec<AppListGame>, String> {
    let service = service_snapshot(&state)?;
    Ok(AddGameService::new(&service.steam_path, &state.data_dir).applist_games())
}

#[tauri::command]
fn steam_updates_status(state: State<'_, AppState>) -> Result<String, String> {
    Ok(utility_service_snapshot(&state)?.steam_updates_state())
}

#[tauri::command]
fn steam_updates_set(state: State<'_, AppState>, blocked: bool) -> Result<String, String> {
    utility_service_snapshot(&state)?.set_steam_updates(blocked)
}

#[tauri::command]
fn vdf_depot_keys(
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<Vec<VdfDepotKey>, String> {
    let service = utility_service_snapshot(&state)?;
    service.list_vdf_depot_keys(path.as_deref().map(Path::new))
}

#[tauri::command]
fn let_updates_status(state: State<'_, AppState>, app_id: i64) -> Result<bool, String> {
    Ok(utility_service_snapshot(&state)?.let_updates_enabled(app_id))
}

#[tauri::command]
fn let_updates_set(
    state: State<'_, AppState>,
    app_id: i64,
    enabled: bool,
) -> Result<ActionOutcome, String> {
    Ok(utility_service_snapshot(&state)?.set_let_updates(app_id, enabled))
}

#[tauri::command]
fn let_updates_games(state: State<'_, AppState>) -> Result<LetUpdatesList, String> {
    Ok(utility_service_snapshot(&state)?.let_updates_games())
}

#[tauri::command]
fn let_updates_apply(
    state: State<'_, AppState>,
    allow_updates: Vec<String>,
) -> Result<LetUpdatesApplyResult, String> {
    Ok(utility_service_snapshot(&state)?.apply_let_updates(&allow_updates))
}

#[tauri::command]
fn let_updates_add_game(
    state: State<'_, AppState>,
    app_id: String,
) -> Result<LetUpdatesApplyResult, String> {
    let trimmed = app_id.trim();
    if trimmed.is_empty() || !trimmed.chars().all(|ch| ch.is_ascii_digit()) {
        return Err("App ID must be numeric".to_string());
    }
    Ok(utility_service_snapshot(&state)?.add_let_updates_game(trimmed))
}

#[tauri::command]
fn let_updates_helper(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<LetUpdatesHelperResult, String> {
    Ok(utility_service_snapshot(&state)?.set_let_updates_helper(enabled))
}

#[tauri::command]
async fn restart_steam(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<ActionOutcome, String> {
    let service = utility_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("utility-log", line.to_string());
        };
        Ok(service.restart_steam(&log))
    })
    .await
    .map_err(|err| format!("restart steam failed: {err}"))?
}

#[tauri::command]
fn provider_preview(state: State<'_, AppState>) -> Result<ProviderPreview, String> {
    Ok(utility_service_snapshot(&state)?.provider_preview())
}

#[tauri::command]
async fn provider_update(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<ActionOutcome, String> {
    let service = utility_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("utility-log", line.to_string());
        };
        Ok(service.provider_update(&http, unix_now_secs(), &log))
    })
    .await
    .map_err(|err| format!("provider update failed: {err}"))?
}

#[tauri::command]
async fn provider_submit(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<ActionOutcome, String> {
    let service = utility_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("utility-log", line.to_string());
        };
        Ok(service.provider_submit(&http, &log))
    })
    .await
    .map_err(|err| format!("provider submit failed: {err}"))?
}

#[tauri::command]
fn provider_reset(state: State<'_, AppState>) -> Result<ActionOutcome, String> {
    Ok(utility_service_snapshot(&state)?.provider_reset())
}

#[tauri::command]
fn recent_files(state: State<'_, AppState>) -> Result<Vec<String>, String> {
    Ok(utility_service_snapshot(&state)?.recent_files())
}

#[tauri::command]
fn recent_files_clear(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(utility_service_snapshot(&state)?.clear_recent_files())
}

#[tauri::command]
fn batch_scan_folder(path: String) -> Vec<String> {
    AddGameService::scan_import_folder(Path::new(&path))
        .into_iter()
        .map(|file| file.display().to_string())
        .collect()
}

#[tauri::command]
async fn batch_import(
    state: State<'_, AppState>,
    app: AppHandle,
    files: Vec<String>,
) -> Result<BatchImportReport, String> {
    let service = service_snapshot(&state)?;
    let add_service = AddGameService::new(&service.steam_path, &state.data_dir);
    let paths: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("batch-log", line.to_string());
        };
        Ok(add_service.batch_import_files(&paths, &http, &log))
    })
    .await
    .map_err(|err| format!("batch import failed: {err}"))?
}

#[tauri::command]
async fn update_manifests(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<ManifestUpdateReport, String> {
    let service = service_snapshot(&state)?;
    let add_service = AddGameService::new(&service.steam_path, &state.data_dir);
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("utility-log", line.to_string());
        };
        Ok(add_service.update_manifests(&http, &log))
    })
    .await
    .map_err(|err| format!("manifest update failed: {err}"))?
}

#[tauri::command]
fn create_start_menu_entry(
    state: State<'_, AppState>,
    app_id: String,
    game_name: String,
) -> Result<ActionOutcome, String> {
    Ok(utility_service_snapshot(&state)?.create_start_menu_entry(&app_id, &game_name))
}

#[tauri::command]
fn context_menu_install(state: State<'_, AppState>) -> Result<ActionOutcome, String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let result = utility_service_snapshot(&state)?.install_context_menu(&exe);
    Ok(ActionOutcome {
        ok: result.is_ok(),
        message: result.unwrap_or_else(|err| err),
    })
}

#[tauri::command]
fn context_menu_uninstall(state: State<'_, AppState>) -> Result<ActionOutcome, String> {
    let result = utility_service_snapshot(&state)?.uninstall_context_menu();
    Ok(ActionOutcome {
        ok: result.is_ok(),
        message: result.unwrap_or_else(|err| err),
    })
}

#[tauri::command]
fn tools_linux_enable_safe_mode(state: State<'_, AppState>) -> Result<ActionOutcome, String> {
    match tools_service_snapshot(&state)?.linux_enable_deck_safe_mode() {
        Ok(changed) => Ok(ActionOutcome {
            ok: true,
            message: if changed {
                "SafeMode enabled in SLSsteam config.".to_string()
            } else {
                "SafeMode already enabled.".to_string()
            },
        }),
        Err(err) => Ok(ActionOutcome {
            ok: false,
            message: err,
        }),
    }
}

#[tauri::command]
fn settings_set_custom_background(
    state: State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    state.settings.set_custom_background(Path::new(path.trim()))
}

#[tauri::command]
fn settings_clear_custom_background(state: State<'_, AppState>) -> Result<(), String> {
    state.settings.clear_custom_background()
}

#[tauri::command]
fn fix_gse_identity(state: State<'_, AppState>) -> Result<GseIdentity, String> {
    Ok(fix_service_snapshot(&state)?.gse_identity())
}

#[tauri::command]
fn settings_global_avatar(state: State<'_, AppState>) -> Result<String, String> {
    Ok(fix_service_snapshot(&state)?.global_avatar_data_url())
}

#[tauri::command]
fn settings_set_global_avatar(state: State<'_, AppState>, path: String) -> Result<(), String> {
    fix_service_snapshot(&state)?.set_global_avatar(Path::new(path.trim()))
}

#[tauri::command]
async fn settings_test_ryuu_key(
    state: State<'_, AppState>,
    premium: Option<bool>,
) -> Result<ApiKeyTestResult, String> {
    let service = utility_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let http = ReqwestClient::new()
            .map_err(|err| format!("could not initialize HTTP client: {err}"))?;
        Ok(service.test_ryuu_key(&http, premium.unwrap_or(false)))
    })
    .await
    .map_err(|err| format!("Ryuu key test failed: {err}"))?
}

#[tauri::command]
fn ryuu_session_status(state: State<'_, AppState>) -> Result<RyuuSessionStatus, String> {
    Ok(utility_service_snapshot(&state)?.ryuu_session_status())
}

#[tauri::command]
async fn ryuu_discord_login(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("ryuu-login") {
        let _ = existing.set_focus();
        return Ok(());
    }
    let service = service_snapshot(&state)?;
    let steam_path = service.steam_path;
    let data_dir = state.data_dir.clone();
    let login_url: tauri::Url = "https://generator.ryuu.lol/login/discord"
        .parse()
        .map_err(|err| format!("invalid Ryuu login URL: {err}"))?;
    WebviewWindowBuilder::new(&app, "ryuu-login", WebviewUrl::External(login_url))
        .title("Ryuu's Manifests - Discord Login")
        .inner_size(1000.0, 820.0)
        .min_inner_size(720.0, 560.0)
        .build()
        .map_err(|err| format!("could not open Ryuu login window: {err}"))?;
    let handle = app.clone();
    std::thread::spawn(move || {
        let service = UtilityService::new(steam_path, data_dir);
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let Some(window) = handle.get_webview_window("ryuu-login") else {
                let _ = handle.emit(
                    "ryuu-login",
                    RyuuLoginEvent {
                        ok: false,
                        message: "Ryuu login window closed.".to_string(),
                    },
                );
                break;
            };
            let url = window.url().ok();
            let Some(url) = url else {
                continue;
            };
            if url.host_str() != Some("generator.ryuu.lol") {
                continue;
            }
            if !is_ryuu_login_home(&url) {
                continue;
            }
            let Some(value) = window
                .cookies()
                .ok()
                .and_then(|cookies| ryuu_session_cookie(&cookies))
            else {
                continue;
            };
            if value.trim().is_empty() {
                continue;
            }
            let event = match service.save_ryuu_session(&value) {
                Ok(_) => RyuuLoginEvent {
                    ok: true,
                    message: "Ryuu Discord login saved.".to_string(),
                },
                Err(err) => RyuuLoginEvent {
                    ok: false,
                    message: err,
                },
            };
            let _ = handle.emit("ryuu-login", event);
            let _ = window.close();
            break;
        }
    });
    Ok(())
}

#[tauri::command]
fn ryuu_discord_logout(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RyuuSessionStatus, String> {
    if let Some(window) = app.get_webview_window("ryuu-login") {
        let _ = window.close();
    }
    utility_service_snapshot(&state)?.clear_ryuu_session()
}

#[tauri::command]
fn settings_export(
    state: State<'_, AppState>,
    path: Option<String>,
    include_sensitive: Option<bool>,
) -> Result<ActionOutcome, String> {
    let target = path
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| state.data_dir.join("settings_export.json"));
    let target = if target.extension().is_none() {
        target.with_extension("json")
    } else {
        target
    };
    let message = state
        .settings
        .export_settings(&target, include_sensitive.unwrap_or(false))?;
    Ok(ActionOutcome { ok: true, message })
}

#[tauri::command]
fn settings_import(state: State<'_, AppState>, path: String) -> Result<ActionOutcome, String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("Settings import path is required".to_string());
    }
    let message = state.settings.import_settings(Path::new(trimmed))?;
    Ok(ActionOutcome { ok: true, message })
}

#[tauri::command]
async fn tools_linux_patch_gaming_mode(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<(), String> {
    let service = tools_service_snapshot(&state)?;
    tauri::async_runtime::spawn_blocking(move || {
        let log_app = app.clone();
        let log = move |line: &str| {
            let _ = log_app.emit("tools-log", line.to_string());
        };
        service.linux_patch_gaming_mode(&log)
    })
    .await
    .map_err(|err| format!("gaming mode patch failed: {err}"))?
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let initial_request = parse_launch_args(&args);
    if forward_instance_message(
        INSTANCE_PORT,
        &initial_request.to_message(),
        std::time::Duration::from_millis(1000),
    ) {
        std::process::exit(0);
    }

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
    let queue = Arc::new(DownloadQueue::new(&data_dir));
    let root = detect_app_root();
    let locales = LocaleService::new(detect_locales_dir(&root));
    let store = StoreService::new(&data_dir, &root);
    let state = AppState {
        service: RwLock::new(service),
        settings,
        data_dir,
        root,
        cancel_flags: Mutex::new(HashMap::new()),
        queue,
        queue_running: Arc::new(AtomicBool::new(false)),
        quitting: AtomicBool::new(false),
        tray_hint_shown: AtomicBool::new(false),
        store,
        shell: ShellService::new(),
        locales,
        launch: Mutex::new(Some(initial_request)),
    };
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(state)
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            let tauri::WindowEvent::CloseRequested { api, .. } = event else {
                return;
            };
            let app = window.app_handle();
            let Some(state) = app.try_state::<AppState>() else {
                return;
            };
            if state.quitting.load(Ordering::SeqCst) {
                return;
            }
            let notifications = NotificationService::new(state.data_dir.clone());
            if notifications.close_to_tray() {
                api.prevent_close();
                let _ = window.hide();
                if !state.tray_hint_shown.swap(true, Ordering::SeqCst) {
                    show_notification(app, notifications.tray_hint());
                }
            }
        })
        .setup(|app| {
            setup_tray(app)?;
            let handle = app.handle().clone();
            let watcher_handle = app.handle().clone();
            std::thread::spawn(move || {
                let mut last_run = Some(std::time::Instant::now());
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                    let Some(state) = watcher_handle.try_state::<AppState>() else {
                        break;
                    };
                    let interval_minutes = state
                        .settings
                        .get_value("save_watcher_interval")
                        .ok()
                        .and_then(|value| value.trim().parse::<u64>().ok())
                        .unwrap_or(0);
                    if interval_minutes == 0 {
                        continue;
                    }
                    let config_raw = state
                        .settings
                        .get_value("last_backup_provider_config")
                        .unwrap_or_default();
                    if config_raw.trim().is_empty() {
                        continue;
                    }
                    if let Some(last) = last_run
                        && last.elapsed()
                            < std::time::Duration::from_secs(interval_minutes.saturating_mul(60))
                    {
                        continue;
                    }
                    last_run = Some(std::time::Instant::now());
                    let Ok(service) = service_snapshot(&state) else {
                        continue;
                    };
                    let cloud = CloudSavesService::new(
                        service.steam_path,
                        state.data_dir.clone(),
                        state.root.clone(),
                    );
                    let log_handle = watcher_handle.clone();
                    let log = move |line: &str| {
                        let _ = log_handle.emit("cloud-log", line.to_string());
                    };
                    match cloud.run_auto_backup(&log) {
                        Ok(result) => {
                            let _ = watcher_handle.emit("cloud-log", result.message);
                        }
                        Err(err) => {
                            let _ =
                                watcher_handle.emit("cloud-log", format!("[auto-backup] {err}"));
                        }
                    }
                }
            });
            match TcpInstanceTransport::bind(INSTANCE_PORT) {
                Ok(transport) => {
                    std::thread::spawn(move || {
                        let stop = || false;
                        let show_handle = handle.clone();
                        let on_show = move || {
                            deliver_launch_request(&show_handle, LaunchRequest::Show);
                        };
                        let file_handle = handle.clone();
                        let on_file = move |path: &str| {
                            deliver_launch_request(
                                &file_handle,
                                LaunchRequest::File {
                                    path: path.to_string(),
                                },
                            );
                        };
                        let uri_handle = handle.clone();
                        let on_uri = move |uri: &str| {
                            let request =
                                LaunchRequest::from_uri(uri).unwrap_or(LaunchRequest::Show);
                            deliver_launch_request(&uri_handle, request);
                        };
                        serve_instance_messages_with_uri(
                            &transport,
                            &stop,
                            &on_show,
                            Some(&on_file),
                            Some(&on_uri),
                        );
                    });
                }
                Err(err) => eprintln!("single-instance listener unavailable: {err}"),
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            scan_library_local,
            scan_library,
            get_disk_usage,
            get_cover,
            remove_game,
            open_folder,
            add_game,
            cancel_download,
            fix_game,
            restore_fix,
            check_drm,
            check_dlc,
            crack_fix_candidates,
            crack_fix_info,
            apply_crack_fix,
            multiplayer_fix,
            fix_unpack_steamstub,
            fix_steamauto,
            lure_fix_acf,
            check_game_update,
            queue_state,
            queue_enqueue,
            queue_enqueue_many,
            queue_pause_all,
            queue_resume_all,
            queue_pause_item,
            queue_resume_item,
            queue_cancel_item,
            queue_retry_item,
            queue_remove_item,
            queue_clear_finished,
            queue_requeue_interrupted,
            queue_run,
            download_history,
            download_history_clear,
            tools_dlc_status,
            tools_dlc_install,
            tools_dlc_uninstall,
            tools_linux_status,
            tools_linux_setup,
            tools_linux_fix_hash,
            tools_linux_set_updates,
            tools_linux_fix_permissions,
            tools_linux_repair_flat_files,
            tools_linux_patch_gaming_mode,
            tools_linux_enable_safe_mode,
            settings_export,
            settings_import,
            settings_set_custom_background,
            settings_clear_custom_background,
            settings_global_avatar,
            settings_set_global_avatar,
            fix_gse_identity,
            settings_test_ryuu_key,
            ryuu_session_status,
            ryuu_discord_login,
            ryuu_discord_logout,
            cloud_status,
            cloud_accounts,
            cloud_scan_locations,
            cloud_backup_locations,
            cloud_scan_backup_root,
            cloud_restore_entry,
            cloud_set_custom_path,
            cloud_drive_authorize,
            cloud_drive_disconnect,
            cloud_rclone_list_remotes,
            cloud_rclone_test_remote,
            cloud_rclone_open_config,
            cloud_auto_backup_settings,
            cloud_save_auto_backup,
            cloud_run_auto_backup,
            older_version,
            older_import_html,
            open_older_version_steamdb,
            lumacore_status,
            lumacore_install,
            lumacore_deactivate,
            lumacore_toggle_online_fix,
            lumacore_online_fix_status,
            lumacore_status_banner,
            steam_downgrade_status,
            steam_downgrade_apply,
            steam_downgrade_restore,
            store_status,
            store_browse,
            store_cover,
            store_app_depots,
            store_game_platforms,
            store_game_branches,
            ryuu_request_branch,
            store_depot_filetree,
            store_download,
            store_refresh_metadata,
            store_connect,
            store_disconnect,
            open_steam_url,
            applist_ids,
            applist_add,
            applist_remove,
            legacy_data_candidates,
            import_legacy_data,
            provider_cache_status,
            check_lua_folder_migration,
            migrate_lua_folder,
            lua_folder_migration_dismiss,
            update_manifests_games,
            steam_updates_status,
            steam_updates_set,
            vdf_depot_keys,
            let_updates_status,
            let_updates_set,
            let_updates_games,
            let_updates_apply,
            let_updates_add_game,
            let_updates_helper,
            restart_steam,
            provider_preview,
            provider_update,
            provider_submit,
            provider_reset,
            recent_files,
            recent_files_clear,
            batch_scan_folder,
            batch_import,
            update_manifests,
            create_start_menu_entry,
            context_menu_install,
            context_menu_uninstall,
            take_launch_request,
            i18n_languages,
            i18n_bundle,
            uri_protocol_status,
            register_uri_protocol,
            unregister_uri_protocol,
            app_update_check,
            open_external_url,
            open_release_page,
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

#[cfg(test)]
mod tests {
    use super::{
        TrayMenuAction, is_ryuu_login_home, parse_tray_menu_action, resolve_app_root,
        ryuu_session_cookie,
    };
    use std::fs;
    use std::path::{Path, PathBuf};

    fn temp_root(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "steamidra-root-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn app_root_detection_handles_packaged_layouts() {
        let root = temp_root("layouts");
        let override_root = root.join("override");
        assert_eq!(
            resolve_app_root(Some(override_root.clone()), None, None, None),
            override_root
        );

        let project = root.join("project");
        fs::create_dir_all(project.join("third_party")).unwrap();
        let nested = project.join("apps").join("desktop");
        fs::create_dir_all(&nested).unwrap();
        assert_eq!(
            resolve_app_root(None, Some(&nested), None, None),
            project.canonicalize().unwrap()
        );

        let install = root.join("install");
        fs::create_dir_all(install.join("third_party")).unwrap();
        let exe = install.join("steamidra.exe");
        fs::write(&exe, b"exe").unwrap();
        let empty_cwd = root.join("cwd");
        fs::create_dir_all(&empty_cwd).unwrap();
        assert_eq!(
            resolve_app_root(None, Some(&empty_cwd), Some(&exe), None),
            install.canonicalize().unwrap()
        );

        let appdir = root.join("AppDir");
        let lib_dir = appdir.join("usr").join("lib").join("steamidra");
        fs::create_dir_all(lib_dir.join("locales")).unwrap();
        let linux_exe = appdir.join("usr").join("bin").join("steamidra");
        fs::create_dir_all(linux_exe.parent().unwrap()).unwrap();
        fs::write(&linux_exe, b"exe").unwrap();
        assert_eq!(
            resolve_app_root(
                None,
                Some(&empty_cwd),
                Some(&linux_exe),
                Some(Path::new(&appdir))
            ),
            lib_dir.canonicalize().unwrap()
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ryuu_login_helpers_detect_home_and_cookie() {
        let home: tauri::Url = "https://generator.ryuu.lol/".parse().unwrap();
        let login: tauri::Url = "https://generator.ryuu.lol/login?error=oauth_failed"
            .parse()
            .unwrap();
        assert!(is_ryuu_login_home(&home));
        assert!(!is_ryuu_login_home(&login));

        let cookie = tauri::webview::Cookie::build(("session", "abc123"))
            .domain(".ryuu.lol")
            .build();
        let ignored = tauri::webview::Cookie::build(("other", "x"))
            .domain(".example.com")
            .build();
        assert_eq!(
            ryuu_session_cookie(&[ignored, cookie]),
            Some("abc123".to_string())
        );
        assert_eq!(ryuu_session_cookie(&[]), None);
    }

    #[test]
    fn tray_menu_actions_map_from_ids() {
        assert_eq!(parse_tray_menu_action("tray-show"), TrayMenuAction::Show);
        assert_eq!(parse_tray_menu_action("tray-quit"), TrayMenuAction::Quit);
        assert_eq!(
            parse_tray_menu_action("tray-recent-2"),
            TrayMenuAction::Recent(2)
        );
        assert_eq!(
            parse_tray_menu_action("tray-recent-none"),
            TrayMenuAction::Ignore
        );
        assert_eq!(parse_tray_menu_action("other"), TrayMenuAction::Ignore);
    }
}
