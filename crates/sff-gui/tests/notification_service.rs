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

//! GUI desktop notification and tray preference tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sff_gui::{NotificationService, QueueRunResult, SettingsService};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "sff-gui-notify-{label}-{}-{id}",
            std::process::id()
        ));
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

#[test]
fn notification_settings_defaults_and_preferences() {
    let tmp = TempDir::new("prefs");
    let data = tmp.path().join("data");
    let service = NotificationService::new(&data);
    assert!(!service.enabled(), "notifications default off");
    assert!(service.close_to_tray(), "close_to_tray defaults on");
    assert!(service.download_finished("Test Game", true, "").is_none());

    let settings = SettingsService::new(&data);
    settings.set_value("enable_notifications", "True").unwrap();
    assert!(service.enabled());
    settings.set_value("enable_notifications", "False").unwrap();
    assert!(!service.enabled());
    settings.set_value("enable_notifications", "1").unwrap();
    assert!(service.enabled());

    settings.set_value("close_to_tray", "False").unwrap();
    assert!(!service.close_to_tray());
    settings.set_value("close_to_tray", "off").unwrap();
    assert!(!service.close_to_tray());
    settings.set_value("close_to_tray", "True").unwrap();
    assert!(service.close_to_tray());
}

#[test]
fn notification_service_formats_messages_only_when_enabled() {
    let tmp = TempDir::new("messages");
    let data = tmp.path().join("data");
    SettingsService::new(&data)
        .set_value("enable_notifications", "True")
        .unwrap();
    let service = NotificationService::new(&data);

    let success = service.download_finished("Test Game", true, "").unwrap();
    assert_eq!(success.title, "Download Complete");
    assert!(success.body.contains("Test Game"), "body: {}", success.body);
    assert!(success.body.contains("finished"), "body: {}", success.body);
    let failed = service
        .download_finished("Test Game", false, "disk full")
        .unwrap();
    assert_eq!(failed.title, "Download Failed");
    assert!(failed.body.contains("disk full"), "body: {}", failed.body);

    let added = service.game_added("Test Game", "Added to Steam.").unwrap();
    assert_eq!(added.title, "Game Added");
    assert!(added.body.contains("Test Game"));
    assert!(added.body.contains("Added to Steam."));

    let hint = service.tray_hint().unwrap();
    assert_eq!(hint.title, "SteaMidra");
    assert!(hint.body.contains("system tray"), "body: {}", hint.body);

    let failed_run = QueueRunResult {
        started: 3,
        completed: 2,
        failed: 1,
        cancelled: 0,
        paused: 0,
        message: "Queue run finished: 2 completed, 1 failed, 0 cancelled, 0 paused".to_string(),
    };
    let queue_note = service.queue_finished(&failed_run).unwrap();
    assert_eq!(queue_note.title, "Queue finished with errors");
    assert_eq!(queue_note.body, failed_run.message);
    let clean_run = QueueRunResult {
        started: 1,
        completed: 1,
        failed: 0,
        cancelled: 0,
        paused: 0,
        message: "Queue run finished: 1 completed, 0 failed, 0 cancelled, 0 paused".to_string(),
    };
    let clean_note = service.queue_finished(&clean_run).unwrap();
    assert_eq!(clean_note.title, "Queue run complete");
    let idle_run = QueueRunResult {
        started: 0,
        completed: 0,
        failed: 0,
        cancelled: 0,
        paused: 0,
        message: "Queue is idle — nothing to download".to_string(),
    };
    assert!(service.queue_finished(&idle_run).is_none());
    let queue_error = service.queue_failed("network down").unwrap();
    assert_eq!(queue_error.title, "Queue failed");
    assert_eq!(queue_error.body, "network down");

    SettingsService::new(&data)
        .set_value("enable_notifications", "False")
        .unwrap();
    assert!(service.download_finished("Test Game", true, "").is_none());
    assert!(service.game_added("Test Game", "").is_none());
    assert!(service.tray_hint().is_none());
    assert!(service.queue_finished(&failed_run).is_none());
    assert!(service.queue_failed("network down").is_none());
}
