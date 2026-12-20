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

//! Tests for the download-queue worker pool (`worker_pool.rs`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::TempDir;
use sff_core::download_queue::{DownloadQueue, QueueState};
use sff_core::worker_pool::{QueuePoolConfig, advance_queue, run_queue_pool};

fn enqueue_apps(queue: &DownloadQueue, apps: &[(&str, &str)]) {
    for (app_id, name) in apps {
        queue.enqueue(app_id, name, "freelua", 100.0).unwrap();
    }
}

#[test]
fn advance_queue_respects_concurrency_pause_and_paused_items() {
    let dir = TempDir::new("queue_advance");
    let queue = DownloadQueue::new(dir.path());
    enqueue_apps(
        &queue,
        &[("1", "One"), ("2", "Two"), ("3", "Three"), ("4", "Four")],
    );

    let started = advance_queue(&queue, 2, 200.0).unwrap();
    assert_eq!(started.len(), 2);
    assert_eq!(started[0].app_id, "1");
    assert_eq!(started[1].app_id, "2");
    let items = queue.load();
    assert_eq!(items[0].state, QueueState::Downloading);
    assert_eq!(items[0].started_at, Some(200.0));
    assert_eq!(items[1].state, QueueState::Downloading);
    assert!(advance_queue(&queue, 2, 201.0).unwrap().is_empty());

    queue.set_queue_paused(true).unwrap();
    assert!(queue.mark_finished("1", true, "").unwrap());
    assert!(advance_queue(&queue, 2, 202.0).unwrap().is_empty());
    assert_eq!(
        queue
            .load()
            .into_iter()
            .find(|item| item.app_id == "3")
            .unwrap()
            .state,
        QueueState::Queued
    );

    queue.set_queue_paused(false).unwrap();
    let fourth = queue
        .load()
        .into_iter()
        .find(|item| item.app_id == "4")
        .unwrap();
    queue.pause_item(&fourth.id).unwrap();
    let started = advance_queue(&queue, 2, 203.0).unwrap();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].app_id, "3");

    assert!(queue.mark_finished("2", true, "").unwrap());
    assert!(advance_queue(&queue, 2, 204.0).unwrap().is_empty());
    queue.resume_item(&fourth.id).unwrap();
    let started = advance_queue(&queue, 2, 205.0).unwrap();
    assert_eq!(started.len(), 1);
    assert_eq!(started[0].app_id, "4");
}

#[test]
fn run_queue_pool_retries_progresses_and_classifies_results() {
    let dir = TempDir::new("queue_pool");
    let queue = Arc::new(DownloadQueue::new(dir.path()));
    enqueue_apps(&queue, &[("10", "Ten"), ("20", "Twenty"), ("30", "Thirty")]);

    let attempts: Mutex<BTreeMap<String, u32>> = Mutex::new(BTreeMap::new());
    let sleeps: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    let logs: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let progress_events: Mutex<Vec<(String, u64, u64, u32)>> = Mutex::new(Vec::new());
    let job = |app_id: &str,
               _source: &str,
               progress: &(dyn Fn(u64, u64) + Sync),
               _cancel: &(dyn Fn() -> bool + Sync)|
     -> Result<(), String> {
        if app_id == "10" {
            progress(50, 100);
            progress(100, 100);
            return Ok(());
        }
        let mut counts = attempts.lock().unwrap();
        let count = counts.entry(app_id.to_string()).or_insert(0);
        *count += 1;
        let current = *count;
        drop(counts);
        if app_id == "20" && current == 1 {
            Err("boom".to_string())
        } else if app_id == "30" {
            Err("always".to_string())
        } else {
            Ok(())
        }
    };
    let on_progress = |app_id: &str, current: u64, total: u64, pct: u32| {
        progress_events
            .lock()
            .unwrap()
            .push((app_id.to_string(), current, total, pct));
    };
    let config = QueuePoolConfig {
        concurrency: 2,
        max_retries: 1,
        now: &|| 1000.0,
        sleep: &|seconds| sleeps.lock().unwrap().push(seconds),
        log: &|message| logs.lock().unwrap().push(message.to_string()),
        on_progress: &on_progress,
    };
    let summary = run_queue_pool(Arc::clone(&queue), &job, &config).unwrap();
    assert_eq!(summary.completed, 2);
    assert_eq!(summary.failed, 1);
    assert_eq!(summary.cancelled, 0);
    assert_eq!(summary.paused, 0);
    assert_eq!(summary.started, 3);
    assert_eq!(*sleeps.lock().unwrap(), vec![2, 2]);
    assert_eq!(*attempts.lock().unwrap().get("20").unwrap(), 2);
    assert_eq!(*attempts.lock().unwrap().get("30").unwrap(), 2);
    assert!(
        logs.lock()
            .unwrap()
            .iter()
            .any(|line| line.contains("attempt 1/2"))
    );

    let events = progress_events.lock().unwrap();
    assert!(events.contains(&("10".to_string(), 50, 100, 50)));
    assert!(events.contains(&("10".to_string(), 100, 100, 100)));
    drop(events);
    let items = queue.load();
    let ten = items.iter().find(|item| item.app_id == "10").unwrap();
    assert_eq!(ten.state, QueueState::Done);
    assert_eq!(ten.progress, 100.0);
    let twenty = items.iter().find(|item| item.app_id == "20").unwrap();
    assert_eq!(twenty.state, QueueState::Done);
    let thirty = items.iter().find(|item| item.app_id == "30").unwrap();
    assert_eq!(thirty.state, QueueState::Failed);
    assert!(thirty.error.contains("always"));
}

#[test]
fn run_queue_pool_handles_cancel_and_pause_mid_job() {
    let dir = TempDir::new("queue_pool_cancel");
    let queue = Arc::new(DownloadQueue::new(dir.path()));
    enqueue_apps(&queue, &[("40", "Cancelled"), ("50", "Paused")]);
    queue.request_cancel("40");

    let calls = Arc::new(AtomicUsize::new(0));
    let queue_for_job = Arc::clone(&queue);
    let calls_for_job = Arc::clone(&calls);
    let job = move |app_id: &str,
                    _source: &str,
                    _progress: &(dyn Fn(u64, u64) + Sync),
                    _cancel: &(dyn Fn() -> bool + Sync)|
          -> Result<(), String> {
        calls_for_job.fetch_add(1, Ordering::SeqCst);
        if app_id == "50" {
            queue_for_job.request_pause("50");
            return Err("paused".to_string());
        }
        Ok(())
    };
    let config = QueuePoolConfig {
        concurrency: 1,
        max_retries: 0,
        now: &|| 5000.0,
        sleep: &|_| {},
        log: &|_| {},
        on_progress: &|_, _, _, _| {},
    };
    let summary = run_queue_pool(Arc::clone(&queue), &job, &config).unwrap();
    assert_eq!(summary.cancelled, 1);
    assert_eq!(summary.paused, 1);
    assert_eq!(summary.completed, 0);
    assert_eq!(summary.failed, 0);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let items = queue.load();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].app_id, "50");
    assert_eq!(items[0].state, QueueState::Queued);
    assert!(items[0].paused);
}
