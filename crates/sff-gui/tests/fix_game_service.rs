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

//! GUI fix-game, DRM, DLC and support-tool service tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};
use sff_core::cache::ApiCache;
use sff_core::crack_fix::CRACK_JSON_URL;
use sff_core::fix_game_service::{EmuMode, FixGameBackend, STEAM_STORE_API};
use sff_core::goldberg_applier::GoldbergApplier;
use sff_core::goldberg_updater::GoldbergUpdater;
use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_core::online_fix::{ONLINE_FIX_BASE_URL, direct_search_url};
use sff_core::resolve::AppInfoProvider;
use sff_core::steamauto::SteamautoOutput;
use sff_gui::{
    CrackFixRequest, FixGameRequest, FixService, MultiplayerFixRequest, SteamAutoRequest,
    check_drm_message,
};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("sff-gui-fix-{label}-{}-{id}", std::process::id()));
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

fn write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

struct FakeHttp {
    routes: HashMap<String, (u16, String)>,
    requests: Mutex<Vec<String>>,
}

impl FakeHttp {
    fn new() -> FakeHttp {
        FakeHttp {
            routes: HashMap::new(),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn route(mut self, url: &str, status: u16, body: impl Into<String>) -> FakeHttp {
        self.routes.insert(url.to_string(), (status, body.into()));
        self
    }
}

impl HttpClient for FakeHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        self.requests.lock().unwrap().push(request.url.clone());
        match self.routes.get(&request.url) {
            Some((status, body)) => Ok(HttpResponse {
                status: *status,
                headers: Vec::new(),
                body: body.clone().into_bytes(),
            }),
            None => Err(HttpError::Request(format!("offline: {}", request.url))),
        }
    }
}

struct NoHttp;

impl HttpClient for NoHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        Err(HttpError::Request(format!("offline: {}", request.url)))
    }
}

#[derive(Default)]
struct RecordingBackend {
    calls: RefCell<Vec<String>>,
    applied_modes: RefCell<Vec<String>>,
    unpacked: usize,
}

impl FixGameBackend for RecordingBackend {
    fn update_goldberg(
        &self,
        _updater: &GoldbergUpdater,
        _http: &dyn HttpClient,
        _third_party_root: &Path,
        _linux_native: bool,
        _log: &dyn Fn(&str),
    ) -> bool {
        self.calls.borrow_mut().push("update_goldberg".to_string());
        true
    }

    fn generate_gse_config(
        &self,
        _app_id: i64,
        _game_dir: &Path,
        _auth_mode: &str,
        _username: &str,
        _password: &str,
        _log: &dyn Fn(&str),
    ) -> bool {
        self.calls
            .borrow_mut()
            .push("generate_gse_config".to_string());
        true
    }

    fn unpack_steamstub(
        &self,
        _cache: &sff_core::fix_game_cache::FixGameCache,
        _game_dir: &Path,
        _experimental: bool,
        _log: &dyn Fn(&str),
    ) -> Option<usize> {
        self.calls.borrow_mut().push("unpack_steamstub".to_string());
        Some(self.unpacked)
    }

    fn close_processes(&self, _game_dir: &Path, _log: &dyn Fn(&str)) {
        self.calls.borrow_mut().push("close_processes".to_string());
    }

    fn apply_emulator(
        &self,
        _applier: &GoldbergApplier,
        _game_dir: &Path,
        _app_id: i64,
        mode: EmuMode,
        _linux_native: bool,
        _log: &dyn Fn(&str),
    ) -> (bool, String) {
        self.calls.borrow_mut().push("apply_emulator".to_string());
        self.applied_modes
            .borrow_mut()
            .push(mode.as_str().to_string());
        (true, "Goldberg applied by fake backend".to_string())
    }
}

struct FakeProvider {
    parent: Value,
    apps: HashMap<u64, Value>,
}

impl AppInfoProvider for FakeProvider {
    fn apps_info(&self, app_ids: &[u64]) -> HashMap<u64, Value> {
        app_ids
            .iter()
            .filter_map(|id| self.apps.get(id).map(|value| (*id, value.clone())))
            .collect()
    }

