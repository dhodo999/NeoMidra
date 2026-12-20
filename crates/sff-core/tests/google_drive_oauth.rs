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

//! Offline tests for the Google Drive loopback OAuth flow.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use common::{FakeHttp, TempDir};
use sff_core::google_drive::{
    AuthorizeDriveContext, BrowserPlatform, DRIVE_API_BASE, DriveClient, DriveOpError,
    HttpDriveClient, OAuthCallback, TOKEN_URI, authorize_drive, browser_command_for, load_token,
    local_redirect_uri, parse_oauth_callback_target, run_local_oauth_server, token_path,
};
use url::Url;

fn send_get(addr: SocketAddr, target: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    write!(
        stream,
        "GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

fn start_server(
    expected_state: Option<String>,
    timeout: Duration,
) -> (
    SocketAddr,
    thread::JoinHandle<Result<OAuthCallback, DriveOpError>>,
) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let handle =
        thread::spawn(move || run_local_oauth_server(listener, expected_state.as_deref(), timeout));
    (addr, handle)
}

#[test]
fn oauth_callback_target_parsing_validates_code_state_and_errors() {
    let callback =
        parse_oauth_callback_target("/callback?code=a+b%20c&state=xyz", Some("xyz")).unwrap();
    assert_eq!(callback.code, "a b c");
    assert_eq!(callback.state.as_deref(), Some("xyz"));

    let callback = parse_oauth_callback_target("/?code=abc", None).unwrap();
    assert_eq!(callback.code, "abc");
    assert_eq!(callback.state, None);

    let mismatch = parse_oauth_callback_target("/?code=abc&state=other", Some("xyz")).unwrap_err();
    assert!(mismatch.to_string().contains("state mismatch"));
    let missing = parse_oauth_callback_target("/?state=xyz", Some("xyz")).unwrap_err();
    assert!(missing.to_string().contains("missing code"));
    let denied = parse_oauth_callback_target("/?error=access_denied", Some("xyz")).unwrap_err();
    assert!(denied.to_string().contains("access_denied"));
}

#[test]
fn loopback_server_handles_success_errors_and_timeout() {
    let (addr, handle) = start_server(Some("state-1".to_string()), Duration::from_secs(2));
    let response = send_get(addr, "/callback?code=test-code&state=state-1");
    assert!(
        response.starts_with("HTTP/1.1 200 OK"),
        "response: {response}"
    );
    assert!(response.contains("Authentication complete"));
    let callback = handle.join().unwrap().unwrap();
    assert_eq!(callback.code, "test-code");
    assert_eq!(callback.state.as_deref(), Some("state-1"));

    let (addr, handle) = start_server(Some("state-1".to_string()), Duration::from_secs(2));
    let response = send_get(addr, "/callback?error=access_denied&state=state-1");
    assert!(response.starts_with("HTTP/1.1 400 Bad Request"));
    let error = handle.join().unwrap().unwrap_err();
    assert!(error.to_string().contains("access_denied"));

    let (addr, handle) = start_server(Some("state-1".to_string()), Duration::from_secs(2));
    let response = send_get(addr, "/callback?code=x&state=wrong");
    assert!(response.starts_with("HTTP/1.1 400 Bad Request"));
    let error = handle.join().unwrap().unwrap_err();
    assert!(error.to_string().contains("state mismatch"));

    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let started = Instant::now();
    let error = run_local_oauth_server(listener, None, Duration::from_millis(80)).unwrap_err();
    assert!(error.to_string().contains("timed out"));
    assert!(started.elapsed() < Duration::from_secs(2));

    assert_eq!(local_redirect_uri(41234), "http://127.0.0.1:41234");
}

#[test]
fn authorize_drive_completes_flow_and_detects_existing_token() {
    let dir = TempDir::new("gdrive_authorize");
    let env = |name: &str| match name {
        "SFF_GDRIVE_CLIENT_ID" => Some("cid".to_string()),
        "SFF_GDRIVE_CLIENT_SECRET" => Some("secret".to_string()),
        _ => None,
    };
    let http = FakeHttp::new().route(
        TOKEN_URI,
        200,
        r#"{"access_token":"acc","refresh_token":"ref","expires_in":3600}"#,
    );
    let opened: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let clients: RefCell<Vec<thread::JoinHandle<Result<(), String>>>> = RefCell::new(Vec::new());
    let scrape = |url: &str| -> Result<(), String> {
        opened.borrow_mut().push(url.to_string());
        let url = url.to_string();
        let handle = thread::spawn(move || {
            let parsed = Url::parse(&url).map_err(|err| err.to_string())?;
            let pairs: BTreeMap<String, String> = parsed.query_pairs().into_owned().collect();
            let redirect = pairs
                .get("redirect_uri")
                .ok_or_else(|| "missing redirect_uri".to_string())?;
            let state = pairs.get("state").cloned().unwrap_or_default();
            let redirect_url = Url::parse(redirect).map_err(|err| err.to_string())?;
            let host = redirect_url.host_str().ok_or("missing host")?;
            let port = redirect_url.port().ok_or("missing port")?;
            let addr: SocketAddr = format!("{host}:{port}")
                .parse()
                .map_err(|err: std::net::AddrParseError| err.to_string())?;
            let response = send_get(addr, &format!("/callback?code=test-code&state={state}"));
            if !response.starts_with("HTTP/1.1 200 OK") {
                return Err(format!("oauth bad response: {response}"));
            }
            Ok(())
        });
        clients.borrow_mut().push(handle);
        Ok(())
    };
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let ctx = AuthorizeDriveContext {
        http: &http,
        data_dir: dir.path(),
        env: &env,
        open_browser: &scrape,
        log: &log,
        now: 1000.0,
        timeout: Duration::from_secs(2),
    };
    assert!(authorize_drive(&ctx));
    for handle in clients.borrow_mut().drain(..) {
        handle.join().unwrap().unwrap();
    }
    assert_eq!(opened.borrow().len(), 1);
    assert!(opened.borrow()[0].starts_with("https://accounts.google.com/o/oauth2/auth?"));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "[OK] Google Drive connected.")
    );
    let token = load_token(&token_path(dir.path())).unwrap();
    assert_eq!(token.access_token, "acc");
    assert_eq!(token.refresh_token, "ref");
    let request = http.requests().remove(0);
    assert!(
        request
            .form
            .contains(&("code".to_string(), "test-code".to_string()))
    );
    assert!(
        request
            .form
            .iter()
            .any(|(name, value)| name == "redirect_uri" && value.starts_with("http://127.0.0.1:"))
    );

    assert!(authorize_drive(&ctx));
    assert_eq!(opened.borrow().len(), 1);
    assert_eq!(http.request_count(), 1);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "[OK] Google Drive already connected.")
    );

    let no_env = |_: &str| None;
    let fresh = TempDir::new("gdrive_authorize_missing");
    let missing_ctx = AuthorizeDriveContext {
        http: &http,
        data_dir: fresh.path(),
        env: &no_env,
        open_browser: &scrape,
        log: &log,
        now: 1000.0,
        timeout: Duration::from_secs(1),
    };
    assert!(!authorize_drive(&missing_ctx));
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "[!] Google Drive not available in this build.")
    );

    let failing_http = FakeHttp::new().route(TOKEN_URI, 400, "{}");
    let fail_dir = TempDir::new("gdrive_authorize_fail");
    let fail_ctx = AuthorizeDriveContext {
        http: &failing_http,
        data_dir: fail_dir.path(),
        env: &env,
        open_browser: &scrape,
        log: &log,
        now: 1000.0,
        timeout: Duration::from_secs(2),
    };
    assert!(!authorize_drive(&fail_ctx));
    for handle in clients.borrow_mut().drain(..) {
        handle.join().unwrap().unwrap();
    }
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.starts_with("[FAIL] Google Drive auth failed:"))
    );
}

