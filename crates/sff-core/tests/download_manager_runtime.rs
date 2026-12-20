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

//! Tests for the in-process `DownloadManager` runtime.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use common::TempDir;
use sff_core::download_manager::{DownloadManager, DownloadStatus};

fn fixed_clock() -> Arc<dyn Fn() -> f64 + Send + Sync> {
    let tick = Arc::new(AtomicU64::new(100));
    Arc::new(move || {
        let value = tick.fetch_add(1, Ordering::SeqCst);
        value as f64
    })
}

fn noop_sleep(records: Arc<Mutex<Vec<f64>>>) -> Arc<dyn Fn(f64) + Send + Sync> {
    Arc::new(move |seconds| records.lock().unwrap().push(seconds))
}

#[test]
fn manager_executes_queue_with_progress_callbacks_and_history() {
    let dir = TempDir::new("dlmgr_run");
    let manager = DownloadManager::with_clock(
        dir.path(),
        fixed_clock(),
        noop_sleep(Arc::new(Mutex::new(Vec::new()))),
    );
    let progress_events: Arc<Mutex<Vec<(u64, u64)>>> = Arc::new(Mutex::new(Vec::new()));
    let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let queue_changes = Arc::new(AtomicUsize::new(0));
    let calls = Arc::new(AtomicUsize::new(0));
    manager.set_on_progress(Arc::new({
        let events = Arc::clone(&events);
        move |item| {
            events
                .lock()
                .unwrap()
                .push(format!("progress:{}", item.progress))
        }
    }));
    manager.set_on_completed(Arc::new({
        let events = Arc::clone(&events);
        move |item| {
            events
                .lock()
                .unwrap()
                .push(format!("completed:{}", item.game_name))
        }
    }));
    manager.set_on_failed(Arc::new({
        let events = Arc::clone(&events);
        move |item| {
            events
                .lock()
                .unwrap()
                .push(format!("failed:{}", item.game_name))
        }
    }));
    manager.set_on_queue_changed(Arc::new({
        let queue_changes = Arc::clone(&queue_changes);
        move || {
            queue_changes.fetch_add(1, Ordering::SeqCst);
        }
    }));
    let func_calls = Arc::clone(&calls);
    let progress_clone = Arc::clone(&progress_events);
    let func = move |app_id: u64,
                     dest_path: &str,
                     progress: &mut dyn FnMut(u64, u64)|
          -> Result<bool, String> {
        func_calls.fetch_add(1, Ordering::SeqCst);
        assert_eq!(app_id, 730);
        assert_eq!(dest_path, "/tmp/cs2");
        progress(50, 100);
        progress_clone.lock().unwrap().push((50, 100));
        progress(100, 100);
        progress_clone.lock().unwrap().push((100, 100));
        Ok(true)
    };
    let item = manager.queue_download(730, "Counter-Strike 2", "/tmp/cs2", Some(Box::new(func)));
    assert_eq!(item.status, DownloadStatus::Queued);
    assert_eq!(item.mode, "LumaCore");
    assert_eq!(manager.get_queue().len(), 1);
    assert_eq!(manager.active_count(), 1);
    assert_eq!(manager.get_active(), None);

    manager.run_pending();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(manager.get_queue().len(), 0);
    assert_eq!(manager.get_active(), None);
    assert_eq!(manager.active_count(), 0);
    let completed = manager.get_completed();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].status, DownloadStatus::Completed);
    assert_eq!(completed[0].progress, 100);
    assert_eq!(completed[0].downloaded_bytes, 100);
    assert_eq!(completed[0].total_bytes, 100);
    assert!(completed[0].started_at >= 100.0);
    assert!(completed[0].completed_at > completed[0].started_at);
    assert!(manager.get_failed().is_empty());

    let history = manager.history_entries();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].app_id, 730);
    assert_eq!(history[0].status, "completed");
    assert_eq!(history[0].mode, "LumaCore");
    assert_eq!(history[0].size, 100);
    assert_eq!(history[0].dest_path, "/tmp/cs2");
    assert_eq!(history[0].timestamp, completed[0].completed_at);

    let recorded = events.lock().unwrap();
    assert!(recorded.contains(&"progress:50".to_string()));
    assert!(recorded.contains(&"progress:100".to_string()));
    assert!(recorded.contains(&"completed:Counter-Strike 2".to_string()));
    assert!(queue_changes.load(Ordering::SeqCst) >= 3);
}