    fn app_info(&self, app_id: u64) -> Option<Value> {
        if app_id == 730 {
            Some(self.parent.clone())
        } else {
            self.apps.get(&app_id).cloned()
        }
    }
}

fn service(tmp: &TempDir) -> FixService {
    FixService::with_gbe_saves_root(
        tmp.path().join("steam"),
        tmp.path().join("data"),
        tmp.path().join("root"),
        tmp.path().join("gse"),
    )
}

#[test]
fn fix_service_applies_and_reads_global_gbe_avatar() {
    let tmp = TempDir::new("avatar");
    let service = service(&tmp);
    assert_eq!(service.global_avatar_data_url(), "");
    let png = tmp.path().join("avatar.png");
    let bytes = b"\x89PNG\r\n\x1a\npayload";
    fs::write(&png, bytes).unwrap();
    service.set_global_avatar(&png).unwrap();
    let stored = tmp.path().join("gse/settings/account_avatar.png");
    assert!(stored.is_file());
    let data_url = service.global_avatar_data_url();
    assert!(data_url.starts_with("data:image/png;base64,"));
    use base64::Engine as _;
    let encoded = data_url.strip_prefix("data:image/png;base64,").unwrap();
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap(),
        bytes
    );

    let jpg = tmp.path().join("avatar.jpg");
    fs::write(&jpg, b"jpeg").unwrap();
    service.set_global_avatar(&jpg).unwrap();
    assert!(!stored.exists());
    assert!(tmp.path().join("gse/settings/account_avatar.jpg").is_file());
    assert!(
        service
            .global_avatar_data_url()
            .starts_with("data:image/jpeg;base64,")
    );

    let bad = tmp.path().join("avatar.webp");
    fs::write(&bad, b"webp").unwrap();
    let err = service.set_global_avatar(&bad).unwrap_err();
    assert!(err.contains("Unsupported format"), "err: {err}");
    assert!(
        service
            .set_global_avatar(&tmp.path().join("missing.png"))
            .is_err()
    );
}

#[test]
fn fix_game_with_runs_pipeline_and_applies_request_options() {
    let tmp = TempDir::new("pipeline");
    let game_dir = tmp.path().join("game");
    fs::create_dir_all(&game_dir).unwrap();
    write(&game_dir.join("steam_api64.dll"), b"stub");
    let service = service(&tmp);
    let request = FixGameRequest {
        app_id: "730".to_string(),
        game_dir: game_dir.display().to_string(),
        player_name: "Tester".to_string(),
        language: "french".to_string(),
        skip_drm_check: true,
        ..FixGameRequest::default()
    };
    let backend = RecordingBackend::default();
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let result = service
        .fix_game_with(&request, &NoHttp, &backend, &log)
        .unwrap();
    assert!(result.ok);
    assert_eq!(result.app_id, 730);
    assert_eq!(result.emu_mode, "regular");
    assert_eq!(result.message, "Fix Game completed");
    let calls = backend.calls.borrow().clone();
    assert!(
        calls.contains(&"update_goldberg".to_string()),
        "calls: {calls:?}"
    );
    assert!(
        calls.contains(&"apply_emulator".to_string()),
        "calls: {calls:?}"
    );
    assert_eq!(
        backend.applied_modes.borrow().clone(),
        vec!["regular".to_string()]
    );
    assert_eq!(
        fs::read_to_string(game_dir.join("steam_appid.txt")).unwrap(),
        "730"
    );
    let configs = fs::read_to_string(tmp.path().join("gse/settings/configs.user.ini")).unwrap();
    assert!(configs.contains("account_name=Tester"));
    assert!(configs.contains("language=french"));
    assert!(service.cache_dir().exists());
    let logs = logs.borrow().clone();
    assert!(logs.iter().any(|line| line.contains("Fix Game Pipeline")));
    assert!(!logs.is_empty());
}

