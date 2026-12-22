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

//! GUI download queue service tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use sff_core::http::{HttpClient, HttpError, HttpRequest, HttpResponse};
use sff_gui::{QueueService, SettingsService};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("sff-gui-queue-{label}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        TempDir { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn queue_service_snapshot_enqueue_pause_and_remove() {
    let tmp = TempDir::new("state");
    let data = tmp.path().join("data");
    let steam = tmp.path().join("steam");
    let settings = SettingsService::new(&data);
    settings
        .set_value("download_queue_concurrency", "5")
        .unwrap();
    let service = QueueService::new(&steam, &data);

    let view = service.snapshot().unwrap();
    assert!(view.items.is_empty());
    assert!(!view.paused);
    assert_eq!(view.concurrency, 5);

    let item = service.enqueue("730", "Test Game", "freelua").unwrap();
    assert_eq!(item.app_id, "730");
    assert_eq!(item.name, "Test Game");
    assert_eq!(item.state, "queued");
    assert!(!item.paused);
    assert_eq!(item.progress, 0.0);
    assert!(!item.id.is_empty());

    let again = service.enqueue("730", "Other Name", "hubcap").unwrap();
    assert_eq!(again.id, item.id);
    assert_eq!(again.name, "Test Game");

    let err = service.enqueue("abc", "Bad", "freelua").unwrap_err();
    assert!(err.contains("invalid app id"), "err: {err}");

    let paused = service.pause_queue().unwrap();
    assert!(paused.paused);
    let resumed = service.resume_queue().unwrap();
    assert!(!resumed.paused);

    let paused_item = service.pause_item(&item.id).unwrap();
    let row = paused_item
        .items
        .iter()
        .find(|row| row.id == item.id)
        .unwrap();
    assert!(row.paused);
    let resumed_item = service.resume_item(&item.id).unwrap();
    let row = resumed_item
        .items
        .iter()
        .find(|row| row.id == item.id)
        .unwrap();
    assert!(!row.paused);

    let removed = service.cancel_item(&item.id).unwrap();
    assert!(removed.items.is_empty());
    let err = service.cancel_item("missing").unwrap_err();
    assert!(err.contains("queue item not found"), "err: {err}");
}

#[test]
fn queue_service_requeues_interrupted_downloading_rows() {
    let tmp = TempDir::new("requeue");
    let data = tmp.path().join("data");
    write(
        &data.join("download_queue.json"),
        br#"{
          "items": [
            {
              "id": "row-1",
              "app_id": "730",
              "name": "Test Game",
              "source": "freelua",
              "state": "downloading",
              "added_at": 10.0,
              "started_at": 20.0,
              "error": "",
              "paused": false,
              "progress": 42.0
            }
          ]
        }"#,
    );
    let service = QueueService::new(tmp.path().join("steam"), &data);
    let before = service.snapshot().unwrap();
    assert_eq!(before.items[0].state, "downloading");
    assert!(before.items[0].started_at.is_some());
    let after = service.requeue_interrupted().unwrap();
    assert_eq!(after.items[0].state, "queued");
    assert!(after.items[0].started_at.is_none());
    assert_eq!(after.items[0].progress, 42.0);
}

