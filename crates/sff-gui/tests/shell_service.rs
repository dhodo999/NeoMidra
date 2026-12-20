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

//! Desktop shell integration tests: launch args, single-instance IPC,
//! `midra://` registration and update checks.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_core::single_instance::InstanceMessage;
use sff_core::updater::LATEST_URL;
use sff_gui::{
    INSTANCE_PORT, LaunchRequest, ShellService, TcpInstanceTransport, UriRegistry,
    forward_instance_message, parse_launch_args, serve_instance_messages_with_uri,
};

struct FakeHttp {
    routes: HashMap<String, (u16, String)>,
}

impl FakeHttp {
    fn new() -> FakeHttp {
        FakeHttp {
            routes: HashMap::new(),
        }
    }

    fn route(mut self, url: &str, status: u16, body: impl Into<String>) -> FakeHttp {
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
                body: body.clone().into_bytes(),
            }),
            None => Err(HttpError::Request(format!("offline: {}", request.url))),
        }
    }
}

#[derive(Default)]
struct FakeRegistry {
    keys: RefCell<HashMap<String, HashMap<String, String>>>,
    deleted: RefCell<Vec<String>>,
}

impl UriRegistry for FakeRegistry {
    fn is_registered(&self, key_path: &str) -> bool {
        self.keys.borrow().contains_key(key_path)
    }

    fn set_default(&self, key_path: &str, value: &str) -> Result<(), String> {
        self.keys
            .borrow_mut()
            .entry(key_path.to_string())
            .or_default()
            .insert(String::new(), value.to_string());
        Ok(())
    }

    fn set_value(&self, key_path: &str, name: &str, value: &str) -> Result<(), String> {
        self.keys
            .borrow_mut()
            .entry(key_path.to_string())
            .or_default()
            .insert(name.to_string(), value.to_string());
        Ok(())
    }

    fn delete_tree(&self, key_path: &str) -> Result<(), String> {
        self.deleted.borrow_mut().push(key_path.to_string());
        self.keys.borrow_mut().remove(key_path);
        Ok(())
    }
}

#[test]
fn launch_args_parse_files_uris_and_plain_show() {
    assert_eq!(parse_launch_args(&[]), LaunchRequest::Show);
    assert_eq!(
        parse_launch_args(&["--flag".to_string()]),
        LaunchRequest::Show
    );
    assert_eq!(
        parse_launch_args(&["-f".to_string(), "C:/Games/My Game.lua".to_string()]),
        LaunchRequest::File {
            path: "C:/Games/My Game.lua".to_string()
        }
    );
    assert_eq!(
        parse_launch_args(&[
            "--file".to_string(),
            "C:/tmp/a.zip".to_string(),
            "midra://install/730".to_string()
        ]),
        LaunchRequest::File {
            path: "C:/tmp/a.zip".to_string()
        }
    );
    assert_eq!(
        parse_launch_args(&["midra://download/730".to_string()]),
        LaunchRequest::Uri {
            uri: "midra://download/730".to_string(),
            action: "download".to_string(),
            app_id: 730,
        }
    );
    assert_eq!(
        parse_launch_args(&[
            "--x".to_string(),
            "MIDRA://Download/Install/440".to_string()
        ]),
        LaunchRequest::Uri {
            uri: "MIDRA://Download/Install/440".to_string(),
            action: "download_install".to_string(),
            app_id: 440,
        }
    );
    assert_eq!(
        parse_launch_args(&["midra://bad/1".to_string()]),
        LaunchRequest::Show
    );

    assert_eq!(LaunchRequest::Show.to_message(), InstanceMessage::Show);
    assert_eq!(
        LaunchRequest::File {
            path: "C:/a.lua".to_string()
        }
        .to_message(),
        InstanceMessage::File("C:/a.lua".to_string())
    );
    assert_eq!(
        LaunchRequest::Uri {
            uri: "midra://install/730".to_string(),
            action: "install".to_string(),
            app_id: 730,
        }
        .to_message(),
        InstanceMessage::Uri("midra://install/730".to_string())
    );
}

fn wait_for_messages(seen: &Mutex<Vec<String>>, expected: usize) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if seen.lock().unwrap().len() >= expected {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        seen.lock().unwrap().len() >= expected,
        "timed out waiting for {expected} IPC messages"
    );
}

