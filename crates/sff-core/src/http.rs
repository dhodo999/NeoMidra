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

//! HTTP client boundary.
//!
//! Every network call in the ported providers goes through the [`HttpClient`]
//! trait so tests stay offline. [`ReqwestClient`] is the real implementation:
//! blocking reqwest over rustls, following redirects and advertising the
//! `SteaMidra/<version>` user agent (the Python tree sent httpx's default).

use std::fmt;
use std::time::Duration;

use serde_json::Value;

/// HTTP method of an outgoing request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    /// GET request.
    Get,
    /// POST request with a form-encoded, JSON or raw body.
    Post,
    /// PATCH request with a raw or JSON body.
    Patch,
}

/// Outgoing request description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    /// Request method.
    pub method: HttpMethod,
    /// Absolute URL.
    pub url: String,
    /// Extra request headers as `(name, value)` pairs.
    pub headers: Vec<(String, String)>,
    /// Form fields sent url-encoded on POST requests.
    pub form: Vec<(String, String)>,
    /// Raw JSON body sent with `Content-Type: application/json` on POST.
    pub json: Option<String>,
    /// Raw request body sent verbatim with any method.
    pub body: Option<Vec<u8>>,
    /// Per-request timeout in milliseconds; `None` uses the client default.
    pub timeout_ms: Option<u64>,
}

impl HttpRequest {
    /// A plain GET with no extra headers or timeout override.
    pub fn get(url: impl Into<String>) -> HttpRequest {
        HttpRequest {
            method: HttpMethod::Get,
            url: url.into(),
            headers: Vec::new(),
            form: Vec::new(),
            json: None,
            body: None,
            timeout_ms: None,
        }
    }

    /// A POST whose body is the url-encoded `form` pairs.
    pub fn post_form(url: impl Into<String>, form: Vec<(String, String)>) -> HttpRequest {
        HttpRequest {
            method: HttpMethod::Post,
            url: url.into(),
            headers: Vec::new(),
            form,
            json: None,
            body: None,
            timeout_ms: None,
        }
    }

    /// A POST whose body is a JSON string.
    pub fn post_json(url: impl Into<String>, json: impl Into<String>) -> HttpRequest {
        HttpRequest {
            method: HttpMethod::Post,
            url: url.into(),
            headers: vec![("content-type".to_string(), "application/json".to_string())],
            form: Vec::new(),
            json: Some(json.into()),
            body: None,
            timeout_ms: None,
        }
    }

    /// A POST with a raw body and content type.
    pub fn post_bytes(
        url: impl Into<String>,
        content_type: impl Into<String>,
        body: impl Into<Vec<u8>>,
    ) -> HttpRequest {
        HttpRequest {
            method: HttpMethod::Post,
            url: url.into(),
            headers: vec![("content-type".to_string(), content_type.into())],
            form: Vec::new(),
            json: None,
            body: Some(body.into()),
            timeout_ms: None,
        }
    }

    /// A PATCH with a raw body and content type.
    pub fn patch_bytes(
        url: impl Into<String>,
        content_type: impl Into<String>,
        body: impl Into<Vec<u8>>,
    ) -> HttpRequest {
        HttpRequest {
            method: HttpMethod::Patch,
            url: url.into(),
            headers: vec![("content-type".to_string(), content_type.into())],
            form: Vec::new(),
            json: None,
            body: Some(body.into()),
            timeout_ms: None,
        }
    }

    /// Adds a header to the request.
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> HttpRequest {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Sets the per-request timeout in milliseconds.
    pub fn timeout_ms(mut self, timeout_ms: u64) -> HttpRequest {
        self.timeout_ms = Some(timeout_ms);
        self
    }
}

/// Response bytes plus status code; redirects are already followed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    /// HTTP status code.
    pub status: u16,
    /// Raw response body.
    pub body: Vec<u8>,
    /// Response headers as `(name, value)` pairs.
    pub headers: Vec<(String, String)>,
}

impl HttpResponse {
    /// True for 2xx status codes.
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// Parses the body as JSON, returning `None` on invalid JSON.
    pub fn json(&self) -> Option<Value> {
        serde_json::from_slice(&self.body).ok()
    }
}

/// Failure from an [`HttpClient`] call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    /// The client could not be built.
    Builder(String),
    /// The request failed before a response arrived.
    Request(String),
    /// The request exceeded its timeout.
    Timeout(String),
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HttpError::Builder(message) => write!(f, "http client error: {message}"),
            HttpError::Request(message) => write!(f, "http request failed: {message}"),
            HttpError::Timeout(message) => write!(f, "http request timed out: {message}"),
        }
    }
}

impl std::error::Error for HttpError {}

/// Synchronous HTTP client boundary.
pub trait HttpClient: Send + Sync {
    /// Performs the request, following redirects.
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError>;
}

/// Blocking reqwest client over rustls.
#[derive(Debug, Clone)]
pub struct ReqwestClient {
    client: reqwest::blocking::Client,
}

impl ReqwestClient {
    /// Builds the shared client with redirects enabled and no default timeout.
    pub fn new() -> Result<ReqwestClient, HttpError> {
        let user_agent = format!("SteaMidra/{}", env!("CARGO_PKG_VERSION"));
        let client = reqwest::blocking::Client::builder()
            .user_agent(user_agent)
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .map_err(|err| HttpError::Builder(err.to_string()))?;
        Ok(ReqwestClient { client })
    }
}

impl HttpClient for ReqwestClient {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        let mut builder = match request.method {
            HttpMethod::Get => self.client.get(&request.url),
            HttpMethod::Post => match (&request.body, &request.json) {
                (Some(body), _) => self.client.post(&request.url).body(body.clone()),
                (None, Some(body)) => self.client.post(&request.url).body(body.clone()),
                (None, None) => self.client.post(&request.url).form(&request.form),
            },
            HttpMethod::Patch => self.client.patch(&request.url),
        };
        if request.method == HttpMethod::Patch
            && let Some(body) = &request.body
        {
            builder = builder.body(body.clone());
        }
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        if let Some(timeout_ms) = request.timeout_ms {
            builder = builder.timeout(Duration::from_millis(timeout_ms));
        }
        let response = builder.send().map_err(|err| {
            if err.is_timeout() {
                HttpError::Timeout(err.to_string())
            } else {
                HttpError::Request(err.to_string())
            }
        })?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_string(),
                    value.to_str().unwrap_or("").to_string(),
                )
            })
            .collect();
        let body = response
            .bytes()
            .map_err(|err| HttpError::Request(err.to_string()))?
            .to_vec();
        Ok(HttpResponse {
            status,
            body,
            headers,
        })
    }
}