#[test]
fn fix_game_validates_app_id_and_game_directory() {
    let tmp = TempDir::new("validate");
    let service = service(&tmp);
    let backend = RecordingBackend::default();
    let log = |_line: &str| {};

    let bad_id = FixGameRequest {
        app_id: "abc".to_string(),
        game_dir: tmp.path().display().to_string(),
        ..FixGameRequest::default()
    };
    let err = service
        .fix_game_with(&bad_id, &NoHttp, &backend, &log)
        .unwrap_err();
    assert!(err.contains("invalid app id"), "err: {err}");

    let outside = FixGameRequest {
        app_id: "0".to_string(),
        game_dir: tmp.path().display().to_string(),
        skip_drm_check: true,
        ..FixGameRequest::default()
    };
    let result = service
        .fix_game_with(&outside, &NoHttp, &backend, &log)
        .unwrap();
    assert_eq!(result.app_id, 0);

    let missing = FixGameRequest {
        app_id: "730".to_string(),
        game_dir: tmp.path().join("missing").display().to_string(),
        ..FixGameRequest::default()
    };
    let err = service
        .fix_game_with(&missing, &NoHttp, &backend, &log)
        .unwrap_err();
    assert!(err.contains("game directory not found"), "err: {err}");

    let unknown_mode = FixGameRequest {
        app_id: "730".to_string(),
        game_dir: tmp.path().display().to_string(),
        emu_mode: "bogus".to_string(),
        skip_drm_check: true,
        ..FixGameRequest::default()
    };
    let result = service
        .fix_game_with(&unknown_mode, &NoHttp, &backend, &log)
        .unwrap();
    assert!(!result.ok);
    assert!(
        result.message.contains("failed"),
        "message: {}",
        result.message
    );
}

#[test]
fn check_drm_returns_structured_report_and_logs() {
    let tmp = TempDir::new("drm");
    let service = service(&tmp);
    let url = format!("{STEAM_STORE_API}/appdetails?appids=730");
    let http = FakeHttp::new().route(
        &url,
        200,
        json!({"730":{"success":true,"data":{"drm_notice":"Denuvo Anti-Tamper"}}}).to_string(),
    );
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let report = service.check_drm(730, &http, &log);
    assert_eq!(report.app_id, 730);
    assert_eq!(report.result, "denuvo");
    assert!(report.message.to_lowercase().contains("denuvo"));
    assert_eq!(report.message, check_drm_message("denuvo"));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("DRM: Denuvo detected"))
    );

    let clean_url = format!("{STEAM_STORE_API}/appdetails?appids=440");
    let clean_http = FakeHttp::new().route(
        &clean_url,
        200,
        json!({"440":{"success":true,"data":{}}}).to_string(),
    );
    let clean = service.check_drm(440, &clean_http, &log);
    assert_eq!(clean.result, "clean");
    assert_eq!(clean.message, "No DRM detected");

    let err = service.check_drm(999, &NoHttp, &log);
    assert_eq!(err.result, "error");
    assert!(err.message.contains("failed"));
}

#[test]
fn check_dlcs_classifies_rows_and_marks_local_ids() {
    let tmp = TempDir::new("dlc");
    let steam = tmp.path().join("steam");
    write(&steam.join("config/stplug-in/732.lua"), b"addappid(732)");
    let service = service(&tmp);
    let parent = json!({"extended":{"listofdlc":"731,732,733,734"}});
    let mut apps = HashMap::new();
    apps.insert(
        731,
        json!({"common":{"name":"Map Pack","releasestate":"released"},"depots":{"731":{"dlcappid":"731"}}}),
    );
    apps.insert(
        732,
        json!({"common":{"name":"Costume Pack","releasestate":"released"}}),
    );
    apps.insert(
        733,
        json!({"common":{"name":"Future DLC","releasestate":"prerelease"}}),
    );
    let provider = FakeProvider { parent, apps };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let rows = service.check_dlcs_with_provider(730, &provider, &log);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].id, 731);
    assert_eq!(rows[0].name, "Map Pack");
    assert_eq!(rows[0].kind, "depot");
    assert!(!rows[0].in_applist);
    assert_eq!(rows[1].id, 732);
    assert_eq!(rows[1].kind, "not_depot");
    assert!(rows[1].in_applist);
    assert_eq!(rows[2].id, 733);
    assert_eq!(rows[2].kind, "unreleased");
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "[dlc] Found 3 DLC(s) for app 730")
    );
}

