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

//! Offline tests for the HTTP Google Drive client and OAuth token helpers.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::sync::Mutex;

use common::{FakeHttp, TempDir};
use sff_core::google_drive::{
    AUTH_URI, DRIVE_API_BASE, DRIVE_UPLOAD_BASE, DriveClient, DriveOpError, FOLDER_MIME,
    HttpDriveClient, OAuthClient, TOKEN_URI, authorization_url, ensure_access_token, exchange_code,
    is_token_valid, list_folder_index, load_token, refresh_token, resolve_client_config,
    save_token,
};
use sff_core::http::HttpMethod;
use url::Url;

fn url_with(base: &str, pairs: &[(&str, &str)]) -> String {
    let mut url = Url::parse(base).unwrap();
    url.query_pairs_mut().extend_pairs(pairs);
    url.to_string()
}

#[test]
fn token_roundtrip_python_format_and_client_config() {
    let dir = TempDir::new("gdrive_token");
    let path = dir.path().join("gdrive_token.json");
    fs::write(
        &path,
        r#"{"token":"old","refresh_token":"r1","expiry":"2030-01-02T03:04:05Z"}"#,
    )
    .unwrap();
    let token = load_token(&path).unwrap();
    assert_eq!(token.access_token, "old");
    assert_eq!(token.refresh_token, "r1");
    assert_eq!(token.expiry_epoch, Some(1_893_553_445.0));
    assert!(is_token_valid(&token, 1_700_000_000.0));
    assert!(!is_token_valid(&token, 1_893_553_445.0));

    let saved = dir.path().join("sub").join("saved.json");
    save_token(&saved, &token).unwrap();
    let raw: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&saved).unwrap()).unwrap();
    assert_eq!(raw["token"], "old");
    assert_eq!(raw["refresh_token"], "r1");
    assert_eq!(raw["expiry"], "2030-01-02T03:04:05Z");
    let reloaded = load_token(&saved).unwrap();
    assert_eq!(reloaded.access_token, "old");
    assert_eq!(reloaded.refresh_token, "r1");
    assert_eq!(reloaded.expiry_epoch, Some(1_893_553_445.0));
    assert!(load_token(&dir.path().join("missing.json")).is_none());

    let env_calls = Mutex::new(Vec::new());
    let env = |name: &str| {
        env_calls.lock().unwrap().push(name.to_string());
        match name {
            "SFF_GDRIVE_CLIENT_ID" => Some("env-id".to_string()),
            "SFF_GDRIVE_CLIENT_SECRET" => Some("env-secret".to_string()),
            _ => None,
        }
    };
    let client = resolve_client_config(dir.path(), &env).unwrap();
    assert_eq!(client.client_id, "env-id");
    assert_eq!(client.client_secret, "env-secret");

    let no_env = |_name: &str| None;
    assert!(resolve_client_config(dir.path(), &no_env).is_none());
    fs::write(
        dir.path().join("gdrive_client.json"),
        r#"{"client_id":"file-id","client_secret":"file-secret"}"#,
    )
    .unwrap();
    let client = resolve_client_config(dir.path(), &no_env).unwrap();
    assert_eq!(client.client_id, "file-id");
    assert_eq!(client.client_secret, "file-secret");
}

