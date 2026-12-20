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

//! GUI older-version downgrade service tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_core::older_version::OlderVersionContentRequest;
use sff_core::vdf::Vdf;
use sff_gui::{OlderVersionDeps, OlderVersionRequest, OlderVersionService};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("sff-gui-older-{label}-{}-{id}", std::process::id()));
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

struct NoHttp;

impl HttpClient for NoHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        Err(HttpError::Request(format!("offline: {}", request.url)))
    }
}

fn sample_lua() -> &'static str {
    "addappid(730)\n\
     addappid(731, 1, \"KEY731\")\n\
     addappid(732, 1, \"KEY732\")\n\
     setManifestid(731, \"111\")\n\
     setManifestid(732, \"333\")\n"
}

fn seed(steam: &Path) {
    write(&steam.join("config/stplug-in/730.lua"), sample_lua());
    write(&steam.join("depotcache/731_222.manifest"), "local manifest");
}

fn request(write_acf: bool) -> OlderVersionRequest {
    OlderVersionRequest {
        app_id: "730".to_string(),
        build_id: "555".to_string(),
        game_name: None,
        library_path: None,
        download_content: true,
        use_cm: false,
        write_acf,
        manifest_overrides: BTreeMap::new(),
    }
}

#[test]
fn older_version_service_validates_ids_library_lua_and_build_pins() {
    let tmp = TempDir::new("errors");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let service = OlderVersionService::new(&steam, &data);
    let http = NoHttp;
    let no_log = |_: &str| {};
    let resolve = |_: &str| "Resolved".to_string();
    let fetch_lua = |_: &str, _: &Path| None;
    let fetch_pins = |_: &str| None;
    let no_content = |_: &OlderVersionContentRequest| false;
    let deps = OlderVersionDeps::new(&http, &resolve, &fetch_lua, &fetch_pins, &no_content);

    let mut bad_app = request(false);
    bad_app.app_id = "abc".to_string();
    assert_eq!(
        service.run_with(&bad_app, &deps, &no_log).unwrap_err(),
        "Invalid App ID: 'abc'"
    );
    let mut bad_build = request(false);
    bad_build.build_id = "x55".to_string();
    assert_eq!(
        service.run_with(&bad_build, &deps, &no_log).unwrap_err(),
        "Invalid Build ID: 'x55'"
    );
    let mut bad_library = request(false);
    bad_library.library_path = Some(tmp.path().join("missing-lib").display().to_string());
    let err = service.run_with(&bad_library, &deps, &no_log).unwrap_err();
    assert!(err.contains("library directory not found"), "err: {err}");

    let err = service
        .run_with(&request(false), &deps, &no_log)
        .unwrap_err();
    assert_eq!(
        err,
        "Could not fetch the game's Lua. Try adding the game first."
    );

    write(&steam.join("config/stplug-in/730.lua"), sample_lua());
    let err = service
        .run_with(&request(false), &deps, &no_log)
        .unwrap_err();
    assert_eq!(err, "Build not found. Check the Build ID.");

    let mismatch_pins = |_: &str| {
        let mut pins = BTreeMap::new();
        pins.insert("999".to_string(), "123".to_string());
        Some(pins)
    };
    let mismatch_deps =
        OlderVersionDeps::new(&http, &resolve, &fetch_lua, &mismatch_pins, &no_content);
    let err = service
        .run_with(&request(false), &mismatch_deps, &no_log)
        .unwrap_err();
    assert_eq!(err, "This build has no depots matching this game's Lua.");

    let prod_err = service.run(&bad_app, &no_log).unwrap_err();
    assert_eq!(prod_err, "Invalid App ID: 'abc'");
}

#[test]
fn older_version_service_pins_build_downloads_content_and_queues_acf() {
    let tmp = TempDir::new("happy");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    seed(&steam);
    let service = OlderVersionService::new(&steam, &data);
    let http = NoHttp;
    let fetched_lua = RefCell::new(Vec::new());
    let fetch_lua = |app: &str, _dir: &Path| {
        fetched_lua.borrow_mut().push(app.to_string());
        None
    };
    let fetch_pins = |build: &str| {
        assert_eq!(build, "555");
        let mut pins = BTreeMap::new();
        pins.insert("731".to_string(), "222".to_string());
        Some(pins)
    };
    let content_calls = RefCell::new(Vec::new());
    let download_content = |req: &OlderVersionContentRequest| {
        content_calls.borrow_mut().push(req.clone());
        true
    };
    let resolve = |app: &str| {
        assert_eq!(app, "730");
        "Downgrade Game".to_string()
    };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let mut deps =
        OlderVersionDeps::new(&http, &resolve, &fetch_lua, &fetch_pins, &download_content);
    deps.use_hubcap = false;
    let result = service.run_with(&request(false), &deps, &log).unwrap();
    assert!(result.ok);
    assert_eq!(result.app_id, "730");
    assert_eq!(result.build_id, "555");
    assert_eq!(result.game_name, "Downgrade Game");
    assert_eq!(result.pinned.get("731").map(String::as_str), Some("222"));
    assert!(result.removed > 0, "extra depot 732 should be removed");
    assert_eq!(result.manifest_count, 1);
    assert!(!result.acf_applied);
    assert!(result.content_ok);
    assert!(result.status.contains("will be updated automatically"));
    assert!(fetched_lua.borrow().is_empty());

    let lua = fs::read_to_string(steam.join("config/stplug-in/730.lua")).unwrap();
    assert!(!lua.contains("addappid(732"));
    assert!(lua.contains("setManifestid(731, \"222\")"));
    assert!(steam.join("config/stplug-in/730.lua.bak").exists());
    let queue = fs::read_to_string(data.join("acf_pending_queue.json")).unwrap();
    assert!(queue.contains("730"));
    assert!(queue.contains("555"));
    assert!(queue.contains("222"));

    let calls = content_calls.borrow();
    assert_eq!(calls.len(), 1);
    let content = &calls[0];
    assert_eq!(content.app_id, "730");
    assert_eq!(content.game_name, "Downgrade Game");
    assert_eq!(content.library_dir, steam);
    assert_eq!(content.selected_depots, vec!["731".to_string()]);
    assert_eq!(
        content.depots.get("731").map(String::as_str),
        Some("KEY731")
    );
    assert_eq!(
        content.manifests.get("731").map(String::as_str),
        Some("222")
    );
    assert_eq!(content.installdir, "Downgrade Game");

    let logs = logs.borrow();
    assert!(
        logs.iter()
            .any(|line| line.contains("Pinning manifests in Lua"))
    );
    assert!(
        logs.iter()
            .any(|line| line.contains("ACF queued for app 730"))
    );
}

