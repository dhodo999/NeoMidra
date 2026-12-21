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

//! Desktop notification and tray preference policy.

use std::path::PathBuf;

use crate::{QueueRunResult, SettingsService};

/// One desktop notification body produced by the notification policy.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DesktopNotification {
    /// Notification title.
    pub title: String,
    /// Notification body.
    pub body: String,
}

/// Reads notification/tray preferences and formats user-facing messages.
#[derive(Debug, Clone)]
pub struct NotificationService {
    data_dir: PathBuf,
}

impl NotificationService {
    /// Creates a notification service bound to `data_dir`.
    pub fn new(data_dir: impl Into<PathBuf>) -> NotificationService {
        NotificationService {
            data_dir: data_dir.into(),
        }
    }

    /// True when `enable_notifications` is enabled (default off).
    pub fn enabled(&self) -> bool {
        let raw = SettingsService::new(&self.data_dir)
            .get_value("enable_notifications")
            .unwrap_or_default();
        parse_bool(&raw, false)
    }

    /// True when closing the window hides to the tray (default on).
    pub fn close_to_tray(&self) -> bool {
        let raw = SettingsService::new(&self.data_dir)
            .get_value("close_to_tray")
            .unwrap_or_default();
        parse_bool(&raw, true)
    }

    /// Notification for a finished native download.
    pub fn download_finished(
        &self,
        game_name: &str,
        success: bool,
        detail: &str,
    ) -> Option<DesktopNotification> {
        if !self.enabled() {
            return None;
        }
        let label = display_name(game_name);
        if success {
            Some(DesktopNotification {
                title: "Download Complete".to_string(),
                body: format!("{label} finished downloading."),
            })
        } else {
            let detail = detail.trim();
            let body = if detail.is_empty() {
                format!("{label} did not finish downloading.")
            } else {
                format!("{label}: {detail}")
            };
            Some(DesktopNotification {
                title: "Download Failed".to_string(),
                body,
            })
        }
    }

    /// Notification for an Add Game metadata/library result.
    pub fn game_added(&self, game_name: &str, detail: &str) -> Option<DesktopNotification> {
        if !self.enabled() {
            return None;
        }
        let label = display_name(game_name);
        let detail = detail.trim();
        let body = if detail.is_empty() {
            format!("{label} was added to your Steam library.")
        } else {
            format!("{label}: {detail}")
        };
        Some(DesktopNotification {
            title: "Game Added".to_string(),
            body,
        })
    }

    /// Notification for a completed queue run (idle runs produce nothing).
    pub fn queue_finished(&self, result: &QueueRunResult) -> Option<DesktopNotification> {
        if !self.enabled() {
            return None;
        }
        if result.started == 0
            && result.completed == 0
            && result.failed == 0
            && result.cancelled == 0
            && result.paused == 0
        {
            return None;
        }
        let title = if result.failed > 0 {
            "Queue finished with errors"
        } else {
            "Queue run complete"
        };
        Some(DesktopNotification {
            title: title.to_string(),
            body: result.message.clone(),
        })
    }

    /// Notification for a queue run that failed to start or execute.
    pub fn queue_failed(&self, error: &str) -> Option<DesktopNotification> {
        if !self.enabled() {
            return None;
        }
        let detail = error.trim();
        Some(DesktopNotification {
            title: "Queue failed".to_string(),
            body: if detail.is_empty() {
                "The download queue stopped with an error.".to_string()
            } else {
                detail.to_string()
            },
        })
    }

    /// One-time hint shown when the window first hides to the system tray.
    pub fn tray_hint(&self) -> Option<DesktopNotification> {
        if !self.enabled() {
            return None;
        }
        Some(DesktopNotification {
            title: "SteaMidra".to_string(),
            body: "SteaMidra is running in the system tray. Click the ^ arrow near the clock to find it."
                .to_string(),
        })
    }
}

fn display_name(game_name: &str) -> &str {
    let trimmed = game_name.trim();
    if trimmed.is_empty() {
        "Download"
    } else {
        trimmed
    }
}

fn parse_bool(raw: &str, default: bool) -> bool {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => true,
        "false" | "0" | "no" | "off" => false,
        _ => default,
    }
}
