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

//! Progress reporter state ported from `sff/downloads/progress.py`.
//! Rendering is left to the CLI/GUI; this tracks counts, labels and timing.

use std::time::Instant;

/// Counted progress tracker.
#[derive(Debug, Clone)]
pub struct ProgressTracker {
    total: u64,
    description: String,
    unit: String,
    unit_scale: bool,
    current: u64,
    started: Instant,
}

impl ProgressTracker {
    /// Starts a tracker for `total` items with a description and unit.
    pub fn new(total: u64, description: &str, unit: &str, unit_scale: bool) -> ProgressTracker {
        ProgressTracker {
            total,
            description: description.to_string(),
            unit: unit.to_string(),
            unit_scale,
            current: 0,
            started: Instant::now(),
        }
    }

    /// Adds `n` completed items.
    pub fn update(&mut self, n: u64) {
        self.current = self.current.saturating_add(n);
    }

    /// Changes the description label.
    pub fn set_description(&mut self, description: &str) {
        self.description = description.to_string();
    }

    /// Total item count.
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Completed item count.
    pub fn current(&self) -> u64 {
        self.current
    }

    /// Current description.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// Current unit label.
    pub fn unit(&self) -> &str {
        &self.unit
    }

    /// Whether unit scaling is enabled.
    pub fn unit_scale(&self) -> bool {
        self.unit_scale
    }

    /// Completion percentage (`0.0` when total is zero).
    pub fn percent(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.current as f64 / self.total as f64 * 100.0
        }
    }

    /// Elapsed seconds since creation.
    pub fn elapsed_secs(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Finishes the tracker and returns the completion log line.
    pub fn close(&self) -> String {
        format!(
            "{} completed in {:.2}s",
            self.description,
            self.elapsed_secs()
        )
    }
}

/// Indeterminate progress spinner state.
#[derive(Debug, Clone)]
pub struct SpinnerProgress {
    description: String,
    started: Instant,
}

impl SpinnerProgress {
    /// Starts a spinner with a description.
    pub fn new(description: &str) -> SpinnerProgress {
        SpinnerProgress {
            description: description.to_string(),
            started: Instant::now(),
        }
    }

    /// Changes the description label.
    pub fn update_description(&mut self, description: &str) {
        self.description = description.to_string();
    }

    /// Current description.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// Elapsed seconds since creation.
    pub fn elapsed_secs(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Finishes the spinner and returns its final label.
    pub fn close(&self) -> String {
        format!("{}: {:.2}s", self.description, self.elapsed_secs())
    }
}

/// Creates a counted progress tracker.
pub fn create_progress_bar(
    total: u64,
    description: &str,
    unit: &str,
    unit_scale: bool,
) -> ProgressTracker {
    ProgressTracker::new(total, description, unit, unit_scale)
}

/// Creates a spinner progress tracker.
pub fn create_spinner(description: &str) -> SpinnerProgress {
    SpinnerProgress::new(description)
}
