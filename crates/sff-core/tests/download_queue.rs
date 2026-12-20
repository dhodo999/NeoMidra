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

//! Integration tests for the persistent download queue (port of
//! `sff/game/download_queue.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use common::TempDir;
use sff_core::download_queue::{DownloadQueue, QueueState};

fn queue_at(tmp: &TempDir) -> DownloadQueue {
    DownloadQueue::new(tmp.path())
}

#[test]
fn enqueue_adds_item_and_dedups_active_apps() {
    let tmp = TempDir::new("queue-enqueue");
    let queue = queue_at(&tmp);
    let item = queue.enqueue(" 730 ", "", "", 100.0).unwrap().unwrap();
    assert_eq!(item.app_id, "730");
    assert_eq!(item.name, "App 730");
    assert_eq!(item.source, "freelua");
    assert_eq!(item.state, QueueState::Queued);
    assert_eq!(item.added_at, 100.0);
    assert_eq!(item.started_at, None);
    assert_eq!(item.error, "");
    assert!(!item.paused);
    assert_eq!(item.progress, 0.0);
    assert_eq!(item.id.len(), 32);

    let same = queue
        .enqueue("730", "Other", "hubcap", 200.0)
        .unwrap()
        .unwrap();
    assert_eq!(same.id, item.id);
    assert_eq!(queue.load().len(), 1);

    assert!(queue.enqueue("abc", "", "", 300.0).unwrap().is_none());
    assert_eq!(queue.load().len(), 1);

    let reloaded = queue_at(&tmp).load();
    assert_eq!(reloaded.len(), 1);
    assert_eq!(reloaded[0].id, item.id);
}

#[test]
fn enqueue_returns_existing_when_downloading_and_allows_done() {
    let tmp = TempDir::new("queue-enqueue2");
    let queue = queue_at(&tmp);
    let item = queue
        .enqueue("730", "Game", "ryuu", 100.0)
        .unwrap()
        .unwrap();
    assert!(queue.mark_started(&item.id, 110.0).unwrap());
    let active = queue.enqueue("730", "", "", 120.0).unwrap().unwrap();
    assert_eq!(active.id, item.id);
    assert_eq!(active.state, QueueState::Downloading);

    assert!(queue.mark_finished("730", true, "").unwrap());
    let fresh = queue.enqueue("730", "", "", 130.0).unwrap().unwrap();
    assert_ne!(fresh.id, item.id);
    assert_eq!(queue.load().len(), 2);
}

#[test]
fn load_tolerates_corrupt_files_and_normalises_fields() {
    let tmp = TempDir::new("queue-load");
    let queue = queue_at(&tmp);
    fs::write(tmp.path().join("download_queue.json"), "{not json").unwrap();
    assert!(queue.load().is_empty());
    fs::write(tmp.path().join("download_queue.json"), "[]").unwrap();
    assert!(queue.load().is_empty());

    fs::write(
        tmp.path().join("download_queue.json"),
        r#"{"items":[
            {"app_id":"730","name":"","state":"bogus","source":"","started_at":0,"progress":"bad"},
            {"app_id":"abc","name":"dropped"},
            "not a dict",
            {"id":"fixed","app_id":"731","name":"Kept","state":"failed","source":"hubcap","added_at":5,"started_at":6,"error":"boom","paused":true,"progress":40}
        ]}"#,
    )
    .unwrap();
    let items = queue.load();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].app_id, "730");
    assert_eq!(items[0].state, QueueState::Queued);
    assert_eq!(items[0].source, "freelua");
    assert_eq!(items[0].started_at, None);
    assert_eq!(items[0].progress, 0.0);
    assert_eq!(items[0].id.len(), 32);
    assert_eq!(items[1].id, "fixed");
    assert_eq!(items[1].state, QueueState::Failed);
    assert_eq!(items[1].started_at, Some(6.0));
    assert!(items[1].paused);
    assert_eq!(items[1].progress, 40.0);

    queue.enqueue("999", "X", "", 5.0).unwrap();
    assert!(!tmp.path().join("download_queue.tmp").exists());
}

#[test]
fn mark_started_and_finished_flow_truncates_errors() {
    let tmp = TempDir::new("queue-flow");
    let queue = queue_at(&tmp);
    assert!(!queue.mark_started("nope", 1.0).unwrap());
    let item = queue.enqueue("730", "Game", "", 100.0).unwrap().unwrap();
    assert!(queue.mark_started(&item.id, 150.0).unwrap());
    let started = &queue.load()[0];
    assert_eq!(started.state, QueueState::Downloading);
    assert_eq!(started.started_at, Some(150.0));

    let long_error = "e".repeat(400);
    assert!(queue.mark_finished("730", false, &long_error).unwrap());
    let failed = &queue.load()[0];
    assert_eq!(failed.state, QueueState::Failed);
    assert_eq!(failed.error.len(), 300);

    assert!(!queue.mark_finished("999", true, "").unwrap());
}

