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
use sff_gui::{AddGameRequest, AddGameService, AddGameSource};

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
