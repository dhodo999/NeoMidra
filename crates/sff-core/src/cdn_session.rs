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

//! Concrete Steam CDN session backed by the public Content Server Directory
//! Web API. Manifest request codes and CDN auth tokens come from an optional
//! [`CdnCredentials`] implementation (normally supplied by a Steam CM
//! session); when absent, downloads still use supplied manifest bytes and
//! unauthenticated chunk URLs.

use std::sync::Mutex;

use serde_json::Value;

use crate::http::{HttpClient, HttpRequest};
use crate::native_downloader::{CdnServer, CdnSession};

/// Public Steam Content Server Directory endpoint for pipe servers.
pub const SERVERS_URL: &str =
    "https://api.steampowered.com/IContentServerDirectoryService/GetServersForSteamPipe/v1/";

/// Well-known fallback CDN host when server discovery fails.
pub const FALLBACK_HOST: &str = "steampipe.akamaized.net";

/// Optional CM-derived credentials for manifest request codes and CDN tokens.
pub trait CdnCredentials {
    /// Manifest request code for `(app_id, depot_id, manifest_gid)`.
    fn request_code(&self, app_id: u64, depot_id: u64, manifest_gid: u64) -> Option<u64>;
    /// CDN auth token query suffix for `host` (for example `?t=...`).
    fn auth_token(&self, app_id: u64, depot_id: u64, host: &str) -> Option<String>;
}

/// Builds the server-directory URL for a cell and server cap.
pub fn servers_url(cell_id: u32, max_servers: u32) -> String {
    format!("{SERVERS_URL}?cell_id={cell_id}&max_servers={max_servers}")
}

/// Parses the JSON response of `GetServersForSteamPipe`, preserving order.
pub fn parse_servers_response(body: &[u8]) -> Vec<CdnServer> {
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return Vec::new();
    };
    let Some(entries) = value
        .get("response")
        .and_then(|response| response.get("servers"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut servers = Vec::new();
    for entry in entries {
        let Some(host) = entry
            .get("host")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|host| !host.is_empty())
        else {
            continue;
        };
        let https_support = entry
            .get("https_support")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        let https = https_support == "mandatory";
        let num_entries = entry
            .get("num_entries_in_client_list")
            .and_then(Value::as_u64)
            .map(|count| count.min(u64::from(u32::MAX)) as u32)
            .filter(|count| *count > 0)
            .unwrap_or(1);
        servers.push(CdnServer {
            host: host.to_string(),
            https,
            num_entries,
        });
    }
    servers
}

/// Builds the probe URL used to measure a CDN server's response latency.
pub fn probe_url(server: &CdnServer) -> String {
    let scheme = if server.https { "https" } else { "http" };
    let default_port = if server.https { 443 } else { 80 };
    let host = if server.host.contains(':') {
        server.host.clone()
    } else {
        format!("{}:{default_port}", server.host)
    };
    format!("{scheme}://{host}/depot/0/chunk/{}", "0".repeat(40))
}

/// Stable ranks servers by an injected latency probe (milliseconds);
/// unreachable servers (`None`) keep their relative order at the end.
pub fn rank_servers_by(
    servers: &[CdnServer],
    mut probe: impl FnMut(&CdnServer) -> Option<u64>,
) -> Vec<CdnServer> {
    let mut scored: Vec<(usize, Option<u64>, CdnServer)> = servers
        .iter()
        .enumerate()
        .map(|(index, server)| (index, probe(server), server.clone()))
        .collect();
    scored.sort_by_key(|(index, latency, _)| {
        (latency.is_none(), latency.unwrap_or(u64::MAX), *index)
    });
    scored.into_iter().map(|(_, _, server)| server).collect()
}

/// Probes each server twice with an HTTP request and ranks by best latency.
pub fn probe_servers_with(http: &dyn HttpClient, servers: &[CdnServer]) -> Vec<CdnServer> {
    rank_servers_by(servers, |server| {
        let url = probe_url(server);
        let mut best: Option<u64> = None;
        for _ in 0..2 {
            let started = std::time::Instant::now();
            let request = HttpRequest::get(url.clone()).timeout_ms(2_500);
            if http.send(&request).is_ok() {
                let elapsed = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
                best = Some(best.map_or(elapsed, |current| current.min(elapsed)));
            }
        }
        best
    })
}

/// Concrete [`CdnSession`] using the public Steam Web API for server discovery.
pub struct SteamCdnSession<'a> {
    http: &'a dyn HttpClient,
    cell_id: u32,
    max_servers: u32,
    credentials: Option<&'a dyn CdnCredentials>,
    probe: bool,
    servers_cache: Mutex<Option<Vec<CdnServer>>>,
}

impl<'a> SteamCdnSession<'a> {
    /// Creates a session for `cell_id` using the default 20-server cap.
    pub fn new(http: &'a dyn HttpClient, cell_id: u32) -> SteamCdnSession<'a> {
        SteamCdnSession {
            http,
            cell_id,
            max_servers: 20,
            credentials: None,
            probe: false,
            servers_cache: Mutex::new(None),
        }
    }

    /// Overrides the requested maximum server count.
    pub fn with_max_servers(mut self, max_servers: u32) -> SteamCdnSession<'a> {
        self.max_servers = max_servers;
        self
    }

    /// Supplies CM-derived request-code/auth-token credentials.
    pub fn with_credentials(mut self, credentials: &'a dyn CdnCredentials) -> SteamCdnSession<'a> {
        self.credentials = Some(credentials);
        self
    }

    /// Enables HTTP latency probing of discovered servers.
    pub fn with_probing(mut self, enabled: bool) -> SteamCdnSession<'a> {
        self.probe = enabled;
        self
    }

    fn fetch_servers(&self) -> Vec<CdnServer> {
        let request = HttpRequest::get(servers_url(self.cell_id, self.max_servers))
            .header("Accept", "application/json")
            .timeout_ms(10_000);
        match self.http.send(&request) {
            Ok(response) if response.is_success() => parse_servers_response(&response.body),
            _ => Vec::new(),
        }
    }
}

impl CdnSession for SteamCdnSession<'_> {
    fn servers(&self) -> Vec<CdnServer> {
        let cached = {
            let guard = self
                .servers_cache
                .lock()
                .unwrap_or_else(|err| err.into_inner());
            guard.clone()
        };
        if let Some(servers) = cached {
            return servers;
        }
        let mut servers = self.fetch_servers();
        if servers.is_empty() {
            servers.push(CdnServer {
                host: FALLBACK_HOST.to_string(),
                https: false,
                num_entries: 1,
            });
        } else if self.probe {
            servers = probe_servers_with(self.http, &servers);
        }
        let mut guard = self
            .servers_cache
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        *guard = Some(servers.clone());
        servers
    }

    fn request_code(&self, app_id: u64, depot_id: u64, manifest_gid: u64) -> Option<u64> {
        self.credentials
            .and_then(|creds| creds.request_code(app_id, depot_id, manifest_gid))
    }

    fn auth_token(&self, app_id: u64, depot_id: u64, host: &str) -> Option<String> {
        self.credentials
            .and_then(|creds| creds.auth_token(app_id, depot_id, host))
    }
}