#[test]
fn oauth_url_exchange_refresh_and_ensure_token() {
    let url = authorization_url("cid", "http://localhost:8080", Some("xyz"));
    let parsed = Url::parse(&url).unwrap();
    assert_eq!(parsed.scheme(), "https");
    assert_eq!(parsed.host_str(), Some("accounts.google.com"));
    let pairs: std::collections::BTreeMap<String, String> =
        parsed.query_pairs().into_owned().collect();
    assert_eq!(pairs.get("response_type").map(String::as_str), Some("code"));
    assert_eq!(pairs.get("client_id").map(String::as_str), Some("cid"));
    assert_eq!(
        pairs.get("redirect_uri").map(String::as_str),
        Some("http://localhost:8080")
    );
    assert_eq!(
        pairs.get("scope").map(String::as_str),
        Some("https://www.googleapis.com/auth/drive.file")
    );
    assert_eq!(
        pairs.get("access_type").map(String::as_str),
        Some("offline")
    );
    assert_eq!(pairs.get("prompt").map(String::as_str), Some("consent"));
    assert_eq!(pairs.get("state").map(String::as_str), Some("xyz"));
    assert!(authorization_url("cid", "http://localhost", None).starts_with(AUTH_URI));

    let client = OAuthClient {
        client_id: "cid".to_string(),
        client_secret: "sec".to_string(),
    };
    let exchange_http = FakeHttp::new().route(
        TOKEN_URI,
        200,
        r#"{"access_token":"acc","refresh_token":"ref","expires_in":3600,"token_type":"Bearer","scope":"dir"}"#,
    );
    let token = exchange_code(
        &exchange_http,
        &client,
        "the-code",
        "http://localhost:8080",
        1000.0,
    )
    .unwrap();
    assert_eq!(token.access_token, "acc");
    assert_eq!(token.refresh_token, "ref");
    assert_eq!(token.expiry_epoch, Some(4600.0));
    let request = exchange_http.requests().remove(0);
    assert_eq!(request.method, HttpMethod::Post);
    assert!(
        request
            .form
            .contains(&("grant_type".to_string(), "authorization_code".to_string()))
    );
    assert!(
        request
            .form
            .contains(&("code".to_string(), "the-code".to_string()))
    );
    assert!(
        request
            .form
            .contains(&("client_secret".to_string(), "sec".to_string()))
    );

    let refresh_http = FakeHttp::new().route(
        TOKEN_URI,
        200,
        r#"{"access_token":"acc2","expires_in":1800,"token_type":"Bearer"}"#,
    );
    let refreshed = refresh_token(&refresh_http, &client, &token, 2000.0).unwrap();
    assert_eq!(refreshed.access_token, "acc2");
    assert_eq!(refreshed.refresh_token, "ref");
    assert_eq!(refreshed.expiry_epoch, Some(3800.0));
    let request = refresh_http.requests().remove(0);
    assert!(
        request
            .form
            .contains(&("grant_type".to_string(), "refresh_token".to_string()))
    );
    assert!(
        request
            .form
            .contains(&("refresh_token".to_string(), "ref".to_string()))
    );
    assert_eq!(refresh_http.request_count(), 1);

    let dir = TempDir::new("gdrive_ensure");
    let token_path = dir.path().join("gdrive_token.json");
    fs::write(
        &token_path,
        r#"{"token":"expired","refresh_token":"ref","expiry":"1970-01-01T00:00:00Z"}"#,
    )
    .unwrap();
    let http = FakeHttp::new().route(
        TOKEN_URI,
        200,
        r#"{"access_token":"new","expires_in":3600}"#,
    );
    let ensured = ensure_access_token(&http, dir.path(), &client, 5000.0).unwrap();
    assert_eq!(ensured.access_token, "new");
    assert_eq!(ensured.expiry_epoch, Some(8600.0));
    let saved = load_token(&token_path).unwrap();
    assert_eq!(saved.access_token, "new");
    assert_eq!(saved.refresh_token, "ref");

    let missing = TempDir::new("gdrive_missing");
    let error = ensure_access_token(&http, missing.path(), &client, 5000.0).unwrap_err();
    assert_eq!(error, DriveOpError::Unauthorized);
}