#[test]
fn tcp_transport_forwards_show_file_and_uri_messages() {
    let transport = TcpInstanceTransport::bind(0).unwrap();
    let port = transport.local_port().unwrap();
    assert_ne!(port, 0);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_show = Arc::clone(&seen);
    let seen_file = Arc::clone(&seen);
    let seen_uri = Arc::clone(&seen);
    let handle = thread::spawn(move || {
        let stop_fn = || stop_thread.load(Ordering::SeqCst);
        let on_show = || seen_show.lock().unwrap().push("show".to_string());
        let on_file = |path: &str| seen_file.lock().unwrap().push(format!("file:{path}"));
        let on_uri = |uri: &str| seen_uri.lock().unwrap().push(format!("uri:{uri}"));
        serve_instance_messages_with_uri(
            &transport,
            &stop_fn,
            &on_show,
            Some(&on_file),
            Some(&on_uri),
        )
    });

    assert!(forward_instance_message(
        port,
        &InstanceMessage::Show,
        Duration::from_millis(500)
    ));
    assert!(forward_instance_message(
        port,
        &InstanceMessage::File("C:/saves/a.sav".to_string()),
        Duration::from_millis(500)
    ));
    assert!(forward_instance_message(
        port,
        &InstanceMessage::Uri("midra://install/730".to_string()),
        Duration::from_millis(500)
    ));
    wait_for_messages(&seen, 3);
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        ["show", "file:C:/saves/a.sav", "uri:midra://install/730",]
    );
    stop.store(true, Ordering::SeqCst);
    let handled = handle.join().unwrap();
    assert_eq!(handled, 3);
    assert!(!forward_instance_message(
        port,
        &InstanceMessage::Show,
        Duration::from_millis(150)
    ));
    assert_eq!(INSTANCE_PORT, 47821);
}

#[test]
fn uri_registry_register_status_unregister() {
    let fake = FakeRegistry::default();
    let service = ShellService::new();
    let status = service.uri_status_with(&fake);
    assert_eq!(status.key_path, "Software\\Classes\\midra");
    assert_eq!(status.supported, cfg!(windows));
    assert!(!status.registered);

    let exe = "C:\\Apps\\SteaMidra.exe";
    let registered = service.register_uri_with(exe, &fake).unwrap();
    assert!(registered.registered);
    {
        let keys = fake.keys.borrow();
        let root = keys.get("Software\\Classes\\midra").unwrap();
        assert_eq!(root.get("").unwrap(), "URL:SteaMidra Protocol");
        assert_eq!(root.get("URL Protocol").unwrap(), "");
        assert_eq!(
            keys.get("Software\\Classes\\midra\\DefaultIcon")
                .unwrap()
                .get("")
                .unwrap(),
            "\"C:\\Apps\\SteaMidra.exe\",1"
        );
        assert_eq!(
            keys.get("Software\\Classes\\midra\\shell\\open\\command")
                .unwrap()
                .get("")
                .unwrap(),
            "\"C:\\Apps\\SteaMidra.exe\" \"%1\""
        );
    }
    assert!(service.uri_status_with(&fake).registered);

    let cleared = service.unregister_uri_with(&fake).unwrap();
    assert!(!cleared.registered);
    assert_eq!(
        fake.deleted.borrow().as_slice(),
        ["Software\\Classes\\midra"]
    );
    assert_eq!(
        service.register_uri_with("  ", &fake).unwrap_err(),
        "executable path is required"
    );
}

#[test]
fn app_update_check_reports_newer_current_and_offline_states() {
    let service = ShellService::new();
    let newer = FakeHttp::new().route(
        LATEST_URL,
        200,
        r#"{"tag_name":"v9.9.9","name":"SteaMidra 9.9.9","html_url":"https://github.com/drappula/SFF/releases/tag/v9.9.9","body":"notes"}"#,
    );
    let status = service.check_app_update_with(&newer, "6.10.1");
    assert!(status.ok);
    assert!(status.update_available);
    assert_eq!(status.current_version, "6.10.1");
    assert_eq!(status.latest_version, "v9.9.9");
    assert_eq!(status.release_name, "SteaMidra 9.9.9");
    assert_eq!(
        status.release_url,
        "https://github.com/drappula/SFF/releases/tag/v9.9.9"
    );
    assert_eq!(
        status.message,
        "Update v9.9.9 is available (current v6.10.1)."
    );

    let same = FakeHttp::new().route(
        LATEST_URL,
        200,
        r#"{"tag_name":"v6.10.1","name":"","html_url":"https://github.com/drappula/SFF/releases/tag/v6.10.1"}"#,
    );
    let up_to_date = service.check_app_update_with(&same, "6.10.1");
    assert!(up_to_date.ok);
    assert!(!up_to_date.update_available);
    assert_eq!(up_to_date.release_name, "v6.10.1");
    assert_eq!(up_to_date.message, "SteaMidra is up to date.");

    let offline = service.check_app_update_with(&FakeHttp::new(), "6.10.1");
    assert!(!offline.ok);
    assert!(!offline.update_available);
    assert_eq!(offline.latest_version, "");
    assert_eq!(offline.message, "Could not check for updates.");
    assert!(ShellService::is_release_url(
        "https://github.com/drappula/SFF/releases/tag/v9.9.9"
    ));
    assert!(!ShellService::is_release_url("https://example.com/release"));
    assert!(!ShellService::is_release_url(
        "https://github.com/drappula/SFF/releases evil"
    ));
}
