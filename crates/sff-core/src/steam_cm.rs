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

//! Steam CM credentials via `steamkit-rs`.
//!
//! A dedicated worker thread owns a Tokio current-thread runtime and an
//! anonymous `SteamClient`, answering blocking manifest-request-code and
//! CDN-auth-token requests. [`CachedCmCredentials`] adds per-key caching and
//! implements [`CdnCredentials`] for the native downloader.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;

use serde_json::{Map, Value, json};
use steamkit::base::generated::steam_language::EResult;
use steamkit::steam::handlers::steam_apps::steam_apps::{PICSRequest, SteamApps};
use steamkit::steam::handlers::steam_content::steam_content::SteamContent;
use steamkit::steam::handlers::steam_user::callbacks::LoggedOnCallback;
use steamkit::steam::handlers::steam_user::steam_user::SteamUser;
use steamkit::steam::steam_client::callbacks::{ConnectedCallback, DisconnectedCallback};
use steamkit::steam::steam_client::steam_client::SteamClient;
use steamkit::types::key_value::KeyValue;

use crate::cdn_session::CdnCredentials;
use crate::steam_client::CmClient;

/// How long an empty CDN auth token is remembered before asking the CM again.
pub const EMPTY_TOKEN_CACHE_SECS: u64 = 600;
/// Refresh cached CDN auth tokens this many seconds before they expire.
pub const TOKEN_EXPIRY_SKEW_SECS: u64 = 60;
/// Timeout applied to each individual CM unified-service request.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// Failure from a Steam CM credential request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CmError {
    /// No response arrived before the deadline.
    Timeout,
    /// Connecting to a CM server failed.
    Connect(String),
    /// Anonymous logon did not succeed.
    Logon(String),
    /// The worker stopped or the connection closed.
    Disconnected(String),
    /// The CM returned an unexpected or invalid response.
    Protocol(String),
    /// The worker thread or runtime could not start.
    Unavailable(String),
}

impl fmt::Display for CmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CmError::Timeout => write!(f, "Steam CM request timed out"),
            CmError::Connect(reason) => write!(f, "Steam CM connect failed: {reason}"),
            CmError::Logon(reason) => write!(f, "Steam CM anonymous logon failed: {reason}"),
            CmError::Disconnected(reason) => write!(f, "Steam CM disconnected: {reason}"),
            CmError::Protocol(reason) => write!(f, "Steam CM protocol error: {reason}"),
            CmError::Unavailable(reason) => write!(f, "Steam CM unavailable: {reason}"),
        }
    }
}

impl std::error::Error for CmError {}

/// CDN auth token plus its unix expiry timestamp (seconds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CdnAuthToken {
    /// Query suffix returned by Steam (empty when the CDN needs no token).
    pub token: String,
    /// Unix timestamp in seconds when the token expires.
    pub expires_at: u64,
}

/// Converts a PICS product-info key-value tree into JSON.
pub fn pics_key_values_to_json(node: &KeyValue) -> Value {
    if node.children().is_empty() {
        return Value::String(node.value().unwrap_or("").to_string());
    }
    let mut map = Map::new();
    for child in node.children() {
        if let Some(name) = child.name() {
            map.insert(name.to_string(), pics_key_values_to_json(child));
        }
    }
    Value::Object(map)
}

/// Blocking credential RPC boundary, testable without a live CM.
pub trait CmCredentialRpc: Send + Sync {
    /// Manifest request code for `(app_id, depot_id, manifest_gid)`.
    fn manifest_request_code(
        &self,
        app_id: u64,
        depot_id: u64,
        manifest_gid: u64,
    ) -> Result<u64, CmError>;
    /// CDN auth token query suffix for `host`.
    fn cdn_auth_token(
        &self,
        app_id: u64,
        depot_id: u64,
        host: &str,
    ) -> Result<CdnAuthToken, CmError>;
}

enum CmCommand {
    ManifestRequestCode {
        app_id: u64,
        depot_id: u64,
        manifest_gid: u64,
        reply: SyncSender<Result<u64, CmError>>,
    },
    CdnAuthToken {
        app_id: u64,
        depot_id: u64,
        host: String,
        reply: SyncSender<Result<CdnAuthToken, CmError>>,
    },
    ProductInfo {
        app_ids: Vec<u64>,
        timeout_secs: u64,
        reply: SyncSender<Result<Value, CmError>>,
    },
}

/// Blocking handle for a worker thread that owns an anonymous Steam CM session.
#[derive(Clone)]
pub struct SteamCmClient {
    commands: tokio::sync::mpsc::UnboundedSender<CmCommand>,
}