#[test]
fn http_drive_client_lists_paginates_creates_uploads_and_downloads() {
    let page_query = "'parent1' in parents and trashed=false";
    let page1_url = url_with(
        &format!("{DRIVE_API_BASE}/files"),
        &[
            ("q", page_query),
            ("fields", "nextPageToken,files(id,name,mimeType,size)"),
            ("pageSize", "1000"),
        ],
    );
    let page2_url = url_with(
        &format!("{DRIVE_API_BASE}/files"),
        &[
            ("q", page_query),
            ("fields", "nextPageToken,files(id,name,mimeType,size)"),
            ("pageSize", "1000"),
            ("pageToken", "p2"),
        ],
    );
    let list_http = FakeHttp::new()
        .route(
            &page1_url,
            200,
            r#"{"nextPageToken":"p2","files":[{"id":"f1","name":"a.sav","mimeType":"application/octet-stream","size":"12"},{"id":"d1","name":"Sub","mimeType":"application/vnd.google-apps.folder"}]}"#,
        )
        .route(
            &page2_url,
            200,
            r#"{"files":[{"id":"f2","name":"b.sav","mimeType":"application/octet-stream","size":"3"}]}"#,
        );
    let client = HttpDriveClient::new(&list_http, "tok");
    let items = client.list_children("parent1").unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].name, "a.sav");
    assert_eq!(items[0].size, Some(12));
    assert_eq!(items[1].mime_type, FOLDER_MIME);
    assert_eq!(items[2].id, "f2");
    let requests = list_http.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(
        requests[0]
            .headers
            .iter()
            .find(|(name, _)| name == "authorization")
            .map(|(_, value)| value.as_str()),
        Some("Bearer tok")
    );
    let index = list_folder_index(&client, "parent1");
    assert_eq!(index.get("a.sav"), Some(&("f1".to_string(), 12)));
    assert!(!index.contains_key("Sub"));

    let create_url = url_with(&format!("{DRIVE_API_BASE}/files"), &[("fields", "id")]);
    let create_http = FakeHttp::new().route(&create_url, 200, r#"{"id":"folder-new"}"#);
    let client = HttpDriveClient::new(&create_http, "tok");
    assert_eq!(
        client.create_folder("Backups", "root").unwrap(),
        "folder-new"
    );
    let request = create_http.requests().remove(0);
    assert_eq!(request.method, HttpMethod::Post);
    let body: serde_json::Value = serde_json::from_str(request.json.as_ref().unwrap()).unwrap();
    assert_eq!(body["name"], "Backups");
    assert_eq!(body["mimeType"], FOLDER_MIME);
    assert_eq!(body["parents"][0], "root");

    let dir = TempDir::new("gdrive_upload");
    let local = dir.path().join("save.dat");
    fs::write(&local, b"hello-drive").unwrap();
    let upload_http = FakeHttp::new().route_prefix(
        &format!("{DRIVE_UPLOAD_BASE}/files"),
        200,
        r#"{"id":"uploaded"}"#,
    );
    let client = HttpDriveClient::new(&upload_http, "tok");
    client
        .upload_file(&local, "save.dat", "parent", None)
        .unwrap();
    client
        .upload_file(&local, "save.dat", "parent", Some("file-9"))
        .unwrap();
    let upload_requests = upload_http.requests();
    assert_eq!(upload_requests.len(), 2);
    let request = &upload_requests[0];
    assert_eq!(request.method, HttpMethod::Post);
    assert!(
        request
            .headers
            .iter()
            .any(|(name, value)| name == "content-type"
                && value.starts_with("multipart/related; boundary="))
    );
    let body = String::from_utf8_lossy(request.body.as_ref().unwrap()).into_owned();
    assert!(body.contains("\"name\":\"save.dat\""));
    assert!(body.contains("\"parents\":[\"parent\"]"));
    assert!(body.contains("hello-drive"));
    let request = &upload_requests[1];
    assert_eq!(request.method, HttpMethod::Patch);
    assert!(request.url.contains("/files/file-9?"));

    let media_url = url_with(
        &format!("{DRIVE_API_BASE}/files/file-1"),
        &[("alt", "media")],
    );
    let download_http = FakeHttp::new().route(&media_url, 200, b"downloaded-bytes".to_vec());
    let client = HttpDriveClient::new(&download_http, "tok");
    assert_eq!(
        client.get_media_bytes("file-1").unwrap(),
        b"downloaded-bytes"
    );
    let dest = dir.path().join("nested").join("out.bin");
    client.download_file("file-1", &dest).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), b"downloaded-bytes");
}

#[test]
fn http_drive_client_maps_http_errors() {
    let list_url = url_with(
        &format!("{DRIVE_API_BASE}/files"),
        &[
            ("q", "'root' in parents and trashed=false"),
            ("fields", "nextPageToken,files(id,name,mimeType,size)"),
            ("pageSize", "1000"),
        ],
    );
    for (status, expected) in [
        (401, DriveOpError::Unauthorized),
        (403, DriveOpError::Unauthorized),
        (409, DriveOpError::Conflict),
        (429, DriveOpError::RateLimited),
    ] {
        let http = FakeHttp::new().route(&list_url, status, "{}");
        let client = HttpDriveClient::new(&http, "tok");
        assert_eq!(client.list_children("root").unwrap_err(), expected);
    }
    let http = FakeHttp::new().route(&list_url, 500, r#"{"error":{"message":"boom"}}"#);
    let client = HttpDriveClient::new(&http, "tok");
    let error = client.list_children("root").unwrap_err();
    assert!(error.to_string().contains("500"));
    let media_url = url_with(&format!("{DRIVE_API_BASE}/files/bad"), &[("alt", "media")]);
    let http = FakeHttp::new().route(&media_url, 404, "{}");
    let client = HttpDriveClient::new(&http, "tok");
    assert!(matching_other(&client.get_media_bytes("bad").unwrap_err()));
}

fn matching_other(error: &DriveOpError) -> bool {
    matches!(error, DriveOpError::Other(_))
}
