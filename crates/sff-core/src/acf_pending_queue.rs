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

//! Persistent queue for deferred ACF edits (downgrade build ids).
//!
//! Port of `sff/game/acf_pending_queue.py`: edits are queued until the ACF
//! exists, the game is fully installed (`StateFlags` bit 4) and the write
//! sticks. Entries older than seven days are dropped. The callback runs for
//! every applied entry; the current time is injected for determinism.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::vdf::Vdf;
use crate::writer::{find_app_manifest_acf, sync_acf_downgrade};

/// Stale entries older than this many days are dropped.
pub const MAX_AGE_DAYS: f64 = 7.0;

/// Callback invoked with `(app_id, build_id)` for every applied edit.
pub type AppliedCallback<'a> = &'a dyn Fn(&str, &str);

/// One queued ACF edit.
#[derive(Debug, Clone, PartialEq)]
pub struct AcfEdit {
    /// App id (digits).
    pub app_id: String,
    /// Target build id (digits).
    pub build_id: String,
    /// Depot id -> manifest GID pins.
    pub pins: BTreeMap<String, String>,
    /// When the edit was queued.
    pub queued_at: f64,
    /// Failed apply attempts so far.
    pub attempts: u32,
}

/// File-backed queue of deferred ACF edits.
pub struct AcfPendingQueue {
    path: PathBuf,
}

impl AcfPendingQueue {
    /// Opens the queue stored as `acf_pending_queue.json` under `data_dir`.
    pub fn new(data_dir: &Path) -> AcfPendingQueue {
        AcfPendingQueue {
            path: data_dir.join("acf_pending_queue.json"),
        }
    }

    /// Loads the persisted entries, skipping non-object rows.
    pub fn load(&self) -> Vec<AcfEdit> {
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return Vec::new();
        };
        let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(&text) else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        for row in rows {
            let Some(object) = row.as_object() else {
                continue;
            };
            let pins = object
                .get("pins")
                .and_then(Value::as_object)
                .map(|map| {
                    map.iter()
                        .map(|(key, value)| (key.clone(), scalar_text(value)))
                        .collect()
                })
                .unwrap_or_default();
            entries.push(AcfEdit {
                app_id: object.get("app_id").map(scalar_text).unwrap_or_default(),
                build_id: object.get("build_id").map(scalar_text).unwrap_or_default(),
                pins,
                queued_at: object
                    .get("queued_at")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0),
                attempts: object
                    .get("attempts")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .min(u64::from(u32::MAX)) as u32,
            });
        }
        entries
    }

    /// Queues or refreshes an edit. Returns `false` for non-numeric ids.
    pub fn enqueue_acf_edit(
        &self,
        app_id: &str,
        build_id: &str,
        pins: &BTreeMap<String, String>,
        now: f64,
    ) -> io::Result<bool> {
        let app_id = app_id.trim();
        let build_id = build_id.trim();
        if !is_digits(app_id) || !is_digits(build_id) {
            return Ok(false);
        }
        let pins: BTreeMap<String, String> = pins
            .iter()
            .map(|(depot, manifest)| (depot.to_string(), manifest.to_string()))
            .collect();
        let mut entries = self.load();
        if let Some(existing) = entries
            .iter_mut()
            .find(|entry| entry.app_id == app_id && entry.build_id == build_id)
        {
            existing.pins = pins;
            existing.queued_at = now;
            self.save(&entries)?;
            return Ok(true);
        }
        entries.push(AcfEdit {
            app_id: app_id.to_string(),
            build_id: build_id.to_string(),
            pins,
            queued_at: now,
            attempts: 0,
        });
        self.save(&entries)?;
        Ok(true)
    }

    /// Applies every queued edit that can stick, returning applied app ids.
    pub fn process_pending(
        &self,
        steam_path: &Path,
        now: f64,
        on_applied: Option<AppliedCallback<'_>>,
    ) -> io::Result<Vec<String>> {
        let entries = self.load();
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let mut remaining = Vec::new();
        let mut applied = Vec::new();
        for mut entry in entries {
            if !is_digits(&entry.app_id) || !is_digits(&entry.build_id) {
                continue;
            }
            if now - entry.queued_at > MAX_AGE_DAYS * 86_400.0 {
                continue;
            }
            let Some(acf_path) = find_app_manifest_acf(steam_path, &entry.app_id) else {
                remaining.push(entry);
                continue;
            };
            let Ok(text) = std::fs::read_to_string(&acf_path) else {
                entry.attempts = entry.attempts.saturating_add(1);
                remaining.push(entry);
                continue;
            };
            let Ok(doc) = Vdf::parse(&text) else {
                entry.attempts = entry.attempts.saturating_add(1);
                remaining.push(entry);
                continue;
            };
            let flags: i64 = doc
                .enter_str(&["AppState", "StateFlags"])
                .and_then(|raw| raw.trim().parse::<i64>().ok())
                .unwrap_or(0);
            if flags & 4 == 0 {
                remaining.push(entry);
                continue;
            }
            entry.attempts = entry.attempts.saturating_add(1);
            match sync_acf_downgrade(&acf_path, &entry.build_id, &entry.pins) {
                Ok(true) => {
                    applied.push(entry.app_id.clone());
                    if let Some(callback) = on_applied {
                        callback(&entry.app_id, &entry.build_id);
                    }
                }
                _ => remaining.push(entry),
            }
        }
        self.save(&remaining)?;
        Ok(applied)
    }

    fn save(&self, entries: &[AcfEdit]) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let rows: Vec<Value> = entries
            .iter()
            .map(|entry| {
                json!({
                    "app_id": entry.app_id,
                    "build_id": entry.build_id,
                    "pins": entry.pins,
                    "queued_at": entry.queued_at,
                    "attempts": entry.attempts,
                })
            })
            .collect();
        let text = serde_json::to_string_pretty(&Value::Array(rows))
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)
    }
}

fn is_digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        _ => String::new(),
    }
}
