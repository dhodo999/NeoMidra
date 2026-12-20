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

//! Tests for process helpers (port of `sff/core/processes.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

use common::TempDir;
use sff_core::processes::{
    find_process_pid, is_proc_running, is_running_elevated, kill_process_by_name,
    launch_steam_unelevated, resolve_steam_exe,
};

#[cfg(windows)]
fn spawn_sleeper() -> (std::process::Child, &'static str) {
    let child = Command::new("cmd")
        .args(["/C", "ping -n 15 127.0.0.1 > NUL"])
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_millis(300));
    (child, "ping.exe")
}

#[cfg(unix)]
fn spawn_sleeper() -> (std::process::Child, &'static str) {
    let child = Command::new("sleep").arg("15").spawn().unwrap();
    thread::sleep(Duration::from_millis(200));
    (child, "sleep")
}

#[test]
fn is_proc_running_and_kill_work_for_a_spawned_process() {
    assert!(!is_proc_running("definitely-not-a-real-process-xyz"));
    assert!(find_process_pid("definitely-not-a-real-process-xyz").is_none());
    assert!(!kill_process_by_name("definitely-not-a-real-process-xyz"));

    let (mut child, name) = spawn_sleeper();
    assert!(is_proc_running(name));
    assert!(kill_process_by_name(name));
    let _ = child.wait();
}

#[test]
fn resolve_steam_exe_needs_an_existing_file() {
    let tmp = TempDir::new("proc-steam-exe");
    let steam = tmp.path().join("steam");
    fs::create_dir_all(&steam).unwrap();
    assert!(resolve_steam_exe(&steam).is_none());
    let exe = steam.join("steam.exe");
    fs::write(&exe, b"stub").unwrap();
    let resolved = resolve_steam_exe(&steam).unwrap();
    assert_eq!(resolved, sff_core::library::resolve_path(&exe).unwrap());
}

#[test]
fn elevation_check_is_safe_on_all_platforms() {
    let elevated = is_running_elevated();
    #[cfg(not(windows))]
    assert!(!elevated);
    #[cfg(windows)]
    let _ = elevated;
}

#[test]
fn launch_steam_unelevated_reports_missing_exe() {
    let missing = Path::new("/no/such/steam.exe");
    let (ok, message) = launch_steam_unelevated(missing, None);
    assert!(!ok);
    assert!(message.contains("steam.exe not found at"));
}

#[test]
fn launch_steam_unelevated_spawns_a_real_binary() {
    #[cfg(windows)]
    let binary = Path::new(r"C:\Windows\System32\hostname.exe");
    #[cfg(unix)]
    let binary = Path::new("/bin/true");
    if !binary.exists() {
        return;
    }
    let (ok, message) = launch_steam_unelevated(binary, None);
    assert!(ok, "launch failed: {message}");
    assert!(message.starts_with("Steam launched"), "got {message}");
}