impl SteamCmClient {
    /// Starts the worker thread and waits until anonymous logon succeeds.
    pub fn connect(timeout: Duration) -> Result<SteamCmClient, CmError> {
        let (command_tx, command_rx) = tokio::sync::mpsc::unbounded_channel();
        let (startup_tx, startup_rx) = sync_channel(1);
        std::thread::Builder::new()
            .name("sff-steam-cm".to_string())
            .spawn(move || worker_main(timeout, command_rx, startup_tx))
            .map_err(|err| CmError::Unavailable(err.to_string()))?;
        let startup_timeout = timeout.saturating_add(Duration::from_secs(2));
        match startup_rx.recv_timeout(startup_timeout) {
            Ok(Ok(())) => Ok(SteamCmClient {
                commands: command_tx,
            }),
            Ok(Err(err)) => Err(err),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(CmError::Timeout),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(CmError::Disconnected(
                "Steam CM worker exited before logon".to_string(),
            )),
        }
    }

    fn request<T>(
        &self,
        build: impl FnOnce(SyncSender<Result<T, CmError>>) -> CmCommand,
    ) -> Result<T, CmError> {
        self.request_with_timeout(REQUEST_TIMEOUT, build)
    }

    fn request_with_timeout<T>(
        &self,
        timeout: Duration,
        build: impl FnOnce(SyncSender<Result<T, CmError>>) -> CmCommand,
    ) -> Result<T, CmError> {
        let (reply_tx, reply_rx) = sync_channel(1);
        self.commands
            .send(build(reply_tx))
            .map_err(|_| CmError::Disconnected("Steam CM worker stopped".to_string()))?;
        match reply_rx.recv_timeout(timeout.saturating_add(Duration::from_secs(2))) {
            Ok(result) => result,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(CmError::Timeout),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(CmError::Disconnected(
                "Steam CM worker dropped the request".to_string(),
            )),
        }
    }

    /// Requests PICS product info for the given app ids.
    pub fn request_product_info(
        &self,
        app_ids: &[u64],
        timeout_secs: u64,
    ) -> Result<Value, CmError> {
        let timeout = Duration::from_secs(timeout_secs.max(1));
        self.request_with_timeout(timeout, |reply| CmCommand::ProductInfo {
            app_ids: app_ids.to_vec(),
            timeout_secs,
            reply,
        })
    }
}

impl CmClient for SteamCmClient {
    fn request_app_info(&self, app_ids: &[u64], timeout_secs: u64) -> Option<Value> {
        self.request_product_info(app_ids, timeout_secs).ok()
    }
}

impl CmCredentialRpc for SteamCmClient {
    fn manifest_request_code(
        &self,
        app_id: u64,
        depot_id: u64,
        manifest_gid: u64,
    ) -> Result<u64, CmError> {
        self.request(|reply| CmCommand::ManifestRequestCode {
            app_id,
            depot_id,
            manifest_gid,
            reply,
        })
    }

    fn cdn_auth_token(
        &self,
        app_id: u64,
        depot_id: u64,
        host: &str,
    ) -> Result<CdnAuthToken, CmError> {
        self.request(|reply| CmCommand::CdnAuthToken {
            app_id,
            depot_id,
            host: host.to_string(),
            reply,
        })
    }
}

