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

//! Offline tests for the CM credential cache and live CM smoke test.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sff_core::cdn_session::CdnCredentials;
use sff_core::steam_cm::{
    CachedCmCredentials, CdnAuthToken, CmCredentialRpc, CmError, SteamCmClient,
    pics_key_values_to_json,
};
use steamkit::types::key_value::KeyValue;

#[derive(Default)]
struct FakeState {
    code_calls: Mutex<Vec<(u64, u64, u64)>>,
    token_calls: Mutex<Vec<(u64, u64, String)>>,
    code_results: Mutex<VecDeque<Result<u64, CmError>>>,
    token_results: Mutex<VecDeque<Result<CdnAuthToken, CmError>>>,
}

struct FakeRpc {
    state: Arc<FakeState>,
}

impl CmCredentialRpc for FakeRpc {
    fn manifest_request_code(
        &self,
        app_id: u64,
        depot_id: u64,
        manifest_gid: u64,
    ) -> Result<u64, CmError> {
        self.state
            .code_calls
            .lock()
            .unwrap()
            .push((app_id, depot_id, manifest_gid));
        self.state
            .code_results
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Err(CmError::Timeout))
    }

    fn cdn_auth_token(
        &self,
        app_id: u64,
        depot_id: u64,
        host: &str,
    ) -> Result<CdnAuthToken, CmError> {
        self.state
            .token_calls
            .lock()
            .unwrap()
            .push((app_id, depot_id, host.to_string()));
        self.state
            .token_results
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Err(CmError::Timeout))
    }
}

fn setup(now: Arc<AtomicU64>) -> (Arc<FakeState>, CachedCmCredentials<'static>) {
    let state = Arc::new(FakeState::default());
    let rpc = FakeRpc {
        state: Arc::clone(&state),
    };
    let creds =
        CachedCmCredentials::new(Box::new(rpc), Box::new(move || now.load(Ordering::Relaxed)));
    (state, creds)
}

#[test]
fn cached_request_codes_cache_hits_and_ignore_zero_and_errors() {
    let now = Arc::new(AtomicU64::new(1_000));
    let (state, creds) = setup(Arc::clone(&now));
    state.code_results.lock().unwrap().push_back(Ok(12345));
    assert_eq!(creds.request_code(730, 731, 555), Some(12345));
    assert_eq!(creds.request_code(730, 731, 555), Some(12345));
    assert_eq!(state.code_calls.lock().unwrap().len(), 1);

    state.code_results.lock().unwrap().push_back(Ok(0));
    state
        .code_results
        .lock()
        .unwrap()
        .push_back(Err(CmError::Timeout));
    assert_eq!(creds.request_code(730, 731, 556), None);
    assert_eq!(creds.request_code(730, 731, 556), None);
    assert_eq!(state.code_calls.lock().unwrap().len(), 3);
    assert_eq!(
        state.code_calls.lock().unwrap()[1],
        (730, 731, 556),
        "zero codes are retried rather than cached"
    );
}

#[test]
fn cached_cdn_auth_tokens_respect_expiry_and_empty_tokens() {
    let now = Arc::new(AtomicU64::new(1_000_000));
    let state = Arc::new(FakeState::default());
    let rpc = FakeRpc {
        state: Arc::clone(&state),
    };
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let clock = Arc::clone(&now);
    let creds = CachedCmCredentials::new(
        Box::new(rpc),
        Box::new(move || clock.load(Ordering::Relaxed)),
    )
    .with_log(&log);

    state.token_results.lock().unwrap().extend([
        Ok(CdnAuthToken {
            token: "?t=abc".to_string(),
            expires_at: 1_000_120,
        }),
        Ok(CdnAuthToken {
            token: "?t=def".to_string(),
            expires_at: 1_000_300,
        }),
    ]);
    assert_eq!(
        creds.auth_token(730, 731, "cdn.example").as_deref(),
        Some("?t=abc")
    );
    now.store(1_000_030, Ordering::Relaxed);
    assert_eq!(
        creds.auth_token(730, 731, "cdn.example").as_deref(),
        Some("?t=abc")
    );
    assert_eq!(state.token_calls.lock().unwrap().len(), 1);
    now.store(1_000_061, Ordering::Relaxed);
    assert_eq!(
        creds.auth_token(730, 731, "cdn.example").as_deref(),
        Some("?t=def")
    );
    assert_eq!(state.token_calls.lock().unwrap().len(), 2);

    state
        .token_results
        .lock()
        .unwrap()
        .push_back(Ok(CdnAuthToken {
            token: String::new(),
            expires_at: 0,
        }));
    assert_eq!(creds.auth_token(730, 731, "empty.example"), None);
    now.store(1_000_400, Ordering::Relaxed);
    assert_eq!(creds.auth_token(730, 731, "empty.example"), None);
    assert_eq!(
        state.token_calls.lock().unwrap().len(),
        3,
        "empty token is cached briefly to avoid per-host CM calls"
    );
    now.store(1_000_662, Ordering::Relaxed);
    state
        .token_results
        .lock()
        .unwrap()
        .push_back(Err(CmError::Timeout));
    assert_eq!(creds.auth_token(730, 731, "empty.example"), None);
    assert_eq!(state.token_calls.lock().unwrap().len(), 4);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.contains("CDN auth token")),
        "CM failure breadcrumb missing: {:?}",
        logs.borrow()
    );
    assert_eq!(
        state.token_calls.lock().unwrap()[0],
        (730, 731, "cdn.example".to_string())
    );
}

#[test]
#[ignore = "requires a live Steam CM connection"]
fn live_steam_cm_connects_and_answers_cdn_auth_token() {
    let client = SteamCmClient::connect(Duration::from_secs(30)).unwrap();
    let creds = CachedCmCredentials::new(
        Box::new(client),
        Box::new(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        }),
    );
    let _ = creds.auth_token(730, 731, "steampipe.akamaized.net");
}

#[test]
fn pics_key_values_convert_to_nested_json() {
    let mut common = KeyValue::with_name("common");
    common.set("name", KeyValue::with_name_and_value("name", "Test Game"));
    let mut depots = KeyValue::with_name("depots");
    depots.set("branches", KeyValue::with_name("branches"));
    let mut root = KeyValue::with_name("appinfo");
    root.set("appid", KeyValue::with_name_and_value("appid", "730"));
    root.set("common", common);
    root.set("depots", depots);

    let value = pics_key_values_to_json(&root);
    assert_eq!(value["appid"], "730");
    assert_eq!(value["common"]["name"], "Test Game");
    assert_eq!(value["depots"]["branches"], "");
}
