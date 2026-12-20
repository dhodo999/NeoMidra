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

//! Integration tests for the deferred ACF edit queue (port of
//! `sff/game/acf_pending_queue.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;

use common::TempDir;
use sff_core::acf_pending_queue::AcfPendingQueue;
use sff_core::vdf::Vdf;

fn pins(items: &[(&str, &str)]) -> BTreeMap<String, String> {
    items
        .iter()
        .map(|(depot, manifest)| (depot.to_string(), manifest.to_string()))
        .collect()
}

fn write_installed_acf(steam: &std::path::Path, app_id: &str, state_flags: &str) {
    let steamapps = steam.join("steamapps");
    fs::create_dir_all(&steamapps).unwrap();
    let body = format!(
        "\"AppState\"\n{{\n\t\"appid\"\t\t\"{app_id}\"\n\t\"StateFlags\"\t\t\"{state_flags}\"\n\t\"buildid\"\t\t\"old\"\n\t\"InstalledDepots\"\n\t{{\n\t\t\"731\"\n\t\t{{\n\t\t\t\"manifest\"\t\t\"old\"\n\t\t\t\"size\"\t\t\"4096\"\n\t\t}}\n\t}}\n}}\n"
    );
    fs::write(steamapps.join(format!("appmanifest_{app_id}.acf")), body).unwrap();
}

#[test]
fn enqueue_queues_and_refreshes_matching_edits() {
    let tmp = TempDir::new("acfq-enqueue");
    let queue = AcfPendingQueue::new(tmp.path());
    assert!(
        queue
            .enqueue_acf_edit(" 730 ", "100", &pins(&[("731", "111")]), 50.0)
            .unwrap()
    );
    let entries = queue.load();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].app_id, "730");
    assert_eq!(entries[0].build_id, "100");
    assert_eq!(entries[0].attempts, 0);
    assert_eq!(entries[0].queued_at, 50.0);
    assert_eq!(entries[0].pins.get("731").map(String::as_str), Some("111"));

    assert!(
        queue
            .enqueue_acf_edit("730", "100", &pins(&[("731", "222"), ("732", "333")]), 60.0)
            .unwrap()
    );
    let entries = queue.load();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].pins.get("731").map(String::as_str), Some("222"));
    assert_eq!(entries[0].pins.len(), 2);
    assert_eq!(entries[0].queued_at, 60.0);

    assert!(
        queue
            .enqueue_acf_edit("730", "101", &pins(&[]), 70.0)
            .unwrap()
    );
    assert_eq!(queue.load().len(), 2);

    assert!(
        !queue
            .enqueue_acf_edit("abc", "100", &pins(&[]), 80.0)
            .unwrap()
    );
    assert!(
        !queue
            .enqueue_acf_edit("730", "xyz", &pins(&[]), 80.0)
            .unwrap()
    );
    assert_eq!(queue.load().len(), 2);
}

#[test]
fn process_applies_when_installed_and_reports_applied_ids() {
    let tmp = TempDir::new("acfq-apply");
    let steam = tmp.path().join("steam");
    write_installed_acf(&steam, "730", "4");
    let queue = AcfPendingQueue::new(tmp.path());
    queue
        .enqueue_acf_edit("730", "999", &pins(&[("731", "new1")]), 10.0)
        .unwrap();
    let seen: RefCell<Vec<(String, String)>> = RefCell::new(Vec::new());
    let callback = |app_id: &str, build_id: &str| {
        seen.borrow_mut()
            .push((app_id.to_string(), build_id.to_string()));
    };
    let applied = queue
        .process_pending(&steam, 100.0, Some(&callback))
        .unwrap();
    assert_eq!(applied, vec!["730".to_string()]);
    assert_eq!(
        seen.borrow().as_slice(),
        &[("730".to_string(), "999".to_string())]
    );
    assert!(queue.load().is_empty());
    let doc = Vdf::parse(
        &fs::read_to_string(steam.join("steamapps").join("appmanifest_730.acf")).unwrap(),
    )
    .unwrap();
    assert_eq!(doc.enter_str(&["AppState", "buildid"]), Some("999"));
    assert_eq!(
        doc.enter_str(&["AppState", "InstalledDepots", "731", "manifest"]),
        Some("new1")
    );

    // Processing an empty queue is a no-op.
    assert!(
        queue
            .process_pending(&steam, 200.0, None)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn process_keeps_entries_without_acf_or_while_still_downloading() {
    let tmp = TempDir::new("acfq-keep");
    let steam = tmp.path().join("steam");
    write_installed_acf(&steam, "732", "2");
    let queue = AcfPendingQueue::new(tmp.path());
    queue
        .enqueue_acf_edit("731", "111", &pins(&[]), 10.0)
        .unwrap();
    queue
        .enqueue_acf_edit("732", "222", &pins(&[]), 10.0)
        .unwrap();
    let applied = queue.process_pending(&steam, 100.0, None).unwrap();
    assert!(applied.is_empty());
    let entries = queue.load();
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().all(|entry| entry.attempts == 0));
}

#[test]
fn process_drops_stale_and_invalid_entries() {
    let tmp = TempDir::new("acfq-stale");
    let steam = tmp.path().join("steam");
    fs::create_dir_all(&steam).unwrap();
    let queue = AcfPendingQueue::new(tmp.path());
    queue
        .enqueue_acf_edit("730", "111", &pins(&[]), 0.0)
        .unwrap();
    // 8 days later the entry is stale and dropped.
    let applied = queue.process_pending(&steam, 8.0 * 86_400.0, None).unwrap();
    assert!(applied.is_empty());
    assert!(queue.load().is_empty());

    fs::write(
        tmp.path().join("acf_pending_queue.json"),
        r#"[{"app_id":"bad","build_id":"1","pins":{},"queued_at":999999,"attempts":0},
            {"app_id":"730","build_id":"nope","queued_at":999999,"attempts":0}]"#,
    )
    .unwrap();
    let applied = queue.process_pending(&steam, 1_000_000.0, None).unwrap();
    assert!(applied.is_empty());
    assert!(queue.load().is_empty());
}

#[test]
fn process_counts_attempts_when_the_acf_cannot_be_read() {
    let tmp = TempDir::new("acfq-attempts");
    let steam = tmp.path().join("steam");
    // A directory in place of the ACF makes the read fail.
    fs::create_dir_all(steam.join("steamapps").join("appmanifest_733.acf")).unwrap();
    let queue = AcfPendingQueue::new(tmp.path());
    queue
        .enqueue_acf_edit("733", "555", &pins(&[]), 10.0)
        .unwrap();
    let applied = queue.process_pending(&steam, 100.0, None).unwrap();
    assert!(applied.is_empty());
    let entries = queue.load();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].attempts, 1);

    // Corrupt JSON loads as an empty queue.
    fs::write(tmp.path().join("acf_pending_queue.json"), "{oops").unwrap();
    assert!(queue.load().is_empty());
}