#[test]
fn http_drive_client_can_be_built_from_saved_token() {
    let dir = TempDir::new("gdrive_reuse");
    let path = token_path(dir.path());
    let token = sff_core::google_drive::DriveToken {
        access_token: "saved".to_string(),
        refresh_token: "r".to_string(),
        expiry_epoch: Some(9999.0),
        client_id: None,
        client_secret: None,
        token_type: "Bearer".to_string(),
        scope: String::new(),
    };
    sff_core::google_drive::save_token(&path, &token).unwrap();
    let loaded = load_token(&path).unwrap();
    let page_url = {
        let mut url = Url::parse(&format!("{DRIVE_API_BASE}/files")).unwrap();
        url.query_pairs_mut().extend_pairs([
            ("q", "'root' in parents and trashed=false"),
            ("fields", "nextPageToken,files(id,name,mimeType,size)"),
            ("pageSize", "1000"),
        ]);
        url.to_string()
    };
    let http = FakeHttp::new().route(&page_url, 200, r#"{"files":[]}"#);
    let client = HttpDriveClient::new(&http, &loaded.access_token);
    assert!(client.list_children("root").unwrap().is_empty());
    assert_eq!(
        http.requests()[0]
            .headers
            .iter()
            .find(|(name, _)| name == "authorization")
            .map(|(_, value)| value.as_str()),
        Some("Bearer saved")
    );
}

#[test]
fn browser_launch_command_per_platform() {
    let (program, args) = browser_command_for(BrowserPlatform::Linux, "https://example.test");
    assert_eq!(program, "xdg-open");
    assert_eq!(args, vec!["https://example.test".to_string()]);
    let (program, args) = browser_command_for(BrowserPlatform::MacOs, "https://example.test");
    assert_eq!(program, "open");
    assert_eq!(args, vec!["https://example.test".to_string()]);
    let (program, args) = browser_command_for(BrowserPlatform::Windows, "https://example.test");
    assert_eq!(program, "cmd");
    assert_eq!(
        args,
        vec![
            "/C".to_string(),
            "start".to_string(),
            String::new(),
            "https://example.test".to_string()
        ]
    );
}
