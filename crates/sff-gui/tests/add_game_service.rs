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

//! GUI add-game and download service integration tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use sff_core::download_plan::{DownloadDepotPlan, DownloadPlan};
use sff_core::game_content::{DepotContentDownloader, DepotContentRequest, PlanDownloadProgress};
use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_gui::{AddGameRequest, AddGameService, AddGameSource, DownloadHistoryService};

static COUNTER: AtomicU64 = AtomicU64::new(0);
const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("sff-gui-add-{label}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, text).unwrap();
}

fn seed_steam(steam: &Path) {
    write(
        &steam.join("config").join("config.vdf"),
        "\"InstallConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"depots\"\n\t\t\t\t{\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n",
    );
    write(
        &steam.join("config").join("libraryfolders.vdf"),
        &format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\"\n\t\t{{\n\t\t}}\n\t}}\n}}\n",
            steam.display()
        ),
    );
    write(&steam.join("depotcache").join("731_555.manifest"), "fake");
}

struct NoHttp;

impl HttpClient for NoHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        Err(HttpError::Request(format!("offline: {}", request.url)))
    }
}

struct FakeDownloader {
    bytes: u64,
}

impl DepotContentDownloader for FakeDownloader {
    fn download_depot(
        &self,
        request: &DepotContentRequest<'_>,
        log: &dyn Fn(&str),
    ) -> Result<u64, String> {
        let path = request
            .output_dir
            .join(format!("{}.bin", request.depot.depot_id));
        fs::write(path, b"data").unwrap();
        if let Some(progress) = request.on_progress {
            progress(self.bytes / 2, self.bytes);
            progress(self.bytes, self.bytes);
        }
        log(&format!("downloaded depot {}", request.depot.depot_id));
        Ok(self.bytes)
    }
}

struct RyuuSessionHttp {
    requests: Mutex<Vec<HttpRequest>>,
}

impl HttpClient for RyuuSessionHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        self.requests.lock().unwrap().push(request.clone());
        if request
            .url
            .starts_with("https://generator.ryuu.lol/api/download/730")
        {
            assert!(
                request
                    .headers
                    .iter()
                    .any(|(k, v)| k == "Cookie" && v == "session=SESSION123")
            );
            assert!(!request.headers.iter().any(|(k, _)| k == "X-Auth-Key"));
            return Ok(HttpResponse {
                status: 200,
                body: format!(
                    "addappid(730)
addappid(731, 0, \"{KEY}\")
"
                )
                .into_bytes(),
                headers: Vec::new(),
            });
        }
        Err(HttpError::Request(format!("unexpected {}", request.url)))
    }
}

fn ryuu_request(source: AddGameSource) -> AddGameRequest {
    AddGameRequest {
        app_id: "730".to_string(),
        game_name: Some("Ryuu Session Game".to_string()),
        source,
        library_path: None,
        build_id: Some("42".to_string()),
        manifest_overrides: BTreeMap::new(),
        pin_manifests: true,
        write_acf: true,
        use_hubcap: false,
        hubcap_key: None,
        manifesthub_key: None,
        download_content: false,
        use_cm: true,
        output_root: None,
    }
}

#[test]
fn add_game_service_uses_saved_ryuu_discord_session_when_key_is_empty() {
    let tmp = TempDir::new("ryuu-session");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    seed_steam(&steam);
    let settings = sff_gui::SettingsService::new(&data);
    settings.set_value("ryuu_session", "SESSION123").unwrap();
    let service = AddGameService::new(&steam, &data);
    let http = RyuuSessionHttp {
        requests: Mutex::new(Vec::new()),
    };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let request = ryuu_request(AddGameSource::Ryuu {
        key: String::new(),
        premium: false,
        branch: None,
        file_type: Some("lua".to_string()),
    });
    let result = service.add_game_with(&request, &http, &log).unwrap();
    assert!(result.lua_installed);
    assert_eq!(
        data.join("saved_lua").join("730.lua"),
        PathBuf::from(&result.lua_path)
    );
    let requests = http.requests.lock().unwrap();
    assert_eq!(requests.len(), 1, "requests: {requests:?}");
    assert!(requests[0].url.contains("file_type=lua"));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("Downloaded Lua for 730"))
    );

    let no_auth_data = tmp.path().join("no-auth-data");
    let no_auth = AddGameService::new(&steam, &no_auth_data);
    let err = no_auth.add_game_with(&request, &NoHttp, &log).unwrap_err();
    assert!(
        err.contains("Ryuu key or Discord login is not configured in Settings"),
        "err: {err}"
    );
}