#[test]
fn manager_retries_backoff_and_failed_items_can_be_retried() {
    let dir = TempDir::new("dlmgr_retry");
    let sleeps: Arc<Mutex<Vec<f64>>> = Arc::new(Mutex::new(Vec::new()));
    let manager =
        DownloadManager::with_clock(dir.path(), fixed_clock(), noop_sleep(Arc::clone(&sleeps)));
    let attempts = Arc::new(Mutex::new(0u32));
    let succeed = Arc::new(AtomicBool::new(false));
    let failed_events = Arc::new(AtomicUsize::new(0));
    manager.set_on_failed(Arc::new({
        let failed_events = Arc::clone(&failed_events);
        move |_| {
            failed_events.fetch_add(1, Ordering::SeqCst);
        }
    }));
    let attempts_clone = Arc::clone(&attempts);
    let func = move |_app_id: u64,
                     _dest: &str,
                     _progress: &mut dyn FnMut(u64, u64)|
          -> Result<bool, String> {
        let mut count = attempts_clone.lock().unwrap();
        *count += 1;
        if *count == 1 {
            Err("first failure".to_string())
        } else {
            Ok(true)
        }
    };
    manager.queue_download(10, "Retry Game", "/tmp/game", Some(Box::new(func)));
    manager.run_next();
    let completed = manager.get_completed();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].retry_count, 1);
    assert_eq!(*attempts.lock().unwrap(), 2);
    assert_eq!(*sleeps.lock().unwrap(), vec![0.1; 20]);

    // A failing function with no retries left is tracked as failed and retried later.
    sleeps.lock().unwrap().clear();
    let succeed_flag = Arc::clone(&succeed);
    let always_fail = move |_app_id: u64,
                            _dest: &str,
                            _progress: &mut dyn FnMut(u64, u64)|
          -> Result<bool, String> {
        if succeed_flag.load(Ordering::SeqCst) {
            Ok(true)
        } else {
            Ok(false)
        }
    };
    manager.queue_download(20, "Broken", "/tmp/broken", Some(Box::new(always_fail)));
    manager.run_next();
    assert_eq!(failed_events.load(Ordering::SeqCst), 1);
    let failed = manager.get_failed();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].status, DownloadStatus::Failed);
    assert_eq!(failed[0].error, "Download function returned False");
    assert_eq!(failed[0].retry_count, 4);
    assert_eq!(*sleeps.lock().unwrap(), vec![0.1; 20 + 40 + 80]);
    assert_eq!(manager.history_entries().len(), 2);
    assert_eq!(manager.history_entries()[1].status, "failed");

    succeed.store(true, Ordering::SeqCst);
    manager.retry_download(20);
    assert!(manager.get_failed().is_empty());
    assert_eq!(manager.get_queue().len(), 1);
    manager.run_next();
    assert_eq!(manager.get_completed().len(), 2);
    assert_eq!(manager.history_entries().len(), 3);
    assert_eq!(manager.history_entries()[2].status, "completed");

    manager.queue_download(11, "No Func", "/tmp/none", None);
    manager.run_next();
    let failed = manager.get_failed();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].app_id, 11);
    assert_eq!(failed[0].error, "No download function provided");
    assert_eq!(manager.history_entries().len(), 4);

    manager.clear_completed();
    assert!(manager.get_completed().is_empty());
    manager.clear_failed();
    assert!(manager.get_failed().is_empty());
}

#[test]
fn manager_cancels_queued_and_active_downloads_and_tracks_external() {
    let dir = TempDir::new("dlmgr_cancel");
    let manager = Arc::new(DownloadManager::with_clock(
        dir.path(),
        fixed_clock(),
        noop_sleep(Arc::new(Mutex::new(Vec::new()))),
    ));
    let skipped = Arc::new(AtomicUsize::new(0));
    let skipped_func = {
        let skipped = Arc::clone(&skipped);
        move |_app_id: u64,
              _dest: &str,
              _progress: &mut dyn FnMut(u64, u64)|
              -> Result<bool, String> {
            skipped.fetch_add(1, Ordering::SeqCst);
            Ok(true)
        }
    };
    manager.queue_download(1, "Keep", "/tmp/1", None);
    manager.queue_download(2, "Drop", "/tmp/2", Some(Box::new(skipped_func)));
    manager.cancel_download(2);
    assert_eq!(manager.get_queue().len(), 1);
    manager.cancel_download(1);
    assert!(manager.get_queue().is_empty());

    let (started_tx, started_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let blocking = move |_app_id: u64,
                         _dest: &str,
                         _progress: &mut dyn FnMut(u64, u64)|
          -> Result<bool, String> {
        let _ = started_tx.send(());
        let _ = release_rx.recv();
        Err("stopped".to_string())
    };
    manager.queue_download(3, "Blocking", "/tmp/3", Some(Box::new(blocking)));
    let worker = Arc::clone(&manager);
    let handle = thread::spawn(move || worker.run_pending());
    started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    manager.cancel_download(3);
    release_tx.send(()).unwrap();
    handle.join().unwrap();
    assert_eq!(skipped.load(Ordering::SeqCst), 0);
    assert!(manager.get_completed().is_empty());
    assert!(manager.get_failed().is_empty());
    assert!(manager.get_active().is_none());
    assert_eq!(manager.history_entries().len(), 0);

    let external = manager.track_external(99, "External Game");
    assert_eq!(external.status, DownloadStatus::Active);
    assert_eq!(external.mode, "LumaCore");
    assert_eq!(manager.get_active().unwrap().app_id, 99);
    let mut updated = external.clone();
    updated.total_bytes = 4096;
    manager.complete_external(&updated, true, "");
    assert!(manager.get_active().is_none());
    let completed = manager.get_completed();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].progress, 100);
    assert_eq!(manager.history_entries()[0].size, 4096);

    let external = manager.track_external(100, "Failing External");
    manager.complete_external(&external, false, "network down");
    let failed = manager.get_failed();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].error, "network down");
    assert_eq!(manager.history_entries()[1].status, "failed");
    assert_eq!(manager.history_entries()[1].error, "network down");
}