#[test]
fn record_progress_throttles_small_deltas() {
    let tmp = TempDir::new("queue-progress");
    let queue = queue_at(&tmp);
    let item = queue.enqueue("730", "Game", "", 100.0).unwrap().unwrap();
    assert!(queue.mark_started(&item.id, 110.0).unwrap());
    queue.record_progress("730", 0.4).unwrap();
    assert_eq!(queue.load()[0].progress, 0.0);
    queue.record_progress("730", 1.0).unwrap();
    assert_eq!(queue.load()[0].progress, 1.0);
    queue.record_progress("730", 50.4).unwrap();
    assert_eq!(queue.load()[0].progress, 50.4);
    queue.record_progress("730", 120.0).unwrap();
    assert_eq!(queue.load()[0].progress, 100.0);
    // No item yet: remembered for later pause entries.
    queue.record_progress("731", 42.0).unwrap();
    assert_eq!(queue.load().len(), 1);
}

#[test]
fn pause_flag_toggles_the_marker_file() {
    let tmp = TempDir::new("queue-pause-flag");
    let queue = queue_at(&tmp);
    assert!(!queue.queue_paused());
    queue.set_queue_paused(true).unwrap();
    assert!(queue.queue_paused());
    assert!(tmp.path().join("download_queue_paused").exists());
    queue.set_queue_paused(false).unwrap();
    assert!(!queue.queue_paused());
}

#[test]
fn cancel_item_drops_queued_and_flags_downloading() {
    let tmp = TempDir::new("queue-cancel");
    let queue = queue_at(&tmp);
    let queued = queue.enqueue("730", "A", "", 1.0).unwrap().unwrap();
    let returned = queue.cancel_item(&queued.id).unwrap().unwrap();
    assert_eq!(returned.id, queued.id);
    assert!(queue.load().is_empty());
    assert!(queue.cancel_item("missing").unwrap().is_none());

    let running = queue.enqueue("731", "B", "", 2.0).unwrap().unwrap();
    queue.mark_started(&running.id, 3.0).unwrap();
    let gate = queue.register_pause_gate("731");
    queue.request_pause("731");
    assert!(!gate.is_open());
    let returned = queue.cancel_item(&running.id).unwrap().unwrap();
    assert_eq!(returned.state, QueueState::Downloading);
    assert!(gate.is_open());
    assert!(queue.is_cancelled("731"));
    assert!(!queue.is_app_paused("731"));
    assert_eq!(queue.load().len(), 1);

    assert!(queue.mark_finished("731", false, "cancelled").unwrap());
    assert!(queue.load().is_empty());
    assert!(!queue.is_cancelled("731"));
}

#[test]
fn finishing_a_paused_download_requeues_it() {
    let tmp = TempDir::new("queue-paused-finish");
    let queue = queue_at(&tmp);
    let item = queue.enqueue("730", "Game", "", 1.0).unwrap().unwrap();
    queue.mark_started(&item.id, 2.0).unwrap();
    queue.request_pause("730");
    assert!(queue.is_app_paused("730"));
    assert!(queue.is_cancelled("730"));

    assert!(queue.mark_finished("730", false, "stopped").unwrap());
    let stored = &queue.load()[0];
    assert_eq!(stored.state, QueueState::Queued);
    assert!(stored.paused);
    assert_eq!(stored.started_at, None);
    assert!(!queue.is_app_paused("730"));
    assert!(!queue.is_cancelled("730"));
}

#[test]
fn pause_gates_block_and_wake_the_worker() {
    let tmp = TempDir::new("queue-gate");
    let queue = Arc::new(queue_at(&tmp));
    let gate = queue.register_pause_gate("730");
    assert!(queue.has_gate("730"));
    assert!(gate.is_open());

    queue.request_pause("730");
    assert!(queue.is_app_paused("730"));
    let (tx, rx) = mpsc::channel();
    let worker_queue = Arc::clone(&queue);
    let worker = thread::spawn(move || {
        let cancelled = worker_queue.wait_while_paused("730");
        tx.send(cancelled).unwrap();
    });
    assert!(rx.recv_timeout(Duration::from_millis(80)).is_err());
    queue.clear_pause("730");
    assert!(!rx.recv_timeout(Duration::from_secs(2)).unwrap());
    worker.join().unwrap();

    // A cancel while parked wakes the worker with `true`.
    queue.request_pause("730");
    let (tx, rx) = mpsc::channel();
    let worker_queue = Arc::clone(&queue);
    let worker = thread::spawn(move || {
        tx.send(worker_queue.wait_while_paused("730")).unwrap();
    });
    thread::sleep(Duration::from_millis(40));
    queue.release_all_gates();
    assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
    worker.join().unwrap();
    assert!(queue.is_cancelled("730"));

    queue.unregister_pause_gate("730");
    assert!(!queue.has_gate("730"));
    // Without a gate the wait reports only the cancel flag.
    assert!(queue.wait_while_paused("730"));
    assert!(!queue.wait_while_paused("999"));
}