#[test]
fn add_game_service_adds_local_lua_and_writes_plan() {
    let tmp = TempDir::new("metadata");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    seed_steam(&steam);
    let source = tmp.path().join("source.lua");
    write(
        &source,
        &format!("addappid(730)\naddappid(731, 0, \"{KEY}\")\n"),
    );
    let service = AddGameService::new(&steam, &data);
    let request = AddGameRequest {
        app_id: "730".to_string(),
        game_name: Some("Test Game".to_string()),
        source: AddGameSource::Local {
            path: source.display().to_string(),
        },
        library_path: None,
        build_id: Some("42".to_string()),
        manifest_overrides: BTreeMap::new(),
        pin_manifests: true,
        write_acf: true,
        use_hubcap: false,
        hubcap_key: None,
        manifesthub_key: None,
        download_content: true,
        use_cm: true,
        output_root: None,
    };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let result = service.add_game_with(&request, &NoHttp, &log).unwrap();
    assert!(result.lua_installed);
    assert_eq!(
        result.manifest_ids.get("731").map(String::as_str),
        Some("555")
    );
    assert_eq!(
        result.plan_path.as_deref(),
        Some(
            data.join("plans")
                .join("730.json")
                .to_string_lossy()
                .as_ref()
        )
    );
    assert!(result.download.is_none());
    assert!(data.join("plans").join("730.json").exists());
    assert!(!logs.borrow().is_empty());
}

#[test]
fn download_game_streams_progress_and_honors_cancel() {
    let tmp = TempDir::new("download");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    fs::create_dir_all(steam.join("steamapps").join("common")).unwrap();
    let plan = DownloadPlan {
        output_subdir: Some("Test Game".to_string()),
        depots: vec![
            DownloadDepotPlan {
                app_id: Some(730),
                depot_id: 731,
                manifest_gid: 555,
                depot_key_hex: KEY.to_string(),
                manifest_path: None,
                os_filter: "all".to_string(),
                include_dirs: Vec::new(),
                max_workers: 1,
                max_hosts: 1,
                throttle_rate: 0,
                cell_id: 0,
                max_servers: 1,
            },
            DownloadDepotPlan {
                app_id: Some(730),
                depot_id: 732,
                manifest_gid: 556,
                depot_key_hex: KEY.to_string(),
                manifest_path: None,
                os_filter: "all".to_string(),
                include_dirs: Vec::new(),
                max_workers: 1,
                max_hosts: 1,
                throttle_rate: 0,
                cell_id: 0,
                max_servers: 1,
            },
        ],
    };
    let plan_file = data.join("plans").join("730.json");
    fs::create_dir_all(plan_file.parent().unwrap()).unwrap();
    plan.save(&plan_file).unwrap();

    let service = AddGameService::new(&steam, &data);
    let downloader = FakeDownloader { bytes: 10 };
    let progress_log: Mutex<Vec<PlanDownloadProgress>> = Mutex::new(Vec::new());
    let log = |_line: &str| {};
    let cancel = || false;
    let progress = |event: PlanDownloadProgress| {
        progress_log.lock().unwrap().push(event);
    };
    let result = service
        .download_game_with_downloader("730", None, &downloader, &cancel, &progress, &log)
        .unwrap();
    assert_eq!(result.completed_depots, 2);
    assert_eq!(result.failed_depots.len(), 0);
    assert_eq!(result.downloaded_bytes, 20);
    let events = progress_log.lock().unwrap();
    assert!(
        events.iter().any(|event| {
            event.depot_id == 731 && event.depot_bytes_done == 5 && event.depot_bytes_total == 10
        }),
        "events: {events:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| event.completed_depots == 2 && event.total_depots == 2),
        "events: {events:?}"
    );
    drop(events);
    assert!(result.output_dir.ends_with("Test Game"));
    assert!(Path::new(&result.output_dir).join("731.bin").exists());
    assert!(Path::new(&result.output_dir).join("732.bin").exists());

    service
        .record_download_history("730", "Test Game", "native", Ok(&result))
        .unwrap();
    let history = DownloadHistoryService::new(&data).list();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].app_id, "730");
    assert_eq!(history[0].name, "Test Game");
    assert_eq!(history[0].status, "completed");
    assert_eq!(history[0].size, 20);
    assert_eq!(history[0].dest_path, result.output_dir);
    service
        .record_download_history("730", "Test Game", "native", Err("boom"))
        .unwrap();
    let history = DownloadHistoryService::new(&data).list();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].status, "failed");
    assert_eq!(history[0].error, "boom");

    let canceled = AtomicBool::new(true);
    let cancel = || canceled.load(Ordering::Relaxed);
    let err = service
        .download_game_with_downloader("730", None, &downloader, &cancel, &|_| {}, &log)
        .unwrap_err();
    assert!(err.contains("canceled"), "err: {err}");

    let cancel_mid = AtomicBool::new(false);
    let cancel_mid_fn = || cancel_mid.load(Ordering::Relaxed);
    let on_chunk = |event: PlanDownloadProgress| {
        if event.depot_id == 731 && event.depot_bytes_done == 5 {
            cancel_mid.store(true, Ordering::Relaxed);
        }
    };
    let cancel_root = tmp.path().join("cancel_out");
    let err = service
        .download_game_with_downloader(
            "730",
            Some(&cancel_root),
            &downloader,
            &cancel_mid_fn,
            &on_chunk,
            &log,
        )
        .unwrap_err();
    assert!(err.contains("canceled"), "err: {err}");
    assert!(cancel_root.join("Test Game").join("731.bin").exists());
    assert!(!cancel_root.join("Test Game").join("732.bin").exists());
}