#[test]
fn older_version_service_uses_active_library_and_reports_content_failure() {
    let tmp = TempDir::new("library");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    let secondary = tmp.path().join("library2");
    fs::create_dir_all(&secondary).unwrap();
    seed(&steam);
    let service = OlderVersionService::new(&steam, &data);
    let http = NoHttp;
    let resolve = |_: &str| "Downgrade Game".to_string();
    let fetch_lua = |_: &str, _: &Path| None;
    let fetch_pins = |_: &str| {
        let mut pins = BTreeMap::new();
        pins.insert("731".to_string(), "222".to_string());
        Some(pins)
    };
    let seen_library = RefCell::new(None);
    let download_content = |req: &OlderVersionContentRequest| {
        seen_library.borrow_mut().replace(req.library_dir.clone());
        false
    };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let deps = OlderVersionDeps::new(&http, &resolve, &fetch_lua, &fetch_pins, &download_content);
    let mut req = request(false);
    req.library_path = Some(secondary.display().to_string());
    let result = service.run_with(&req, &deps, &log).unwrap();
    assert!(!result.content_ok);
    assert_eq!(seen_library.borrow().as_deref(), Some(secondary.as_path()));
    assert!(result.status.contains("pinned build 555"));
    let logs = logs.borrow();
    assert!(
        logs.iter()
            .any(|line| line.contains("content download failed for app 730"))
    );
}

#[test]
fn older_version_service_respects_write_acf_platform_behavior() {
    let tmp = TempDir::new("acf");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    seed(&steam);
    let service = OlderVersionService::new(&steam, &data);
    let http = NoHttp;
    let resolve = |_: &str| "Downgrade Game".to_string();
    let fetch_lua = |_: &str, _: &Path| None;
    let fetch_pins = |_: &str| {
        let mut pins = BTreeMap::new();
        pins.insert("731".to_string(), "222".to_string());
        Some(pins)
    };
    let download_content = |_: &OlderVersionContentRequest| true;
    let deps = OlderVersionDeps::new(&http, &resolve, &fetch_lua, &fetch_pins, &download_content);
    let result = service.run_with(&request(true), &deps, &|_| {}).unwrap();
    let acf = steam.join("steamapps/appmanifest_730.acf");
    if cfg!(windows) {
        assert!(!result.acf_applied);
        assert!(result.status.contains("will be updated automatically"));
        assert!(!acf.exists());
    } else {
        assert!(result.acf_applied);
        assert!(result.status.contains("ACF updated"));
        let text = fs::read_to_string(&acf).unwrap();
        let doc = Vdf::parse(&text).unwrap();
        assert_eq!(doc.enter_str(&["AppState", "buildid"]), Some("555"));
        assert_eq!(
            doc.enter_str(&["AppState", "InstalledDepots", "731", "manifest"]),
            Some("222")
        );
    }
}

#[test]
fn older_version_service_uses_manifest_overrides_and_imports_html() {
    let tmp = TempDir::new("overrides");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    seed(&steam);
    let service = OlderVersionService::new(&steam, &data);
    let http = NoHttp;
    let resolve = |_: &str| "Override Game".to_string();
    let fetch_lua = |_: &str, _: &Path| None;
    let pin_lookups = RefCell::new(0usize);
    let fetch_pins = |_: &str| {
        *pin_lookups.borrow_mut() += 1;
        None
    };
    let download_content = |_: &OlderVersionContentRequest| true;
    let no_log = |_: &str| {};
    let deps = OlderVersionDeps::new(&http, &resolve, &fetch_lua, &fetch_pins, &download_content);
    let mut req = request(false);
    req.manifest_overrides
        .insert("731".to_string(), "222".to_string());
    let result = service.run_with(&req, &deps, &no_log).unwrap();
    assert_eq!(*pin_lookups.borrow(), 0);
    assert_eq!(result.pinned.get("731").map(String::as_str), Some("222"));
    assert_eq!(result.manifest_count, 1);
    assert!(result.removed > 0);

    let html_path = tmp.path().join("depot.html");
    write(
        &html_path,
        r#"<table><tr data-branch="public"><td><a href="/depot/731/history/?changeid=M:222">Manifest</a></td></tr></table>"#,
    );
    let imported = service.import_manifest_html(&html_path).unwrap();
    assert_eq!(imported.get("731").map(String::as_str), Some("222"));
    let bad = tmp.path().join("empty.html");
    write(&bad, "<p>nothing</p>");
    assert!(service.import_manifest_html(&bad).is_err());
}