#[test]
fn restore_game_reverts_launch_scripts_and_reports_nothing_left() {
    let tmp = TempDir::new("restore");
    let game_dir = tmp.path().join("game");
    fs::create_dir_all(&game_dir).unwrap();
    write(&game_dir.join("Launch.bat"), b"@echo off\n");
    write(&game_dir.join("keep.txt"), b"keep");
    let service = service(&tmp);
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let first = service.restore_game_with(&game_dir, &log, &|_| false);
    assert!(first.restored);
    assert_eq!(first.message, "Reverted: 1 launch script(s)");
    assert!(!game_dir.join("Launch.bat").exists());
    assert!(game_dir.join("keep.txt").exists());
    let second = service.restore_game_with(&game_dir, &log, &|_| false);
    assert!(!second.restored);
    assert!(second.message.starts_with("Nothing to revert"));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("=== Restore Complete ==="))
    );
}

#[test]
fn multiplayer_fix_searches_and_opens_the_found_page_once() {
    let tmp = TempDir::new("online");
    let service = service(&tmp);
    let search = direct_search_url("Test Game");
    let html = r#"<a href="https://online-fix.me/games/test-game/">Test Game</a>"#;
    let http = FakeHttp::new().route(&search, 200, html);
    let opened = RefCell::new(Vec::new());
    let open_browser = |url: &str| {
        opened.borrow_mut().push(url.to_string());
        Ok(())
    };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let request = MultiplayerFixRequest {
        game_name: "Test Game".to_string(),
    };
    assert!(service.apply_multiplayer_fix(&request, &http, &open_browser, &log));
    assert_eq!(
        opened.borrow().clone(),
        vec!["https://online-fix.me/games/test-game/".to_string()]
    );
    let lines = logs.borrow().clone();
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Online-Fix system changed"))
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Found: https://online-fix.me/games/test-game/"))
    );

    let no_http = NoHttp;
    let opened_again = RefCell::new(Vec::new());
    let open_again = |url: &str| {
        opened_again.borrow_mut().push(url.to_string());
        Ok(())
    };
    let logs2 = RefCell::new(Vec::new());
    let log2 = |line: &str| logs2.borrow_mut().push(line.to_string());
    assert!(service.apply_multiplayer_fix(&request, &no_http, &open_again, &log2));
    assert_eq!(
        opened_again.borrow().clone(),
        vec![ONLINE_FIX_BASE_URL.to_string()]
    );
    let lines2 = logs2.borrow().clone();
    assert!(
        !lines2
            .iter()
            .any(|line| line.contains("Online-Fix system changed")),
        "one-time notice should not repeat: {lines2:?}"
    );
    assert!(
        lines2
            .iter()
            .any(|line| line.contains("Could not find a specific page"))
    );
}

