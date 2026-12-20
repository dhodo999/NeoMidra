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

//! GUI Steam client downgrade service tests.

//! Steam downgrade tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_core::steam_downgrade::DOWNGRADE_TABLE_URL;
use sff_gui::{SteamDowngradeHooks, SteamDowngradeService};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "sff-gui-steam-downgrade-{label}-{}-{id}",
            std::process::id()
        ));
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

const TABLE_HTML: &str = r#"
<table>
<tbody>
<tr><td>20261023074848</td><td>1792618285</td><td>Vital apparatus</td></tr>
<tr><td>20261217142747</td><td>1797452023</td><td>Better offline support</td></tr>
</tbody>
</table>
<table><thead><tr><th id="the-downgrade-table-steamcmd_1">SteamCMD</th></tr></thead></table>
"#;

struct FakeHttp {
    routes: HashMap<String, (u16, Vec<u8>)>,
}

impl FakeHttp {
    fn new() -> FakeHttp {
        FakeHttp {
            routes: HashMap::new(),
        }
    }

    fn route(mut self, url: &str, status: u16, body: impl Into<Vec<u8>>) -> FakeHttp {
        self.routes.insert(url.to_string(), (status, body.into()));
        self
    }
}

impl HttpClient for FakeHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        match self.routes.get(&request.url) {
            Some((status, body)) => Ok(HttpResponse {
                status: *status,
                headers: Vec::new(),
                body: body.clone(),
            }),
            None => Err(HttpError::Request(format!("unrouted {}", request.url))),
        }
    }
}

fn steam_fixture(label: &str) -> (TempDir, SteamDowngradeService) {
    let temp = TempDir::new(label);
    let steam = temp.path().join("steam");
    fs::create_dir_all(steam.join("package")).unwrap();
    fs::write(steam.join("steam.exe"), b"").unwrap();
    fs::write(
        steam.join("package/steam_client_win64.manifest"),
        "\"version\"\t\t\"1792618285\"\n",
    )
    .unwrap();
    let service = SteamDowngradeService::new(&steam, temp.path().join("data"));
    (temp, service)
}

#[test]
fn status_fetches_and_caches_versions() {
    let (temp, service) = steam_fixture("status");
    let http = FakeHttp::new().route(DOWNGRADE_TABLE_URL, 200, TABLE_HTML);
    let status = service.status(&http, false).unwrap();
    assert_eq!(status.current_build, "1792618285");
    assert_eq!(status.versions.len(), 2);
    assert_eq!(status.versions[0].manifest, "1797452023");
    assert!(!status.cached);
    assert!(!status.update_blocked);
    assert!(
        temp.path()
            .join("data/steam_downgrade_versions.json")
            .is_file()
    );

    let offline = FakeHttp::new();
    let cached = service.status(&offline, false).unwrap();
    assert!(cached.cached);
    assert_eq!(cached.versions.len(), 2);
}

#[test]
fn downgrade_runs_updater_writes_block_and_launches_steam() {
    let (_temp, service) = steam_fixture("downgrade");
    let events = RefCell::new(Vec::<String>::new());
    let log = |line: &str| events.borrow_mut().push(line.to_string());
    let hooks = SteamDowngradeHooks {
        is_running: &|| true,
        kill: &|| {},
        wait_stopped: &|| true,
        run_command: &|exe: &Path, args: &[String]| {
            assert!(exe.ends_with("steam.exe"));
            assert_eq!(args[0], "-forcesteamupdate");
            assert_eq!(args[2], "-overridepackageurl");
            assert!(args[3].contains("20261217142747"));
            assert!(args[3].contains("media.steampowered.com/client"));
            assert_eq!(args[4], "-exitsteam");
            (true, "done".to_string())
        },
        launch: &|_exe: &Path, _steam: &Path| (true, "Steam launched".to_string()),
        log: &log,
    };
    let outcome = service.downgrade_with("20261217142747", &hooks);
    assert!(outcome.ok, "{}", outcome.message);
    assert!(outcome.message.contains("downgraded"));
    let cfg = fs::read_to_string(service.steam_path.join("steam.cfg")).unwrap();
    assert!(cfg.contains("BootStrapperInhibitAll=enable"));
    assert!(cfg.contains("BootStrapperForceSelfUpdate=disable"));
    assert!(
        events
            .borrow()
            .iter()
            .any(|line| line.contains("Running Steam updater"))
    );
    let invalid = service.downgrade_with("not-a-date", &hooks);
    assert!(!invalid.ok);
}

#[test]
fn downgrade_aborts_when_steam_stays_running_or_updater_fails() {
    let (_temp, service) = steam_fixture("abort");
    let log = |_line: &str| {};
    let stuck = SteamDowngradeHooks {
        is_running: &|| true,
        kill: &|| {},
        wait_stopped: &|| false,
        run_command: &|_exe: &Path, _args: &[String]| (true, String::new()),
        launch: &|_exe: &Path, _steam: &Path| (true, String::new()),
        log: &log,
    };
    let outcome = service.downgrade_with("20261217142747", &stuck);
    assert!(!outcome.ok);
    assert!(outcome.message.contains("did not close"));
    assert!(!service.steam_path.join("steam.cfg").exists());

    let failing = SteamDowngradeHooks {
        is_running: &|| false,
        kill: &|| {},
        wait_stopped: &|| true,
        run_command: &|_exe: &Path, _args: &[String]| (false, "network failed".to_string()),
        launch: &|_exe: &Path, _steam: &Path| (true, String::new()),
        log: &log,
    };
    let outcome = service.downgrade_with("20261217142747", &failing);
    assert!(!outcome.ok);
    assert!(outcome.message.contains("network failed"));
    assert!(!service.steam_path.join("steam.cfg").exists());
}

#[test]
fn restore_removes_block_resets_manifest_and_launches_steam() {
    let (_temp, service) = steam_fixture("restore");
    fs::write(
        service.steam_path.join("steam.cfg"),
        "KeepMe=1\nBootStrapperInhibitAll=enable\nBootStrapperForceSelfUpdate=disable\n",
    )
    .unwrap();
    let launched = Arc::new(AtomicU64::new(0));
    let launched_flag = Arc::clone(&launched);
    let log = |_line: &str| {};
    let hooks = SteamDowngradeHooks {
        is_running: &|| true,
        kill: &|| {},
        wait_stopped: &|| true,
        run_command: &|_exe: &Path, _args: &[String]| (true, String::new()),
        launch: &move |_exe: &Path, _steam: &Path| {
            launched_flag.fetch_add(1, Ordering::SeqCst);
            (true, "Steam launched".to_string())
        },
        log: &log,
    };
    let outcome = service.restore_updates_with(&hooks);
    assert!(outcome.ok, "{}", outcome.message);
    assert_eq!(launched.load(Ordering::SeqCst), 1);
    let cfg = fs::read_to_string(service.steam_path.join("steam.cfg")).unwrap();
    assert!(cfg.contains("KeepMe=1"));
    assert!(!cfg.contains("BootStrapperInhibitAll"));
    let manifest = fs::read_to_string(
        service
            .steam_path
            .join("package/steam_client_win64.manifest"),
    )
    .unwrap();
    assert!(manifest.contains("\"version\"\t\t\"1\""));
}
