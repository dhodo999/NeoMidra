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

//! Offline tests for the HTTP client boundary: the reqwest implementation is
//! exercised against a one-shot local TCP server.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use sff_core::http::{HttpClient, HttpError, HttpMethod, HttpRequest, ReqwestClient};

/// Serves one HTTP/1.1 response after `delay`, returning the request head.
fn spawn_server(response: &'static str, delay: Duration) -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0u8; 2048];
        let mut request = String::new();
        loop {
            let read = stream.read(&mut buffer).unwrap_or(0);
            if read == 0 {
                break;
            }
            request.push_str(&String::from_utf8_lossy(&buffer[..read]));
            if request.contains("\r\n\r\n") {
                break;
            }
        }
        let content_length = request
            .lines()
            .find_map(|line| {
                line.to_lowercase()
                    .strip_prefix("content-length:")
                    .and_then(|value| value.trim().parse::<usize>().ok())
            })
            .unwrap_or(0);
        if let Some((head, body)) = request.split_once("\r\n\r\n") {
            let head_len = head.len() + 4;
            let mut full = request.clone();
            while full.len() < head_len + content_length && body.len() < content_length {
                let read = stream.read(&mut buffer).unwrap_or(0);
                if read == 0 {
                    break;
                }
                full.push_str(&String::from_utf8_lossy(&buffer[..read]));
            }
            thread::sleep(delay);
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
            return full;
        }
        thread::sleep(delay);
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
        request
    });
    (format!("http://{addr}/payload"), handle)
}

#[test]
fn reqwest_client_returns_status_body_and_sends_headers() {
    let (url, handle) = spawn_server(
        "HTTP/1.1 200 OK\r\nContent-Length: 7\r\nContent-Type: application/json\r\n\r\n{\"a\":1}",
        Duration::ZERO,
    );
    let client = ReqwestClient::new().unwrap();
    let request = HttpRequest {
        method: HttpMethod::Get,
        url: url.clone(),
        headers: vec![("x-api-key".to_string(), "secret".to_string())],
        form: Vec::new(),
        json: None,
        body: None,
        timeout_ms: Some(5_000),
    };
    let response = client.send(&request).unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"{\"a\":1}");
    assert_eq!(response.json().unwrap()["a"], 1);
    let sent = handle.join().unwrap();
    assert!(sent.starts_with("GET /payload HTTP/1.1"));
    assert!(sent.to_lowercase().contains("x-api-key: secret"));
    assert!(sent.to_lowercase().contains("user-agent: steamidra/"));
}

#[test]
fn reqwest_client_passes_non_success_status_through() {
    let (url, handle) = spawn_server(
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n",
        Duration::ZERO,
    );
    let client = ReqwestClient::new().unwrap();
    let response = client
        .send(&HttpRequest {
            method: HttpMethod::Get,
            url,
            headers: Vec::new(),
            form: Vec::new(),
            json: None,
            body: None,
            timeout_ms: Some(5_000),
        })
        .unwrap();
    assert_eq!(response.status, 404);
    assert!(response.body.is_empty());
    assert!(response.json().is_none());
    handle.join().unwrap();
}

#[test]
fn reqwest_client_posts_form_data() {
    let (url, handle) = spawn_server(
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}",
        Duration::ZERO,
    );
    let client = ReqwestClient::new().unwrap();
    let request = HttpRequest::post_form(
        url,
        vec![
            ("key".to_string(), "abc".to_string()),
            ("collectioncount".to_string(), "1".to_string()),
        ],
    );
    let response = client.send(&request).unwrap();
    assert_eq!(response.status, 200);
    let sent = handle.join().unwrap();
    assert!(sent.starts_with("POST /payload HTTP/1.1"));
    assert!(
        sent.to_lowercase()
            .contains("content-type: application/x-www-form-urlencoded")
    );
    assert!(sent.ends_with("key=abc&collectioncount=1"));
}

#[test]
fn reqwest_client_times_out_requests() {
    let (url, handle) = spawn_server(
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
        Duration::from_millis(600),
    );
    let client = ReqwestClient::new().unwrap();
    let error = client
        .send(&HttpRequest {
            method: HttpMethod::Get,
            url,
            headers: Vec::new(),
            form: Vec::new(),
            json: None,
            body: None,
            timeout_ms: Some(100),
        })
        .unwrap_err();
    assert!(matches!(error, HttpError::Timeout(_)), "got {error:?}");
    handle.join().unwrap();
}

#[test]
fn reqwest_client_reports_connection_errors() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let client = ReqwestClient::new().unwrap();
    let error = client
        .send(&HttpRequest::get(format!("http://{addr}/nope")))
        .unwrap_err();
    assert!(matches!(error, HttpError::Request(_)), "got {error:?}");
    assert!(!error.to_string().is_empty());
}

#[test]
fn reqwest_client_sends_patch_raw_body() {
    let (url, handle) = spawn_server(
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
        Duration::ZERO,
    );
    let client = ReqwestClient::new().unwrap();
    let request =
        HttpRequest::patch_bytes(url, "multipart/related; boundary=x", b"payload".to_vec());
    let response = client.send(&request).unwrap();
    assert_eq!(response.status, 200);
    let sent = handle.join().unwrap();
    assert!(sent.starts_with("PATCH /payload HTTP/1.1"));
    assert!(
        sent.to_lowercase()
            .contains("content-type: multipart/related; boundary=x")
    );
    assert!(sent.ends_with("payload"));
}