#[test]
fn crack_fix_uses_selected_catalog_indexes_and_reports_result() {
    let tmp = TempDir::new("crack");
    let service = service(&tmp);
    let game_dir = tmp.path().join("game");
    fs::create_dir_all(&game_dir).unwrap();
    let catalog = json!([
        {
            "name": "Test Game",
            "buildid": 123,
            "fixes": [
                {"filename": "first.zip", "href": "https://pixeldrain.com/u/aaa111", "badges": ["online"]},
                {"filename": "second.zip", "href": "https://pixeldrain.com/u/bbb222", "badges": ["crack"]}
            ]
        }
    ])
    .to_string();
    let http = FakeHttp::new().route(CRACK_JSON_URL, 200, catalog);
    let downloaded = RefCell::new(Vec::new());
    let download = |file_id: &str, temp_dir: &Path| -> Option<PathBuf> {
        downloaded.borrow_mut().push(file_id.to_string());
        let path = temp_dir.join(format!("{file_id}.zip"));
        fs::write(&path, b"zip-bytes").unwrap();
        Some(path)
    };
    let extracted = RefCell::new(Vec::new());
    let extract = |archive: &Path, target: &Path, game: &str| -> bool {
        extracted.borrow_mut().push((
            archive.file_name().unwrap().to_string_lossy().into_owned(),
            target.to_path_buf(),
            game.to_string(),
        ));
        let _ = fs::write(target.join("cracked.txt"), b"ok");
        true
    };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let request = CrackFixRequest {
        game_name: "Test Game".to_string(),
        game_folder: game_dir.display().to_string(),
        game_index: 0,
        fix_index: 1,
    };
    let result = service.apply_crack_fix_with_io(&request, &http, &download, &extract, &log);
    assert!(result.ok, "message: {}", result.message);
    assert_eq!(
        result.message,
        "Crack fix 'second.zip' applied to Test Game."
    );
    assert_eq!(downloaded.borrow().clone(), vec!["bbb222".to_string()]);
    assert_eq!(extracted.borrow().len(), 1);
    assert_eq!(extracted.borrow()[0].0, "bbb222.zip");
    assert!(game_dir.join("cracked.txt").exists());
    let lines = logs.borrow().clone();
    assert!(lines.iter().any(|line| line == "Found 1 match(es)."));
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Apply crack fix 'second.zip' to Test Game?"))
    );

    let offline = service.apply_crack_fix_with_io(&request, &NoHttp, &download, &extract, &log);
    assert!(!offline.ok);
    assert!(offline.message.contains("Could not fetch the cracks list"));
}

#[test]
fn fix_service_unpacks_steamstub_with_backend_and_reports_missing_tool() {
    let tmp = TempDir::new("steamstub");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let root = tmp.path().join("root");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let service = FixService::with_gbe_saves_root(&steam, &data, &root, tmp.path().join("gse"));
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let backend = RecordingBackend {
        unpacked: 2,
        ..Default::default()
    };
    let result = service.unpack_steamstub_with(&game, true, &backend, &log);
    assert!(result.ok);
    assert_eq!(result.unpacked, 2);
    assert!(result.message.contains("2 executable"));
    assert_eq!(backend.calls.borrow().as_slice(), ["unpack_steamstub"]);

    let missing = service.unpack_steamstub_with(&game, false, &RecordingBackend::default(), &log);
    assert!(missing.ok);
    let err = service
        .unpack_steamstub(&tmp.path().join("nope"), false, &log)
        .unwrap_err();
    assert!(err.contains("game directory not found"), "err: {err}");
    let default_result = service.unpack_steamstub(&game, false, &log).unwrap();
    assert!(!default_result.ok);
    assert!(default_result.message.contains("Steamless"));
}

#[test]
fn fix_service_runs_steamauto_with_injected_runner() {
    let tmp = TempDir::new("steamauto");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let root = tmp.path().join("root");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).unwrap();
    let cli = root
        .join("third_party")
        .join("SteamAutoCrack")
        .join("cli")
        .join("SteamAutoCrack.CLI.exe");
    write(&cli, b"fake cli");
    let service = FixService::with_gbe_saves_root(&steam, &data, &root, tmp.path().join("gse"));
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let calls = RefCell::new(Vec::new());
    let runner = |argv: &[String], cwd: &Path| -> Result<SteamautoOutput, String> {
        calls.borrow_mut().push((argv.to_vec(), cwd.to_path_buf()));
        Ok(SteamautoOutput {
            returncode: 0,
            output: "patched output".to_string(),
        })
    };
    let result = service
        .run_steamauto_with_runner(
            &SteamAutoRequest {
                app_id: "730".to_string(),
                game_dir: game.display().to_string(),
                mode: "full".to_string(),
            },
            &runner,
            &log,
        )
        .unwrap();
    assert!(result.ok);
    assert_eq!(result.returncode, 0);
    assert!(result.message.contains("completed"));
    let recorded = calls.borrow();
    let (argv, cwd) = recorded.first().unwrap();
    assert!(argv[0].ends_with("SteamAutoCrack.CLI.exe"));
    assert_eq!(argv[1], "crack");
    assert!(Path::new(&argv[2]).ends_with("game"));
    assert!(argv.windows(2).any(|pair| pair == ["--appid", "730"]));
    assert!(cwd.ends_with("cli"));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("patched output"))
    );

    let bad_mode = service.run_steamauto_with_runner(
        &SteamAutoRequest {
            app_id: "730".to_string(),
            game_dir: game.display().to_string(),
            mode: "bogus".to_string(),
        },
        &runner,
        &log,
    );
    assert!(
        bad_mode
            .unwrap_err()
            .contains("unknown SteamAutoCrack mode")
    );

    let empty_root_service = FixService::with_gbe_saves_root(
        &steam,
        &data,
        tmp.path().join("empty"),
        tmp.path().join("gse"),
    );
    let err = empty_root_service
        .run_steamauto_with_runner(
            &SteamAutoRequest {
                app_id: "730".to_string(),
                game_dir: game.display().to_string(),
                mode: "full".to_string(),
            },
            &runner,
            &log,
        )
        .unwrap_err();
    assert!(err.contains("SteamAutoCrack CLI not found"), "err: {err}");
}