#[test]
fn add_game_service_scans_and_batch_imports_files() {
    let tmp = TempDir::new("batch");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    seed_steam(&steam);
    let folder = tmp.path().join("import");
    let lua = folder.join("nested").join("source.lua");
    write(
        &lua,
        &format!("addappid(730)\naddappid(731, 0, \"{KEY}\")\n"),
    );
    write(&folder.join("ignore.txt"), "not imported");
    let manifest = folder.join("732_556.manifest");
    fs::write(&manifest, [0x27, 0x44, 0x56, 0x01, 0, 0, 0, 0]).unwrap();

    let scanned = AddGameService::scan_import_folder(&folder);
    assert_eq!(scanned, vec![manifest.clone(), lua.clone()]);

    let service = AddGameService::new(&steam, &data);
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let report = service.batch_import_files(&scanned, &NoHttp, &log);
    assert_eq!(report.total, 2);
    assert_eq!(report.failed.len(), 0, "failed: {:?}", report.failed);
    assert_eq!(report.succeeded.len(), 2);
    assert_eq!(report.succeeded[0].app_id, "732");
    assert_eq!(report.succeeded[1].app_id, "730");
    assert!(steam.join("depotcache").join("732_556.manifest").exists());
    assert!(data.join("saved_lua").join("730.lua").exists());
    assert!(
        data.join("recent_files.json").exists(),
        "batch import should record recent files"
    );

    let unsupported = tmp.path().join("bad.txt");
    fs::write(&unsupported, "x").unwrap();
    let mixed = service.batch_import_files(
        &[tmp.path().join("missing.lua"), unsupported],
        &NoHttp,
        &log,
    );
    assert_eq!(mixed.total, 2);
    assert!(mixed.succeeded.is_empty());
    assert_eq!(mixed.failed.len(), 2);
    assert!(mixed.failed[0].error.contains("File not found"));
    assert!(mixed.failed[1].error.contains("unsupported file type"));
}

fn write_installed_acf(steam: &Path, app_id: &str, name: &str) {
    write(
        &steam
            .join("steamapps")
            .join(format!("appmanifest_{app_id}.acf")),
        &format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"name\"\t\t\"{name}\"\n\t\"installdir\"\t\t\"{name}\"\n}}\n"
        ),
    );
    fs::create_dir_all(steam.join("steamapps").join("common").join(name)).unwrap();
}