fn worker_main(
    timeout: Duration,
    mut commands: tokio::sync::mpsc::UnboundedReceiver<CmCommand>,
    startup: SyncSender<Result<(), CmError>>,
) {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            let _ = startup.send(Err(CmError::Unavailable(err.to_string())));
            return;
        }
    };
    runtime.block_on(async move {
        let client = SteamClient::new();
        let user = match client.get_required_handler::<SteamUser>() {
            Ok(handler) => handler,
            Err(err) => {
                let _ = startup.send(Err(CmError::Unavailable(err.to_string())));
                return;
            }
        };
        let content = match client.get_required_handler::<SteamContent>() {
            Ok(handler) => handler,
            Err(err) => {
                let _ = startup.send(Err(CmError::Unavailable(err.to_string())));
                return;
            }
        };
        let apps = match client.get_required_handler::<SteamApps>() {
            Ok(handler) => handler,
            Err(err) => {
                let _ = startup.send(Err(CmError::Unavailable(err.to_string())));
                return;
            }
        };
        let (logon_tx, mut logon_rx) =
            tokio::sync::mpsc::unbounded_channel::<Result<(), CmError>>();
        let connected_tx = logon_tx.clone();
        let user_for_connect = std::sync::Arc::clone(&user);
        let _connected = client.subscribe::<ConnectedCallback>(Box::new(move |_callback| {
            if let Err(err) = user_for_connect.log_on_anonymous() {
                let _ = connected_tx.send(Err(CmError::Logon(err.to_string())));
            }
        }));
        let logged_off_tx = logon_tx.clone();
        let _logged_on = client.subscribe::<LoggedOnCallback>(Box::new(move |callback| {
            let result = if callback.result() == EResult::OK {
                Ok(())
            } else {
                Err(CmError::Logon(format!(
                    "{:?} (extended {:?})",
                    callback.result(),
                    callback.extended_result()
                )))
            };
            let _ = logged_off_tx.send(result);
        }));
        let disconnected_tx = logon_tx;
        let _disconnected = client.subscribe::<DisconnectedCallback>(Box::new(move |callback| {
            if !callback.user_initiated() {
                let _ = disconnected_tx.send(Err(CmError::Disconnected(
                    "connection closed before logon".to_string(),
                )));
            }
        }));

        if let Err(err) = client.connect(None) {
            let _ = startup.send(Err(CmError::Connect(err.to_string())));
            return;
        }
        let deadline = tokio::time::Instant::now() + timeout;
        let logon_result = loop {
            while client.run_callbacks() {}
            if let Ok(result) = logon_rx.try_recv() {
                break result;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break Err(CmError::Timeout);
            }
            client
                .run_wait_callbacks_timeout(remaining.min(Duration::from_millis(100)))
                .await;
        };
        if let Err(err) = logon_result {
            let _ = startup.send(Err(err));
            let _ = client.disconnect().await;
            return;
        }
        if startup.send(Ok(())).is_err() {
            let _ = client.disconnect().await;
            return;
        }

        loop {
            while client.run_callbacks() {}
            match tokio::time::timeout(Duration::from_millis(100), commands.recv()).await {
                Ok(Some(command)) => handle_command(&content, &apps, command).await,
                Ok(None) => break,
                Err(_) => {}
            }
        }
        let _ = client.disconnect().await;
    });
}

async fn handle_command(content: &SteamContent, apps: &SteamApps, command: CmCommand) {
    match command {
        CmCommand::ManifestRequestCode {
            app_id,
            depot_id,
            manifest_gid,
            reply,
        } => {
            let result = match (u32::try_from(app_id), u32::try_from(depot_id)) {
                (Ok(app), Ok(depot)) => {
                    match tokio::time::timeout(
                        REQUEST_TIMEOUT,
                        content.get_manifest_request_code(depot, app, manifest_gid, None, None),
                    )
                    .await
                    {
                        Ok(Ok(code)) => Ok(code),
                        Ok(Err(err)) => Err(CmError::Protocol(err.to_string())),
                        Err(_) => Err(CmError::Timeout),
                    }
                }
                _ => Err(CmError::Protocol(
                    "app or depot id does not fit in u32".to_string(),
                )),
            };
            let _ = reply.send(result);
        }
        CmCommand::CdnAuthToken {
            app_id,
            depot_id,
            host,
            reply,
        } => {
            let result = match (u32::try_from(app_id), u32::try_from(depot_id)) {
                (Ok(app), Ok(depot)) => {
                    match tokio::time::timeout(
                        REQUEST_TIMEOUT,
                        content.get_cdn_auth_token(app, depot, &host),
                    )
                    .await
                    {
                        Ok(Ok(token))
                            if token.result == EResult::OK || token.result == EResult::Fail =>
                        {
                            let expires = token.expiration.timestamp();
                            Ok(CdnAuthToken {
                                token: token.token,
                                expires_at: u64::try_from(expires).unwrap_or(0),
                            })
                        }
                        Ok(Ok(token)) => Err(CmError::Protocol(format!(
                            "CDN auth token returned {:?}",
                            token.result
                        ))),
                        Ok(Err(err)) => Err(CmError::Protocol(err.to_string())),
                        Err(_) => Err(CmError::Timeout),
                    }
                }
                _ => Err(CmError::Protocol(
                    "app or depot id does not fit in u32".to_string(),
                )),
            };
            let _ = reply.send(result);
        }
        CmCommand::ProductInfo {
            app_ids,
            timeout_secs,
            reply,
        } => {
            let requests: Vec<PICSRequest> = app_ids
                .iter()
                .filter_map(|id| u32::try_from(*id).ok().map(|id| PICSRequest::new(id, 0)))
                .collect();
            let result = if requests.is_empty() {
                Err(CmError::Protocol(
                    "no valid app ids for product info".to_string(),
                ))
            } else {
                let timeout = Duration::from_secs(timeout_secs.max(1));
                match tokio::time::timeout(
                    timeout,
                    apps.pics_get_product_info_for_ids(&requests, &[], false),
                )
                .await
                {
                    Ok(Ok(result_set)) => {
                        let mut apps_map = Map::new();
                        let mut packages_map = Map::new();
                        for callback in result_set.results.unwrap_or_default() {
                            for (id, info) in callback.apps() {
                                apps_map.insert(
                                    id.to_string(),
                                    pics_key_values_to_json(info.key_values()),
                                );
                            }
                            for (id, info) in callback.packages() {
                                packages_map.insert(
                                    id.to_string(),
                                    pics_key_values_to_json(info.key_values()),
                                );
                            }
                        }
                        Ok(json!({"apps": apps_map, "packages": packages_map}))
                    }
                    Ok(Err(err)) => Err(CmError::Protocol(err.to_string())),
                    Err(_) => Err(CmError::Timeout),
                }
            };
            let _ = reply.send(result);
        }
    }
}