#[test]
fn queue_service_run_pool_records_progress_retries_and_completion() {
    let tmp = TempDir::new("run");
    let data = tmp.path().join("data");
    let service = QueueService::new(tmp.path().join("steam"), &data);
    let first = service.enqueue("730", "First", "freelua").unwrap();
    let second = service.enqueue("440", "Second", "hubcap").unwrap();
    let attempts = AtomicUsize::new(0);
    let job = |app_id: &str,
               _source: &str,
               progress: &(dyn Fn(u64, u64) + Sync),
               _cancel: &(dyn Fn() -> bool + Sync)|
     -> Result<(), String> {
        match app_id {
            "730" => {
                progress(5, 10);
                progress(10, 10);
                Ok(())
            }
            "440" => {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    Err("temporary failure".to_string())
                } else {
                    progress(10, 10);
                    Ok(())
                }
            }
            other => Err(format!("unexpected app {other}")),
        }
    };
    let seen = Mutex::new(Vec::new());
    let on_progress = |app_id: &str, _current: u64, _total: u64, pct: u32| {
        seen.lock().unwrap().push((app_id.to_string(), pct));
    };
    let logs = Mutex::new(Vec::new());
    let log = |line: &str| logs.lock().unwrap().push(line.to_string());

    let result = service
        .run_queue_with_job(&job, 1, &|_| {}, &log, &on_progress)
        .unwrap();
    assert_eq!(result.started, 2);
    assert_eq!(result.completed, 2);
    assert_eq!(result.failed, 0);
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert!(
        result.message.contains("2 completed"),
        "message: {}",
        result.message
    );

    let view = service.snapshot().unwrap();
    for id in [first.id.as_str(), second.id.as_str()] {
        let row = view.items.iter().find(|row| row.id == id).unwrap();
        assert_eq!(row.state, "done");
        assert_eq!(row.progress, 100.0);
    }
    let seen = seen.lock().unwrap().clone();
    assert!(seen.contains(&("730".to_string(), 50)), "seen: {seen:?}");
    assert!(seen.contains(&("440".to_string(), 100)), "seen: {seen:?}");
    let logs = logs.lock().unwrap().clone();
    assert!(logs.iter().any(|line| line.contains("temporary failure")));
}

#[test]
fn queue_service_run_marks_failure_and_supports_retry_and_clear() {
    let tmp = TempDir::new("failure");
    let data = tmp.path().join("data");
    let service = QueueService::new(tmp.path().join("steam"), &data);
    let item = service.enqueue("730", "Broken", "freelua").unwrap();
    let fail_job = |_app_id: &str,
                    _source: &str,
                    _progress: &(dyn Fn(u64, u64) + Sync),
                    _cancel: &(dyn Fn() -> bool + Sync)|
     -> Result<(), String> { Err("disk full".to_string()) };
    let result = service
        .run_queue_with_job(&fail_job, 0, &|_| {}, &|_| {}, &|_, _, _, _| {})
        .unwrap();
    assert_eq!(result.started, 1);
    assert_eq!(result.failed, 1);
    assert_eq!(result.completed, 0);
    let view = service.snapshot().unwrap();
    let row = view.items.iter().find(|row| row.id == item.id).unwrap();
    assert_eq!(row.state, "failed");
    assert_eq!(row.error, "disk full");

    let retried = service.retry_item(&item.id).unwrap();
    let row = retried.items.iter().find(|row| row.id == item.id).unwrap();
    assert_eq!(row.state, "queued");
    assert_eq!(row.error, "");
    let err = service.retry_item("missing").unwrap_err();
    assert!(err.contains("not retryable"), "err: {err}");

    let ok_job = |_app_id: &str,
                  _source: &str,
                  progress: &(dyn Fn(u64, u64) + Sync),
                  _cancel: &(dyn Fn() -> bool + Sync)|
     -> Result<(), String> {
        progress(10, 10);
        Ok(())
    };
    service
        .run_queue_with_job(&ok_job, 0, &|_| {}, &|_| {}, &|_, _, _, _| {})
        .unwrap();
    let view = service.snapshot().unwrap();
    assert_eq!(view.items[0].state, "done");
    let cleared = service.clear_finished().unwrap();
    assert!(cleared.items.is_empty());
}

#[test]
fn queue_service_paused_queue_does_not_start_items() {
    let tmp = TempDir::new("paused");
    let data = tmp.path().join("data");
    let service = QueueService::new(tmp.path().join("steam"), &data);
    service.enqueue("730", "Paused Game", "freelua").unwrap();
    service.pause_queue().unwrap();
    let called = AtomicUsize::new(0);
    let job = |_app_id: &str,
               _source: &str,
               _progress: &(dyn Fn(u64, u64) + Sync),
               _cancel: &(dyn Fn() -> bool + Sync)|
     -> Result<(), String> {
        called.fetch_add(1, Ordering::SeqCst);
        Ok(())
    };
    let result = service
        .run_queue_with_job(&job, 0, &|_| {}, &|_| {}, &|_, _, _, _| {})
        .unwrap();
    assert_eq!(result.started, 0);
    assert_eq!(called.load(Ordering::SeqCst), 0);
    let view = service.snapshot().unwrap();
    assert!(view.paused);
    assert_eq!(view.items[0].state, "queued");
    assert!(service.history().is_empty());
}

