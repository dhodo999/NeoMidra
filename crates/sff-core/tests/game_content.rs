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

//! Tests for game-content download orchestration over a persisted plan.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;

use common::FakeHttp;
use common::TempDir;
use sff_core::download_plan::{DownloadDepotPlan, DownloadPlan};
use sff_core::game_content::{
    ContentDownloadError, DepotContentDownloader, DepotContentRequest, NativeDepotDownloader,
    download_plan_content_with,
};
use sff_core::native_downloader::{CdnServer, CdnSession};

const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Recorded {
    app_id: u64,
    depot_id: u64,
    manifest_gid: u64,
    output_dir: PathBuf,
    manifest_path: Option<PathBuf>,
}

struct FakeDownloader {
    calls: RefCell<Vec<Recorded>>,
    results: RefCell<VecDeque<Result<u64, String>>>,
}

impl FakeDownloader {
    fn new(results: Vec<Result<u64, String>>) -> FakeDownloader {
        FakeDownloader {
            calls: RefCell::new(Vec::new()),
            results: RefCell::new(results.into()),
        }
    }
}

impl DepotContentDownloader for FakeDownloader {
    fn download_depot(
        &self,
        request: &DepotContentRequest<'_>,
        _log: &dyn Fn(&str),
    ) -> Result<u64, String> {
        self.calls.borrow_mut().push(Recorded {
            app_id: request.app_id,
            depot_id: request.depot.depot_id,
            manifest_gid: request.depot.manifest_gid,
            output_dir: request.output_dir.to_path_buf(),
            manifest_path: request.depot.manifest_path.clone(),
        });
        self.results
            .borrow_mut()
            .pop_front()
            .unwrap_or(Err("no fake result".to_string()))
    }
}

fn plan() -> DownloadPlan {
    DownloadPlan {
        output_subdir: Some("My Game".to_string()),
        depots: vec![
            DownloadDepotPlan {
                app_id: Some(999),
                depot_id: 731,
                manifest_gid: 555,
                depot_key_hex: KEY.to_string(),
                manifest_path: Some(PathBuf::from("manifest-731")),
                os_filter: "all".to_string(),
                include_dirs: vec![],
                max_workers: 0,
                max_hosts: 4,
                throttle_rate: 0,
                cell_id: 0,
                max_servers: 20,
            },
            DownloadDepotPlan {
                app_id: None,
                depot_id: 732,
                manifest_gid: 666,
                depot_key_hex: KEY.to_string(),
                manifest_path: None,
                os_filter: "all".to_string(),
                include_dirs: vec![],
                max_workers: 0,
                max_hosts: 4,
                throttle_rate: 0,
                cell_id: 0,
                max_servers: 20,
            },
        ],
    }
}

#[test]
fn download_plan_content_resolves_output_and_reports_depot_results() {
    let dir = TempDir::new("game-content");
    let root = dir.path().join("common");
    let fake = FakeDownloader::new(vec![Ok(1234), Err("boom".to_string())]);
    let logs = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let report = download_plan_content_with(&plan(), &root, "730", &fake, &log).unwrap();
    assert_eq!(report.output_dir, root.join("My Game"));
    assert_eq!(report.completed_depots, 1);
    assert_eq!(report.failed_depots, vec![732]);
    assert_eq!(report.downloaded_bytes, 1234);
    let calls = fake.calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].app_id, 999);
    assert_eq!(calls[0].depot_id, 731);
    assert_eq!(calls[0].manifest_gid, 555);
    assert_eq!(calls[0].output_dir, root.join("My Game"));
    assert_eq!(calls[0].manifest_path, Some(PathBuf::from("manifest-731")));
    assert_eq!(calls[1].app_id, 730);
    assert_eq!(calls[1].depot_id, 732);
    drop(calls);
    assert!(logs.borrow().iter().any(|line| line.contains("732")));
}

#[test]
fn download_plan_content_reports_all_failures_and_rejects_bad_app_ids() {
    let dir = TempDir::new("game-content-fail");
    let root = dir.path().join("common");
    let fake = FakeDownloader::new(vec![Err("a".to_string()), Err("b".to_string())]);
    let log = |_line: &str| {};
    let report = download_plan_content_with(&plan(), &root, "730", &fake, &log).unwrap();
    assert_eq!(report.completed_depots, 0);
    assert_eq!(report.failed_depots, vec![731, 732]);
    assert_eq!(report.downloaded_bytes, 0);

    let empty = FakeDownloader::new(vec![]);
    let err = download_plan_content_with(&plan(), &root, "not-an-id", &empty, &log).unwrap_err();
    assert!(matches!(err, ContentDownloadError::InvalidAppId(_)));

    let bad_plan = DownloadPlan {
        output_subdir: None,
        depots: vec![DownloadDepotPlan {
            app_id: None,
            depot_id: 0,
            manifest_gid: 1,
            depot_key_hex: KEY.to_string(),
            manifest_path: None,
            os_filter: "all".to_string(),
            include_dirs: vec![],
            max_workers: 0,
            max_hosts: 4,
            throttle_rate: 0,
            cell_id: 0,
            max_servers: 20,
        }],
    };
    let err = download_plan_content_with(&bad_plan, &root, "730", &empty, &log).unwrap_err();
    assert!(matches!(err, ContentDownloadError::InvalidPlan(_)));
}

struct EmptyCdn;

impl CdnSession for EmptyCdn {
    fn servers(&self) -> Vec<CdnServer> {
        Vec::new()
    }

    fn request_code(&self, _app_id: u64, _depot_id: u64, _manifest_gid: u64) -> Option<u64> {
        None
    }

    fn auth_token(&self, _app_id: u64, _depot_id: u64, _host: &str) -> Option<String> {
        None
    }
}

#[test]
fn native_downloader_adapter_maps_incomplete_native_outcome_to_error() {
    let dir = TempDir::new("game-content-native");
    let http = FakeHttp::new();
    let cdn = EmptyCdn;
    let adapter = NativeDepotDownloader {
        http: &http,
        cdn: &cdn,
        max_workers: 1,
        max_hosts: 1,
        throttle_rate: 0,
        retry_base_delay_ms: 0,
    };
    let depots = &plan().depots[0];
    let request = DepotContentRequest {
        app_id: 730,
        depot: depots,
        output_dir: &dir.path().join("out"),
        cancel: None,
        on_progress: None,
    };
    let err = adapter.download_depot(&request, &|_line| {}).unwrap_err();
    assert!(err.contains("depot 731"), "{err}");
}