#[test]
fn pause_by_app_id_updates_existing_or_creates_an_entry() {
    let tmp = TempDir::new("queue-pause-app");
    let queue = queue_at(&tmp);
    queue.record_progress("730", 42.0).unwrap();
    queue.pause_by_app_id("730", "", "", 100.0).unwrap();
    let items = queue.load();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].state, QueueState::Downloading);
    assert!(items[0].paused);
    assert_eq!(items[0].progress, 42.0);
    assert_eq!(items[0].name, "App 730");
    assert!(queue.is_app_paused("730"));
    queue.clear_pause("730");

    let existing = queue.enqueue("731", "X", "", 1.0).unwrap().unwrap();
    queue.pause_by_app_id("731", "", "", 2.0).unwrap();
    let stored = queue
        .load()
        .into_iter()
        .find(|item| item.id == existing.id)
        .unwrap();
    assert!(stored.paused);
    assert_eq!(queue.load().len(), 2);
}

#[test]
fn pause_resume_retry_and_clear_helpers() {
    let tmp = TempDir::new("queue-helpers");
    let queue = queue_at(&tmp);
    let queued = queue.enqueue("730", "A", "", 1.0).unwrap().unwrap();
    let paused = queue.pause_item(&queued.id).unwrap().unwrap();
    assert_eq!(paused.id, queued.id);
    assert!(queue.load()[0].paused);
    let resumed = queue.resume_item(&queued.id).unwrap().unwrap();
    assert!(!resumed.paused);
    assert!(!queue.load()[0].paused);
    assert!(queue.pause_item("missing").unwrap().is_none());

    queue.mark_started(&queued.id, 2.0).unwrap();
    queue.mark_finished("730", false, "boom").unwrap();
    assert!(queue.retry_item(&queued.id).unwrap());
    assert_eq!(queue.load()[0].state, QueueState::Queued);
    assert_eq!(queue.load()[0].error, "");
    assert!(!queue.retry_item(&queued.id).unwrap());

    // resume_item resets a finished item back to queued.
    queue.mark_started(&queued.id, 3.0).unwrap();
    queue.mark_finished("730", true, "").unwrap();
    let resumed = queue.resume_item(&queued.id).unwrap().unwrap();
    assert_eq!(resumed.state, QueueState::Queued);
    assert_eq!(resumed.started_at, None);
}

#[test]
fn clear_finished_and_requeue_interrupted() {
    let tmp = TempDir::new("queue-cleanup");
    let queue = queue_at(&tmp);
    let a = queue.enqueue("730", "A", "", 1.0).unwrap().unwrap();
    let b = queue.enqueue("731", "B", "", 2.0).unwrap().unwrap();
    let c = queue.enqueue("732", "C", "", 3.0).unwrap().unwrap();
    queue.mark_started(&b.id, 4.0).unwrap();
    queue.mark_started(&c.id, 5.0).unwrap();
    queue.mark_finished("732", true, "").unwrap();

    queue.requeue_interrupted().unwrap();
    let items = queue.load();
    let b_after = items.iter().find(|item| item.id == b.id).unwrap();
    assert_eq!(b_after.state, QueueState::Queued);
    assert_eq!(b_after.started_at, None);
    assert_eq!(
        items.iter().find(|item| item.id == a.id).unwrap().state,
        QueueState::Queued
    );

    queue.clear_finished().unwrap();
    let remaining = queue.load();
    assert_eq!(remaining.len(), 2);
    assert!(remaining.iter().all(|item| item.id != c.id));
}

#[test]
fn snapshot_reports_items_pause_flag_and_clamped_concurrency() {
    let tmp = TempDir::new("queue-snapshot");
    let queue = queue_at(&tmp);
    queue.enqueue("730", "A", "", 1.0).unwrap();
    let snapshot = queue.snapshot(3);
    assert_eq!(snapshot.items.len(), 1);
    assert!(!snapshot.paused);
    assert_eq!(snapshot.concurrency, 3);
    assert_eq!(queue.snapshot(0).concurrency, 1);
    assert_eq!(queue.snapshot(99).concurrency, 10);
}