#[test]
fn queue_service_history_records_pool_results_and_clears() {
    let tmp = TempDir::new("history");
    let data = tmp.path().join("data");
    let service = QueueService::new(tmp.path().join("steam"), &data);
    service.enqueue("730", "First", "freelua").unwrap();
    service.enqueue("440", "Second", "hubcap").unwrap();
    let job = |app_id: &str,
               _source: &str,
               progress: &(dyn Fn(u64, u64) + Sync),
               _cancel: &(dyn Fn() -> bool + Sync)|
     -> Result<(), String> {
        match app_id {
            "730" => {
                progress(10, 10);
                Ok(())
            }
            "440" => Err("disk full".to_string()),
            other => Err(format!("unexpected app {other}")),
        }
    };
    service
        .run_queue_with_job(&job, 0, &|_| {}, &|_| {}, &|_, _, _, _| {})
        .unwrap();
    let history = service.history();
    assert_eq!(history.len(), 2);
    let completed = history.iter().find(|item| item.app_id == "730").unwrap();
    assert_eq!(completed.name, "First");
    assert_eq!(completed.status, "completed");
    assert_eq!(completed.mode, "freelua");
    assert!(completed.timestamp > 0.0);
    let failed = history.iter().find(|item| item.app_id == "440").unwrap();
    assert_eq!(failed.name, "Second");
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.mode, "hubcap");
    assert!(
        failed.error.contains("disk full"),
        "error: {}",
        failed.error
    );

    assert!(service.clear_history().unwrap().is_empty());
    assert!(service.history().is_empty());
}

struct RyuuQueueHttp {
    requests: Mutex<Vec<HttpRequest>>,
}

impl HttpClient for RyuuQueueHttp {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, HttpError> {
        self.requests.lock().unwrap().push(request.clone());
        if request
            .url
            .starts_with("https://generator.ryuu.lol/api/download/730")
        {
            assert!(
                request
                    .headers
                    .iter()
                    .any(|(k, v)| k == "Cookie" && v == "session=SESSIONQ")
            );
            let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("730.lua", options).unwrap();
            writer
                .write_all(
                    b"addappid(730)
addappid(731, 0, \"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\")
",
                )
                .unwrap();
            writer.start_file("731_555.manifest", options).unwrap();
            writer.write_all(b"fake").unwrap();
            let body = writer.finish().unwrap().into_inner();
            return Ok(HttpResponse {
                status: 200,
                body,
                headers: Vec::new(),
            });
        }
        Err(HttpError::Request(format!("unexpected {}", request.url)))
    }
}

#[test]
fn queue_service_prepares_ryuu_plan_with_saved_discord_session() {
    let tmp = TempDir::new("ryuu-plan");
    let data = tmp.path().join("data");
    let steam = tmp.path().join("steam");
    write(
        &steam.join("config").join("config.vdf"),
        b"\"InstallConfigStore\"
{
	\"Software\"
	{
		\"Valve\"
		{
			\"Steam\"
			{
				\"depots\"
				{
				}
			}
		}
	}
}
",
    );
    write(
        &steam.join("config").join("libraryfolders.vdf"),
        format!(
            "\"libraryfolders\"
{{
	\"0\"
	{{
		\"path\"		\"{}\"
		\"apps\"
		{{
		}}
	}}
}}
",
            steam.display()
        )
        .as_bytes(),
    );
    write(&steam.join("depotcache").join("731_555.manifest"), b"fake");
    SettingsService::new(&data)
        .set_value("ryuu_session", "SESSIONQ")
        .unwrap();
    let service = QueueService::new(&steam, &data);
    let http = RyuuQueueHttp {
        requests: Mutex::new(Vec::new()),
    };
    let logs: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let log = |line: &str| logs.lock().unwrap().push(line.to_string());
    let plan = service
        .prepare_queue_plan_with("730", "ryuu", &http, &log)
        .unwrap();
    assert!(plan.exists());
    assert_eq!(plan, data.join("plans").join("730.json"));
    let requests = http.requests.lock().unwrap();
    assert!(!requests.is_empty());
    assert!(
        requests[0]
            .url
            .starts_with("https://generator.ryuu.lol/api/download/730")
    );
}