struct CachedToken {
    token: String,
    expires_at: u64,
}

/// Caching [`CdnCredentials`] adapter over a [`CmCredentialRpc`].
pub struct CachedCmCredentials<'a> {
    rpc: Box<dyn CmCredentialRpc>,
    now: Box<dyn Fn() -> u64 + Send + Sync>,
    log: Option<&'a dyn Fn(&str)>,
    codes: Mutex<BTreeMap<(u64, u64, u64), u64>>,
    tokens: Mutex<BTreeMap<(u64, u64, String), CachedToken>>,
}

impl<'a> CachedCmCredentials<'a> {
    /// Creates a cache with an injected clock (`now` returns unix seconds).
    pub fn new(
        rpc: Box<dyn CmCredentialRpc>,
        now: Box<dyn Fn() -> u64 + Send + Sync>,
    ) -> CachedCmCredentials<'a> {
        CachedCmCredentials {
            rpc,
            now,
            log: None,
            codes: Mutex::new(BTreeMap::new()),
            tokens: Mutex::new(BTreeMap::new()),
        }
    }

    /// Attaches a log sink for failed CM requests.
    pub fn with_log(mut self, log: &'a dyn Fn(&str)) -> CachedCmCredentials<'a> {
        self.log = Some(log);
        self
    }

    fn warn(&self, message: &str) {
        if let Some(log) = self.log {
            log(message);
        }
    }
}

impl CdnCredentials for CachedCmCredentials<'_> {
    fn request_code(&self, app_id: u64, depot_id: u64, manifest_gid: u64) -> Option<u64> {
        let key = (app_id, depot_id, manifest_gid);
        {
            let guard = self.codes.lock().unwrap_or_else(|err| err.into_inner());
            if let Some(code) = guard.get(&key) {
                return Some(*code);
            }
        }
        match self
            .rpc
            .manifest_request_code(app_id, depot_id, manifest_gid)
        {
            Ok(0) => {
                self.warn(&format!(
                    "Steam CM returned no manifest request code for depot {depot_id}"
                ));
                None
            }
            Ok(code) => {
                self.codes
                    .lock()
                    .unwrap_or_else(|err| err.into_inner())
                    .insert(key, code);
                Some(code)
            }
            Err(err) => {
                self.warn(&format!(
                    "Steam CM manifest request code failed for depot {depot_id}: {err}"
                ));
                None
            }
        }
    }

    fn auth_token(&self, app_id: u64, depot_id: u64, host: &str) -> Option<String> {
        let now = (self.now)();
        let key = (app_id, depot_id, host.to_ascii_lowercase());
        {
            let guard = self.tokens.lock().unwrap_or_else(|err| err.into_inner());
            if let Some(entry) = guard.get(&key)
                && entry.expires_at > now.saturating_add(TOKEN_EXPIRY_SKEW_SECS)
            {
                return if entry.token.is_empty() {
                    None
                } else {
                    Some(entry.token.clone())
                };
            }
        }
        match self.rpc.cdn_auth_token(app_id, depot_id, host) {
            Ok(response) => {
                let expires_at = if response.token.is_empty() {
                    now.saturating_add(EMPTY_TOKEN_CACHE_SECS)
                } else {
                    response.expires_at
                };
                let token = response.token;
                self.tokens
                    .lock()
                    .unwrap_or_else(|err| err.into_inner())
                    .insert(
                        key,
                        CachedToken {
                            token: token.clone(),
                            expires_at,
                        },
                    );
                if token.is_empty() { None } else { Some(token) }
            }
            Err(err) => {
                self.warn(&format!(
                    "Steam CM CDN auth token failed for depot {depot_id} on {host}: {err}"
                ));
                None
            }
        }
    }
}
