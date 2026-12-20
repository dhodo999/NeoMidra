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

//! GUI LumaCore service tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;
use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_core::lumacore_setup::LUMACORE_RELEASE_API;
use sff_gui::{LumaCoreService, SettingsService};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "sff-gui-lumacore-{label}-{}-{id}",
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

fn write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

struct FakeHttp {
    routes: HashMap<String, (u16, Vec<u8>)>,
    requests: Mutex<Vec<String>>,
}

impl FakeHttp {
    fn new() -> FakeHttp {
        FakeHttp {
            routes: HashMap::new(),
            requests: Mutex::new(Vec::new()),
        }
    }

    fn route(mut self, url: &str, status: u16, body: impl Into<Vec<u8>>) -> FakeHttp {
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
                body: body.clone(),
            }),
            None => Err(HttpError::Request(format!("offline: {}", request.url))),
        }
    }
}

fn zip_lumacore() -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in [
        ("release/xinput1_4.dll", b"proxy".as_slice()),
        ("release/LumaCore.dll", b"core".as_slice()),
        ("release/LumaCorePayload.dll", b"payload".as_slice()),
    ] {
        writer.start_file(name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

const LOCALCONFIG: &str = r#""UserLocalConfigStore"
{
	"software"
	{
		"valve"
		{
			"Steam"
			{
				"apps"
				{
					"730"
					{
						"LaunchOptions"		"-novid"
					}
				}
			}
		}
	}
}
"#;

#[test]
fn lumacore_service_reports_update_status_and_uses_cache() {
    let tmp = TempDir::new("status");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    for dll in ["xinput1_4.dll", "LumaCore.dll", "LumaCorePayload.dll"] {
        write(&steam.join(dll), b"dll");
    }
    let settings = SettingsService::new(&data);
    settings
        .set_value("lumacore_installed_version", "V36")
        .unwrap();
    let service = LumaCoreService::new(&steam, &data);
    let http = FakeHttp::new().route(
        LUMACORE_RELEASE_API,
        200,
        json!({"tag_name": "V39", "assets": []}).to_string(),
    );

    let status = service.status(&http, false, 1000.0);
    assert!(status.installed);
    assert_eq!(status.installed_version, "V36");
    assert_eq!(status.latest_version, "V39");
    assert!(status.update_available);
    assert_eq!(status.source, "remote");
    assert_eq!(
        settings.get_value("lumacore_latest_version").unwrap(),
        "V39"
    );
    assert_eq!(settings.get_value("lumacore_last_check").unwrap(), "1000");

    let cached = service.status(&FakeHttp::new(), false, 2000.0);
    assert_eq!(cached.latest_version, "V39");
    assert_eq!(cached.source, "cache");
    assert!(cached.update_available);
    assert_eq!(http.requests.lock().unwrap().len(), 1);
}

#[test]
fn lumacore_service_installs_and_deactivates_with_hooks() {
    let tmp = TempDir::new("install");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    fs::create_dir_all(&steam).unwrap();
    write(&steam.join("LumaCore.dll"), b"old");
    let asset_url = "https://github.com/drappula/LumaCore/releases/download/V39/Debug.zip";
    let http = FakeHttp::new()
        .route(
            LUMACORE_RELEASE_API,
            200,
            json!({
                "tag_name": "V39",
                "assets": [{"name": "Debug.zip", "browser_download_url": asset_url}]
            })
            .to_string(),
        )
        .route(asset_url, 200, zip_lumacore());
    let service = LumaCoreService::new(&steam, &data);
    let closed = RefCell::new(0usize);
    let logs = RefCell::new(Vec::new());
    let log = |msg: &str| logs.borrow_mut().push(msg.to_string());
    let result = service.install_lumacore_with(
        "debug",
        &http,
        &|log| {
            *closed.borrow_mut() += 1;
            log("Steam closed.");
            Ok(())
        },
        &log,
    );
    assert!(result.ok, "message: {}", result.message);
    assert_eq!(result.message, "LumaCore installed.");
    assert_eq!(*closed.borrow(), 1);
    assert_eq!(fs::read(steam.join("LumaCore.dll")).unwrap(), b"core");
    assert!(steam.join(".steamidra_gl_cleaned").exists());
    assert_eq!(
        SettingsService::new(&data)
            .get_value("lumacore_installed_version")
            .unwrap(),
        "V39"
    );

    let cleared = service.deactivate_lumacore_with(
        &|log| {
            *closed.borrow_mut() += 1;
            log("Steam closed.");
            Ok(())
        },
        &log,
    );
    assert!(cleared.ok, "message: {}", cleared.message);
    assert!(cleared.message.contains("LumaCore deactivated"));
    assert!(!steam.join("LumaCore.dll").exists());
    assert!(!steam.join("xinput1_4.dll").exists());
    assert_eq!(*closed.borrow(), 2);
    assert_eq!(
        SettingsService::new(&data)
            .get_value("lumacore_installed_version")
            .unwrap(),
        ""
    );
}

#[test]
fn lumacore_service_toggles_online_fix_for_valid_app() {
    let tmp = TempDir::new("online");
    let steam = tmp.path().join("steam");
    let data = tmp.path().join("data");
    write(
        &steam
            .join("userdata")
            .join("111")
            .join("config")
            .join("localconfig.vdf"),
        LOCALCONFIG.as_bytes(),
    );
    let service = LumaCoreService::new(&steam, &data);
    let closed = RefCell::new(0usize);
    let no_log = |_: &str| {};
    let close = |log: &dyn Fn(&str)| {
        *closed.borrow_mut() += 1;
        log("Steam closed.");
        Ok(())
    };

    let enabled = service.toggle_online_fix_with("730", &close, &no_log);
    assert!(enabled.ok);
    assert!(enabled.enabled);
    assert_eq!(*closed.borrow(), 1);
    assert!(service.online_fix_enabled("730"));
    assert!(enabled.message.contains("enabled"));

    let disabled = service.toggle_online_fix_with("730", &close, &no_log);
    assert!(disabled.ok);
    assert!(!disabled.enabled);
    assert_eq!(*closed.borrow(), 2);
    assert!(!service.online_fix_enabled("730"));

    let invalid = service.toggle_online_fix_with("abc", &close, &no_log);
    assert!(!invalid.ok);
    assert!(!invalid.enabled);
    assert_eq!(invalid.message, "App ID must be numeric");
    assert_eq!(*closed.borrow(), 2);
}

#[test]
fn status_banner_reads_stub_status_json() {
    let temp = TempDir::new("banner");
    let steam = temp.path().join("steam");
    fs::create_dir_all(steam.join("lumacore")).unwrap();
    fs::write(
        steam.join("lumacore/status.json"),
        r#"{"build_id":"1792618285","toml_found":{"steamclient":false,"steamui":false},"hooks_installed":0,"hooks_missed":0,"steamclient_sha":"253e0a11a441","steamui_sha":"cd9226db4e6c","diagnostic_reason":"pattern-missing-no-cache"}"#,
    )
    .unwrap();
    let service = LumaCoreService::new(&steam, temp.path().join("data"));
    let banner = service.status_banner().unwrap();
    assert!(banner.contains("Steam build 1792618285"));
    assert!(banner.contains("No cached LumaCore support data"));
    fs::write(
        steam.join("lumacore/status.json"),
        r#"{"build_id":"1792618285","toml_found":{"steamclient":true,"steamui":true},"hooks_installed":2,"hooks_missed":0,"steamclient_sha":"253e0a11a441","steamui_sha":"cd9226db4e6c"}"#,
    )
    .unwrap();
    assert!(service.status_banner().is_none());
}
