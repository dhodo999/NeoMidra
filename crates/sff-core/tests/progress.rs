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

//! Tests for `sff/downloads/progress.py`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use sff_core::progress::{ProgressTracker, SpinnerProgress, create_progress_bar, create_spinner};

#[test]
fn progress_tracker_tracks_counts_and_description() {
    let mut tracker = ProgressTracker::new(10, "Downloading", "it", false);
    assert_eq!(tracker.total(), 10);
    assert_eq!(tracker.current(), 0);
    assert_eq!(tracker.percent(), 0.0);
    assert_eq!(tracker.description(), "Downloading");

    tracker.update(3);
    assert_eq!(tracker.current(), 3);
    assert_eq!(tracker.percent(), 30.0);
    tracker.update(7);
    assert_eq!(tracker.current(), 10);
    assert_eq!(tracker.percent(), 100.0);

    tracker.set_description("Extracting");
    assert_eq!(tracker.description(), "Extracting");

    let message = tracker.close();
    assert!(message.contains("Extracting completed in"));
    assert!(message.ends_with('s'));
}

#[test]
fn progress_tracker_zero_total_and_unit_scale() {
    let tracker = ProgressTracker::new(0, "Empty", "B", true);
    assert_eq!(tracker.percent(), 0.0);
    assert_eq!(tracker.unit(), "B");
    let _ = create_progress_bar(5, "Copy", "it", false);
}

#[test]
fn spinner_updates_description_and_closes() {
    let mut spinner = SpinnerProgress::new("Starting");
    assert_eq!(spinner.description(), "Starting");
    spinner.update_description("Still working");
    assert_eq!(spinner.description(), "Still working");
    let message = spinner.close();
    assert!(message.contains("Still working"));
    let _ = create_spinner("Spinner");
}
