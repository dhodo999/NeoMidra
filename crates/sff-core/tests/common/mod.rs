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

//! Shared test helpers: a self-cleaning temp directory.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Unique directory under the OS temp dir, removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut dir = std::env::temp_dir();
        dir.push(format!("sff-core-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

use std::io::Write;
use std::sync::Mutex;

use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};

enum RouteMatch {
    Exact(String),
    Prefix(String),
}

/// Offline [`HttpClient`] answering from a fixed route table and recording
/// every request it receives.
pub struct FakeHttp {
    routes: Vec<(RouteMatch, HttpResponse)>,
    requests: Mutex<Vec<HttpRequest>>,
}

impl FakeHttp {
    pub fn new() -> FakeHttp {
        FakeHttp {
            routes: Vec::new(),
            requests: Mutex::new(Vec::new()),
        }
    }

    pub fn route(mut self, url: &str, status: u16, body: impl Into<Vec<u8>>) -> FakeHttp {
        self.routes.push((
            RouteMatch::Exact(url.to_string()),
            HttpResponse {
                status,
                body: body.into(),
                headers: Vec::new(),
            },
        ));
        self
    }

    pub fn route_prefix(mut self, prefix: &str, status: u16, body: impl Into<Vec<u8>>) -> FakeHttp {
        self.routes.push((
            RouteMatch::Prefix(prefix.to_string()),
            HttpResponse {
                status,
                body: body.into(),
                headers: Vec::new(),
            },
        ));
        self
    }

    pub fn route_with_headers(
        mut self,
        url: &str,
        status: u16,
        headers: &[(&str, &str)],
        body: impl Into<Vec<u8>>,
    ) -> FakeHttp {
        self.routes.push((
            RouteMatch::Exact(url.to_string()),
            HttpResponse {
                status,
                body: body.into(),
                headers: headers
                    .iter()
                    .map(|(name, value)| (name.to_string(), value.to_string()))
                    .collect(),
            },
        ));
        self
    }

    pub fn requests(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }

    pub fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

impl HttpClient for FakeHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        self.requests.lock().unwrap().push(request.clone());
        for (matcher, response) in &self.routes {
            let matched = match matcher {
                RouteMatch::Exact(url) => url == &request.url,
                RouteMatch::Prefix(prefix) => request.url.starts_with(prefix),
            };
            if matched {
                return Ok(response.clone());
            }
        }
        Err(HttpError::Request(format!(
            "fake http: no route for {}",
            request.url
        )))
    }
}

/// Builds a deflated ZIP from `(member name, bytes)` pairs.
pub fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}