struct LureProvider {
    app: Value,
}

impl AppInfoProvider for LureProvider {
    fn apps_info(&self, app_ids: &[u64]) -> HashMap<u64, Value> {
        app_ids.iter().map(|id| (*id, self.app.clone())).collect()
    }

    fn app_info(&self, _app_id: u64) -> Option<Value> {
        Some(self.app.clone())
    }
}

#[test]
fn fix_service_lure_fix_patches_acf_build_and_depots() {
    let tmp = TempDir::new("lure");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let root = tmp.path().join("root");
    let service = FixService::with_gbe_saves_root(&steam, &data, &root, tmp.path().join("gse"));
    let acf_path = steam.join("steamapps").join("appmanifest_730.acf");
    write(
        &acf_path,
        br#""AppState"
{
	"appid"		"730"
	"name"		"Test Game"
	"installdir"		"Test Game"
	"buildid"		"123"
	"StateFlags"		"6"
	"InstalledDepots"
	{
		"731"
		{
			"manifest"		"444"
			"size"		"100"
		}
	}
}
"#,
    );
    write(
        &steam
            .join("steamapps")
            .join("common")
            .join("Test Game")
            .join("data.bin"),
        b"12345",
    );
    let provider = LureProvider {
        app: json!({
            "depots": {
                "branches": {"public": {"buildid": "999"}},
                "731": {"manifests": {"public": {"gid": "555"}}}
            }
        }),
    };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let result = service
        .lure_fix_acf_with_provider(730, &provider, &log)
        .unwrap();
    assert!(result.ok);
    assert_eq!(result.cm_buildid, "999");
    assert_eq!(result.depots_patched, 1);
    assert!(result.message.contains("build 999"));
    let text = fs::read_to_string(&acf_path).unwrap();
    let acf = sff_core::acf::Acf::parse(&text).unwrap();
    assert_eq!(acf.installed_depots(), vec![("731", "555")]);
    assert!(!acf.needs_update());
    let doc = sff_core::vdf::Vdf::parse(&text).unwrap();
    let state = doc.get_block("AppState").unwrap();
    assert_eq!(state.get_str("buildid"), Some("999"));
    assert_eq!(state.get_str("TargetBuildID"), Some("999"));
    assert_eq!(state.get_str("StateFlags"), Some("4"));
    assert_eq!(state.get_str("SizeOnDisk"), Some("5"));

    let missing = service
        .lure_fix_acf_with_provider(999, &provider, &log)
        .unwrap_err();
    assert!(missing.contains("ACF not found"), "err: {missing}");
    let bad_provider = LureProvider {
        app: json!({"depots": {"branches": {"public": {"buildid": "0"}}}}),
    };
    let bad = service
        .lure_fix_acf_with_provider(730, &bad_provider, &log)
        .unwrap_err();
    assert!(bad.contains("buildid"), "err: {bad}");
}

