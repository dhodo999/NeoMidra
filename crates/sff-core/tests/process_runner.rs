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

//! Tests for the real process runner (`process_runner.rs`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::TempDir;
use sff_core::ddmod_launcher::SpawnFailure;
use sff_core::process_runner::{
    ProcessRequest, hide_console_window, run_command_capture, run_process, run_rclone,
    run_steamless,
};
use sff_core::steamless::{SteamlessCommand, SteamlessOutcome};

fn helper_args() -> Vec<String> {
    vec![
        "--exact".to_string(),
        "process_helper_mode".to_string(),
        "--nocapture".to_string(),
    ]
}

fn current_exe() -> String {
    std::env::current_exe()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn helper_request() -> ProcessRequest {
    ProcessRequest::new(current_exe()).args(&helper_args())
}

#[test]
fn process_helper_mode() {
    let Ok(mode) = std::env::var("SFF_PROCESS_HELPER") else {
        return;
    };
    match mode.as_str() {
        "info" => {
            println!(
                "out:{}",
                std::env::var("SFF_HELPER_VAR").unwrap_or_default()
            );
            println!(
                "removed:{}",
                std::env::var("SFF_HELPER_REMOVE").unwrap_or_else(|_| "missing".to_string())
            );
            println!(
                "cwd:{}",
                std::env::current_dir()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default()
            );
            eprintln!("err-line");
            std::process::exit(3);
        }
        "sleep" => {
            std::thread::sleep(Duration::from_secs(5));
            std::process::exit(0);
        }
        _ => std::process::exit(0),
    }
}

#[test]
fn run_process_captures_output_env_cwd_and_exit_code() {
    let dir = TempDir::new("process_cwd");
    let request = helper_request()
        .env("SFF_PROCESS_HELPER", "info")
        .env("SFF_HELPER_VAR", "hello")
        .env("SFF_HELPER_REMOVE", "present")
        .env_remove("SFF_HELPER_REMOVE")
        .current_dir(dir.path());
    let output = run_process(&request).unwrap();
    assert!(!output.timed_out);
    assert!(!output.success());
    assert_eq!(output.exit_code, Some(3));
    assert!(
        output.stdout.contains("out:hello"),
        "stdout: {}",
        output.stdout
    );
    assert!(
        output.stdout.contains("removed:missing"),
        "stdout: {}",
        output.stdout
    );
    assert!(
        output.stdout.contains(&dir.path().display().to_string()),
        "stdout: {}",
        output.stdout
    );
    assert!(
        output.stderr.contains("err-line"),
        "stderr: {}",
        output.stderr
    );
}

#[test]
fn run_process_times_out_and_kills_child() {
    let request = helper_request()
        .env("SFF_PROCESS_HELPER", "sleep")
        .timeout(Duration::from_millis(150));
    let started = Instant::now();
    let output = run_process(&request).unwrap();
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(output.timed_out);
    assert!(!output.success());
    assert!(output.exit_code.is_none() || output.exit_code != Some(0));
}

#[test]
fn run_process_reports_spawn_errors() {
    let request = ProcessRequest::new("definitely-not-a-real-steamidra-binary").arg("--version");
    let error = run_process(&request).unwrap_err();
    assert!(!error.to_string().is_empty());
}

#[test]
fn ddmod_and_rclone_adapters_use_the_real_runner() {
    let args = helper_args();
    let output = run_command_capture(Path::new(&current_exe()), &args).unwrap();
    assert_eq!(output.returncode, 0);
    let missing =
        run_command_capture(Path::new("/definitely/missing/ddmod-binary"), &[]).unwrap_err();
    assert_eq!(missing, SpawnFailure::NotFound);

    let mut argv = vec![current_exe()];
    argv.extend(args);
    let (code, _stderr) = run_rclone(&argv);
    assert_eq!(code, 0);
    let (code, stderr) = run_rclone(&["missing-rclone-binary".to_string()]);
    assert_eq!(code, -1);
    assert!(!stderr.is_empty());
    let (code, stderr) = run_rclone(&[]);
    assert_eq!(code, -1);
    assert!(!stderr.is_empty());
}

#[test]
fn steamless_adapter_runs_dotnet_command_and_maps_errors() {
    let dir = TempDir::new("steamless_adapter");
    let exe = current_exe();
    let command = SteamlessCommand {
        dotnet_path: Path::new(&exe),
        dll: Path::new("--exact"),
        exe_path: Path::new("game.exe"),
        args: vec!["process_helper_mode".to_string(), "--nocapture".to_string()],
        cwd: dir.path().to_path_buf(),
        dotnet_root: dir.path().to_path_buf(),
    };
    match run_steamless(&command).unwrap() {
        SteamlessOutcome::Code { code, stdout } => {
            assert_eq!(code, 0);
            assert!(stdout.contains("running 1 test"), "stdout: {stdout}");
        }
        SteamlessOutcome::Timeout => panic!("unexpected timeout"),
    }
    let missing = SteamlessCommand {
        dotnet_path: Path::new("/definitely/missing/dotnet"),
        dll: Path::new("Steamless.CLI.dll"),
        exe_path: Path::new("game.exe"),
        args: Vec::new(),
        cwd: dir.path().to_path_buf(),
        dotnet_root: dir.path().to_path_buf(),
    };
    assert!(run_steamless(&missing).is_err());
}

#[test]
fn steamstub_adapter_runs_program_and_maps_errors() {
    let dir = TempDir::new("steamstub_adapter");
    let exe = current_exe();
    let request = sff_core::steamstub::SteamStubRunRequest {
        program: Path::new(&exe),
        args: helper_args(),
        cwd: dir.path().to_path_buf(),
        dotnet_root: None,
    };
    let output = sff_core::process_runner::run_steamstub(&request).unwrap();
    assert_eq!(output.exit_code, Some(0));
    assert!(
        output.stdout.contains("running 1 test"),
        "stdout: {}",
        output.stdout
    );
    let missing = sff_core::steamstub::SteamStubRunRequest {
        program: Path::new("/definitely/missing/steamless"),
        args: Vec::new(),
        cwd: dir.path().to_path_buf(),
        dotnet_root: Some(dir.path().to_path_buf()),
    };
    assert!(sff_core::process_runner::run_steamstub(&missing).is_err());
}

#[test]
fn hidden_console_helper_keeps_process_capture_working() {
    let mut command = std::process::Command::new(current_exe());
    command.args(helper_args());
    command.env("SFF_PROCESS_HELPER", "info");
    hide_console_window(&mut command);
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(3));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("out:"), "stdout: {stdout}");
}
