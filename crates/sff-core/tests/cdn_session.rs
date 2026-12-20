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

//! Tests for the concrete Web-API CDN session.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::FakeHttp;
use serde_json::json;
use sff_core::cdn_session::{
    CdnCredentials, SteamCdnSession, parse_servers_response, probe_servers_with, probe_url,
    rank_servers_by, servers_url,
};
use sff_core::native_downloader::{CdnServer, CdnSession};

struct FakeCredentials {
    code: Option<u64>,
    token: Option<String>,
}

impl CdnCredentials for FakeCredentials {
    fn request_code(&self, _app_id: u64, _depot_id: u64, _manifest_gid: u64) -> Option<u64> {
        self.code
    }

    fn auth_token(&self, _app_id: u64, _depot_id: u64, _host: &str) -> Option<String> {
        self.token.clone()
    }
}

#[test]
fn servers_url_and_response_parser_handle_server_fields() {
    assert_eq!(
        servers_url(42, 4),
        "https://api.steampowered.com/IContentServerDirectoryService/GetServersForSteamPipe/v1/?cell_id=42&max_servers=4"
    );
    let body = json!({
        "response": {
            "servers": [
                {
                    "host": "cache1.test",
                    "https_support": "mandatory",
                    "num_entries_in_client_list": 3
                },
                {
                    "host": "cache2.test",
                    "https_support": "optional",
                },
                {
                    "host": "",
                    "https_support": "mandatory"
                },
                {
                    "https_support": "mandatory"
                }
            ]
        }
    });
    let servers = parse_servers_response(body.to_string().as_bytes());
    assert_eq!(
        servers,
        vec![
            CdnServer {
                host: "cache1.test".to_string(),
                https: true,
                num_entries: 3,
            },
            CdnServer {
                host: "cache2.test".to_string(),
                https: false,
                num_entries: 1,
            },
        ]
    );
    assert!(parse_servers_response(b"not json").is_empty());
    assert!(parse_servers_response(b"{}").is_empty());
    assert!(parse_servers_response(br#"{"response":{"servers":[]}}"#).is_empty());
}

#[test]
fn steam_cdn_session_fetches_caches_servers_and_delegates_credentials() {
    let url = servers_url(0, 20);
    let http = FakeHttp::new().route(
        &url,
        200,
        json!({
            "response": {
                "servers": [
                    {"host": "cache1.test", "https_support": "mandatory", "num_entries_in_client_list": 1},
                    {"host": "cache2.test", "https_support": "optional", "num_entries_in_client_list": 2}
                ]
            }
        })
        .to_string(),
    );
    let creds = FakeCredentials {
        code: Some(777),
        token: Some("?t=token".to_string()),
    };
    let session = SteamCdnSession::new(&http, 0).with_credentials(&creds);
    let first = session.servers();
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].host, "cache1.test");
    assert!(first[0].https);
    assert_eq!(first[1].num_entries, 2);
    let second = session.servers();
    assert_eq!(second, first);
    assert_eq!(http.request_count(), 1);
    assert_eq!(session.request_code(100, 200, 300), Some(777));
    assert_eq!(
        session.auth_token(100, 200, "cache1.test").as_deref(),
        Some("?t=token")
    );

    let no_creds = SteamCdnSession::new(&http, 0);
    assert_eq!(no_creds.request_code(100, 200, 300), None);
    assert_eq!(no_creds.auth_token(100, 200, "cache1.test"), None);
}

#[test]
fn steam_cdn_session_falls_back_to_steampipe_and_honours_max_servers() {
    let url = servers_url(7, 5);
    let http = FakeHttp::new().route(
        &url,
        200,
        json!({
            "response": {
                "servers": [
                    {"host": "slow.test", "https_support": "mandatory"},
                    {"host": "other.test", "https_support": "optional"}
                ]
            }
        })
        .to_string(),
    );
    let session = SteamCdnSession::new(&http, 7).with_max_servers(5);
    let servers = session.servers();
    assert_eq!(servers.len(), 2);
    assert_eq!(http.request_count(), 1);

    let failing_http = FakeHttp::new();
    let fallback = SteamCdnSession::new(&failing_http, 0).servers();
    assert_eq!(
        fallback,
        vec![CdnServer {
            host: "steampipe.akamaized.net".to_string(),
            https: false,
            num_entries: 1,
        }]
    );
    assert_eq!(failing_http.request_count(), 1);
    assert_eq!(fallback, SteamCdnSession::new(&failing_http, 0).servers());
}

#[test]
fn server_ranking_orders_by_probe_latency_and_keeps_failures_last() {
    let servers = vec![
        CdnServer {
            host: "slow.test".to_string(),
            https: false,
            num_entries: 1,
        },
        CdnServer {
            host: "fast.test".to_string(),
            https: true,
            num_entries: 1,
        },
        CdnServer {
            host: "dead.test".to_string(),
            https: false,
            num_entries: 1,
        },
        CdnServer {
            host: "mid.test".to_string(),
            https: false,
            num_entries: 1,
        },
    ];
    let ranked = rank_servers_by(&servers, |server| match server.host.as_str() {
        "slow.test" => Some(300),
        "fast.test" => Some(10),
        "mid.test" => Some(120),
        _ => None,
    });
    let hosts: Vec<&str> = ranked.iter().map(|server| server.host.as_str()).collect();
    assert_eq!(
        hosts,
        vec!["fast.test", "mid.test", "slow.test", "dead.test"]
    );
    assert!(probe_url(&servers[1]).starts_with("https://fast.test:443/depot/0/chunk/"));
    assert!(probe_url(&servers[0]).starts_with("http://slow.test:80/depot/0/chunk/"));

    let http = FakeHttp::new()
        .route_prefix("http://slow.test:80/depot/0/chunk/", 404, b"")
        .route_prefix("https://fast.test:443/depot/0/chunk/", 404, b"");
    let probed = probe_servers_with(&http, &servers);
    let hosts: Vec<&str> = probed.iter().map(|server| server.host.as_str()).collect();
    assert_eq!(hosts.len(), 4);
    assert!(hosts[..2].contains(&"fast.test"));
    assert!(hosts[..2].contains(&"slow.test"));
    assert_eq!(hosts[2], "dead.test");
    assert_eq!(hosts[3], "mid.test");
    assert_eq!(http.request_count(), 8);
}