#[test]
fn crack_fix_candidates_only_return_matching_games() {
    let tmp = TempDir::new("crack-search");
    let service = service(&tmp);
    let catalog = json!([
        {
            "name": "Other Game",
            "buildid": 111,
            "fixes": [{"filename": "other.zip", "href": "https://pixeldrain.com/u/other"}]
        },
        {
            "name": "Test Game",
            "buildid": 123,
            "fixes": [{"filename": "test-fix.zip", "href": "https://pixeldrain.com/u/testfix", "badges": ["online"]}]
        }
    ])
    .to_string();
    let http = FakeHttp::new().route(CRACK_JSON_URL, 200, catalog);
    let matches = service.crack_fix_candidates_with("test game", &http);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].game_index, 0);
    assert_eq!(matches[0].fix_index, 0);
    assert_eq!(matches[0].name, "Test Game");
    assert_eq!(matches[0].fix_filename, "test-fix.zip");
    assert!(matches[0].label.contains("[Build 123]"));
    assert!(matches[0].label.contains("online"));
    assert!(service.crack_fix_candidates_with("Nope", &http).is_empty());
    assert!(
        service
            .crack_fix_candidates_with("Test Game", &NoHttp)
            .is_empty()
    );
}

#[test]
fn fix_service_reads_gse_identity_from_global_user_ini() {
    let tmp = TempDir::new("gse-identity");
    let gbe = tmp.path().join("GSE Saves");
    write(
        &gbe.join("settings").join("configs.user.ini"),
        b"[user::general]\naccount_name = Midrag\naccount_steamid=76561198001737783\n",
    );
    let service = FixService::with_gbe_saves_root(
        tmp.path().join("steam"),
        tmp.path().join("data"),
        tmp.path().join("root"),
        &gbe,
    );
    let identity = service.gse_identity();
    assert_eq!(identity.name, "Midrag");
    assert_eq!(identity.steam_id, "76561198001737783");

    let missing = FixService::with_gbe_saves_root(
        tmp.path().join("steam"),
        tmp.path().join("data"),
        tmp.path().join("root"),
        tmp.path().join("missing-gbe"),
    );
    let empty = missing.gse_identity();
    assert!(empty.name.is_empty());
    assert!(empty.steam_id.is_empty());
}

#[test]
fn fix_service_crack_info_reports_build_match_and_preferred_fix() {
    let tmp = TempDir::new("crack-info");
    let service = service(&tmp);
    let cache_path = tmp.path().join("data").join("appinfo_cache.json");
    let cache = ApiCache::open(cache_path.clone()).unwrap();
    cache
        .set(
            "app_info_730",
            json!({"depots": {"branches": {"public": {"buildid": "123"}}}}),
            None,
        )
        .unwrap();
    let catalog = json!([
        {
            "name": "Other Game",
            "buildid": 1,
            "fixes": []
        },
        {
            "name": "Test Game",
            "buildid": 123,
            "source_crack": ["https://example.com/guide", "https://example.com/2"],
            "fixes": [
                {"filename": "fix.zip", "href": "https://example.com/fix.zip", "badges": ["CrackFix"]},
                {"filename": "only.zip", "href": "https://example.com/only.zip", "badges": ["Crack Only"]}
            ]
        }
    ])
    .to_string();
    let http = FakeHttp::new().route(CRACK_JSON_URL, 200, catalog);
    let info = service.crack_info_with(&http, "730", "Test Game: Deluxe Edition");
    assert!(info.found);
    assert_eq!(info.name, "Test Game");
    assert_eq!(info.crack_buildid, "123");
    assert_eq!(info.latest_buildid, "123");
    assert_eq!(info.match_latest, Some(true));
    assert_eq!(info.fix.unwrap()["filename"], "only.zip");
    assert_eq!(info.source_crack, vec!["https://example.com/guide"]);

    let refreshed = ApiCache::open(cache_path).unwrap();
    refreshed
        .set(
            "app_info_730",
            json!({"depots": {"branches": {"public": {"buildid": "999"}}}}),
            None,
        )
        .unwrap();
    let mismatch = service.crack_info_with(&http, "730", "Test Game");
    assert!(mismatch.found);
    assert_eq!(mismatch.latest_buildid, "999");
    assert_eq!(mismatch.match_latest, Some(false));

    let missing = service.crack_info_with(&http, "730", "Not In Catalog");
    assert!(!missing.found);
    assert_eq!(missing.match_latest, None);
}