#[test]
fn add_game_service_update_manifests_skips_missing_excluded_and_reports_failures() {
    let tmp = TempDir::new("update-manifests");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    seed_steam(&steam);
    for (id, name) in [
        ("730", "Game A"),
        ("731", "Game B"),
        ("732", "Game C"),
        ("733", "Game D"),
        ("734", "Game E"),
    ] {
        write_installed_acf(&steam, id, name);
    }
    sff_core::lumacore::add_ids(&steam, &[730, 731, 732, 734]);
    for id in ["730", "732", "734"] {
        write(
            &data.join("saved_lua").join(format!("{id}.lua")),
            "addappid(1)\n",
        );
    }
    sff_gui::SettingsService::new(&data)
        .set_value("manifest_update_excludes", "732")
        .unwrap();
    let service = AddGameService::new(&steam, &data);
    let games = service.applist_games();
    assert_eq!(
        games
            .iter()
            .map(|game| game.app_id.as_str())
            .collect::<Vec<_>>(),
        vec!["730", "732", "734"]
    );
    assert_eq!(games[0].name, "Game A");
    let calls = RefCell::new(Vec::new());
    let updater = |app_id: &str, saved: &Path| -> Result<(), String> {
        assert!(saved.exists(), "saved lua missing for {app_id}");
        calls.borrow_mut().push(app_id.to_string());
        if app_id == "734" {
            Err("boom".to_string())
        } else {
            Ok(())
        }
    };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let report = service.update_manifests_with(&updater, &log);
    assert_eq!(report.updated, 1);
    assert_eq!(report.skipped, 2);
    assert_eq!(report.failed.len(), 1);
    assert!(report.failed[0].error.contains("boom"));
    assert_eq!(calls.borrow().as_slice(), ["730", "734"]);
    let lines = logs.borrow();
    assert!(lines.iter().any(|line| line.contains("no saved Lua")));
    assert!(lines.iter().any(|line| line.contains("excluded")));
    assert!(lines.iter().any(|line| line.contains("Done: 1 updated")));
}

struct UpdateProvider {
    app: serde_json::Value,
}

impl sff_core::resolve::AppInfoProvider for UpdateProvider {
    fn apps_info(&self, app_ids: &[u64]) -> std::collections::HashMap<u64, serde_json::Value> {
        app_ids.iter().map(|id| (*id, self.app.clone())).collect()
    }

    fn app_info(&self, _app_id: u64) -> Option<serde_json::Value> {
        Some(self.app.clone())
    }
}

#[test]
fn add_game_service_check_game_update_handles_up_to_date_and_acf_only() {
    let tmp = TempDir::new("check-update");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    seed_steam(&steam);
    write(
        &steam.join("steamapps").join("appmanifest_730.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"name\"\t\t\"Game A\"\n\t\"installdir\"\t\t\"Game A\"\n\t\"buildid\"\t\t\"123\"\n\t\"InstalledDepots\"\n\t{\n\t\t\"731\"\n\t\t{\n\t\t\t\"manifest\"\t\t\"444\"\n\t\t\t\"size\"\t\t\"10\"\n\t\t}\n\t}\n}\n",
    );
    write(
        &steam.join("steamapps").join("appmanifest_731.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\t\"731\"\n\t\"name\"\t\t\"Game B\"\n\t\"installdir\"\t\t\"Game B\"\n\t\"buildid\"\t\t\"999\"\n}\n",
    );
    let provider = UpdateProvider {
        app: serde_json::json!({
            "depots": {
                "branches": {"public": {"buildid": "999"}},
                "731": {"manifests": {"public": {"gid": "555"}}}
            }
        }),
    };
    let service = AddGameService::new(&steam, &data);
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let result = service
        .check_game_update_with_provider("730", &provider, &NoHttp, &log)
        .unwrap();
    assert!(result.found);
    assert!(result.updated);
    assert!(result.acf_only);
    assert!(!result.up_to_date);
    assert_eq!(result.installed_buildid, "123");
    assert_eq!(result.cm_buildid, "999");
    assert_eq!(result.depots_patched, 1);
    assert!(result.message.contains("Patched ACF to build 999"));
    let text = fs::read_to_string(steam.join("steamapps").join("appmanifest_730.acf")).unwrap();
    let acf = sff_core::acf::Acf::parse(&text).unwrap();
    assert_eq!(acf.installed_depots(), vec![("731", "555")]);
    assert!(!acf.needs_update());

    let current = service
        .check_game_update_with_provider("731", &provider, &NoHttp, &log)
        .unwrap();
    assert!(current.up_to_date);
    assert!(!current.updated);
    assert_eq!(current.message, "Already up to date (build 999)");

    let missing = service
        .check_game_update_with_provider("999", &provider, &NoHttp, &log)
        .unwrap_err();
    assert!(missing.contains("ACF not found"), "err: {missing}");
    let invalid = service
        .check_game_update_with_provider("abc", &provider, &NoHttp, &log)
        .unwrap_err();
    assert!(invalid.contains("invalid app id"), "err: {invalid}");
}
