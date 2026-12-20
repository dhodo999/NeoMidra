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

//! Tests for the DDMod launcher and .NET 9 installer
//! (`sff/store/ddmod_launcher.py`, `sff/downloads/dotnet_utils.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};

use common::{FakeHttp, TempDir};
use sff_core::ddmod_launcher::{CommandOutput, SpawnFailure, format_report, run_command_with};
use sff_core::dotnet_utils::{
    DOTNET_INSTALL_PS1_URL, DOTNET_INSTALL_SH_URL, InstallOutcome, ScriptRun,
    compute_dotnet_env_update, ensure_dotnet_9_with, install_dotnet_9_linux,
    install_dotnet_9_windows, windows_install_command,
};

#[test]
fn ddmod_runner_and_report_formatting() {
    let calls: RefCell<Vec<(PathBuf, Vec<String>)>> = RefCell::new(Vec::new());
    let ok_spawn = |exe: &Path, args: &[String]| {
        calls.borrow_mut().push((exe.to_path_buf(), args.to_vec()));
        Ok(CommandOutput {
            returncode: 0,
            stdout: "  all good  \n".to_string(),
            stderr: "warn".to_string(),
        })
    };
    let (rc, stdout, stderr) =
        run_command_with(Path::new("/bin/ddmod"), &["--a".into()], &ok_spawn);
    assert_eq!(rc, 0);
    assert_eq!(stdout, "  all good  \n");
    assert_eq!(stderr, "warn");
    assert_eq!(calls.borrow()[0].0, Path::new("/bin/ddmod"));
    assert_eq!(calls.borrow()[0].1, vec!["--a".to_string()]);

    let missing = |_: &Path, _: &[String]| Err(SpawnFailure::NotFound);
    let (rc, stdout, stderr) = run_command_with(Path::new("/missing/ddmod"), &[], &missing);
    assert_eq!(rc, -1);
    assert_eq!(stdout, "");
    assert_eq!(stderr, "Executable not found: /missing/ddmod");

    let other = |_: &Path, _: &[String]| Err(SpawnFailure::Other("denied".into()));
    let (rc, stdout, stderr) = run_command_with(Path::new("/bin/x"), &[], &other);
    assert_eq!(rc, -1);
    assert_eq!(stdout, "");
    assert_eq!(stderr, "denied");

    assert_eq!(
        format_report(0, " done \n".into(), "warn".into()),
        ("DDMod success".to_string(), "done".to_string())
    );
    assert_eq!(
        format_report(0, "   ".into(), "warn".into()),
        ("DDMod success".to_string(), "Done.".to_string())
    );
    assert_eq!(
        format_report(2, "out".into(), " err \n".into()),
        ("DDMod failed".to_string(), "Exit 2\n\nerr".to_string())
    );
    assert_eq!(
        format_report(2, " out ".into(), "  ".into()),
        ("DDMod failed".to_string(), "Exit 2\n\nout".to_string())
    );
    assert_eq!(
        format_report(2, "".into(), "".into()),
        (
            "DDMod failed".to_string(),
            "Exit 2\n\n(no output)".to_string()
        )
    );
}

#[test]
fn windows_installer_builds_command_and_retries() {
    let tmp = TempDir::new("du-win");
    let root = tmp.path().join("dotnet");
    let script = tmp.path().join("dotnet-install.ps1");
    let (program, args) = windows_install_command(&root, &script);
    assert_eq!(program, "powershell");
    assert_eq!(
        args,
        vec![
            "-NoProfile".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-File".to_string(),
            script.display().to_string(),
            "-Channel".to_string(),
            "9.0".to_string(),
            "-Runtime".to_string(),
            "dotnet".to_string(),
            "-InstallDir".to_string(),
            root.display().to_string(),
        ]
    );
    let http = FakeHttp::new().route(DOTNET_INSTALL_PS1_URL, 200, b"script-body".to_vec());
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    let attempts: RefCell<usize> = RefCell::new(0);
    let created = RefCell::new(false);
    let exists = |path: &Path| {
        if path.ends_with("dotnet.exe") {
            *created.borrow()
        } else {
            path.exists()
        }
    };
    let run = |script_path: &Path, install_root: &Path| -> Result<InstallOutcome, String> {
        *attempts.borrow_mut() += 1;
        assert_eq!(fs::read(script_path).unwrap(), b"script-body");
        assert_eq!(install_root, root);
        *created.borrow_mut() = true;
        Ok(InstallOutcome::Exited(0))
    };
    assert!(install_dotnet_9_windows(
        &root, &script, &http, &run, &exists, &print_fn
    ));
    assert_eq!(*attempts.borrow(), 1);
    assert_eq!(http.request_count(), 1);
    assert_eq!(http.requests()[0].timeout_ms, Some(30_000));
    assert!(!script.exists());
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Installing .NET 9 runtime (attempt 1/2)...")
    );
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == ".NET 9 installed successfully.")
    );

    let prints2: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print2 = |line: &str| prints2.borrow_mut().push(line.to_string());
    let http2 = FakeHttp::new().route(DOTNET_INSTALL_PS1_URL, 200, b"body".to_vec());
    let attempts2: RefCell<usize> = RefCell::new(0);
    let run2 = |_: &Path, _: &Path| -> Result<InstallOutcome, String> {
        let mut count = attempts2.borrow_mut();
        *count += 1;
        if *count == 1 {
            Ok(InstallOutcome::TimedOut)
        } else {
            Ok(InstallOutcome::Exited(1))
        }
    };
    assert!(!install_dotnet_9_windows(
        &root,
        &script,
        &http2,
        &run2,
        &|_| false,
        &print2
    ));
    assert_eq!(*attempts2.borrow(), 2);
    assert!(!script.exists());
    assert!(
        prints2
            .borrow()
            .iter()
            .any(|line| line == "Timeout while installing .NET 9.")
    );
    assert!(
        prints2
            .borrow()
            .iter()
            .any(|line| line == "Installing .NET 9 runtime (attempt 2/2)...")
    );

    let prints3: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print3 = |line: &str| prints3.borrow_mut().push(line.to_string());
    let http3 = FakeHttp::new().route(DOTNET_INSTALL_PS1_URL, 503, "down");
    let no_run = |_: &Path, _: &Path| -> Result<InstallOutcome, String> {
        Err("should not run".to_string())
    };
    assert!(!install_dotnet_9_windows(
        &root,
        &script,
        &http3,
        &no_run,
        &|_| false,
        &print3
    ));
    assert!(
        prints3
            .borrow()
            .iter()
            .any(|line| line.contains("Error installing .NET 9:"))
    );
    assert!(
        prints3
            .borrow()
            .iter()
            .any(|line| line.contains("HTTP 503"))
    );

    let http4 = FakeHttp::new().route(DOTNET_INSTALL_PS1_URL, 200, b"body".to_vec());
    let prints4: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print4 = |line: &str| prints4.borrow_mut().push(line.to_string());
    let err_run = |_: &Path, _: &Path| -> Result<InstallOutcome, String> {
        Err("powershell missing".to_string())
    };
    assert!(!install_dotnet_9_windows(
        &root,
        &script,
        &http4,
        &err_run,
        &|_| false,
        &print4
    ));
    assert!(
        prints4
            .borrow()
            .iter()
            .any(|line| line == "Error installing .NET 9: powershell missing")
    );
}

#[test]
fn linux_installer_cleans_env_streams_output_and_cleans_script() {
    let tmp = TempDir::new("du-linux");
    let script = tmp.path().join("dotnet-install.sh");
    let home = tmp.path().join("home");
    let base_env = vec![
        ("LD_LIBRARY_PATH".to_string(), "libs".to_string()),
        ("LD_PRELOAD".to_string(), "pre".to_string()),
        ("KEEP".to_string(), "1".to_string()),
    ];
    let http = FakeHttp::new().route(DOTNET_INSTALL_SH_URL, 200, b"#!/bin/sh\n".to_vec());
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    let seen_env: RefCell<Vec<(String, String)>> = RefCell::new(Vec::new());
    let run = |script_path: &Path, env: &[(String, String)]| -> Result<ScriptRun, String> {
        assert_eq!(script_path, script);
        assert_eq!(fs::read(script_path).unwrap(), b"#!/bin/sh\n");
        *seen_env.borrow_mut() = env.to_vec();
        Ok(ScriptRun {
            lines: vec![
                "line one ".to_string(),
                "".to_string(),
                "line two".to_string(),
            ],
            returncode: 0,
        })
    };
    assert!(install_dotnet_9_linux(
        &script, &home, &base_env, &http, &run, &print_fn
    ));
    assert!(!script.exists());
    let env = seen_env.borrow();
    assert!(!env.iter().any(|(k, _)| k == "LD_LIBRARY_PATH"));
    assert!(!env.iter().any(|(k, _)| k == "LD_PRELOAD"));
    assert!(env.iter().any(|(k, v)| k == "KEEP" && v == "1"));
    assert!(
        env.iter()
            .any(|(k, v)| k == "DOTNET_ROOT" && *v == home.join(".dotnet").display().to_string())
    );
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Downloading dotnet-install.sh...")
    );
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Installing .NET 9 runtime (this may take a minute)...")
    );
    assert!(prints.borrow().iter().any(|line| line == "line one"));
    assert!(prints.borrow().iter().any(|line| line == "line two"));
    assert!(!prints.borrow().iter().any(|line| line.is_empty()));

    let http2 = FakeHttp::new().route(DOTNET_INSTALL_SH_URL, 200, b"body".to_vec());
    let fail_run = |_: &Path, _: &[(String, String)]| -> Result<ScriptRun, String> {
        Ok(ScriptRun {
            lines: vec![],
            returncode: 3,
        })
    };
    let prints2: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print2 = |line: &str| prints2.borrow_mut().push(line.to_string());
    assert!(!install_dotnet_9_linux(
        &script, &home, &base_env, &http2, &fail_run, &print2
    ));
    assert!(!script.exists());

    let http3 = FakeHttp::new().route(DOTNET_INSTALL_SH_URL, 200, b"body".to_vec());
    let err_run =
        |_: &Path, _: &[(String, String)]| -> Result<ScriptRun, String> { Err("boom".to_string()) };
    let prints3: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print3 = |line: &str| prints3.borrow_mut().push(line.to_string());
    assert!(!install_dotnet_9_linux(
        &script, &home, &base_env, &http3, &err_run, &print3
    ));
    assert!(
        prints3
            .borrow()
            .iter()
            .any(|line| line == "dotnet-install.sh failed: boom")
    );
    assert!(!script.exists());

    let http4 = FakeHttp::new().route(DOTNET_INSTALL_SH_URL, 404, "");
    let no_run =
        |_: &Path, _: &[(String, String)]| -> Result<ScriptRun, String> { Err("no".to_string()) };
    let prints4: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print4 = |line: &str| prints4.borrow_mut().push(line.to_string());
    assert!(!install_dotnet_9_linux(
        &script, &home, &base_env, &http4, &no_run, &print4
    ));
    assert!(
        prints4
            .borrow()
            .iter()
            .any(|line| line.contains("Failed to download dotnet-install.sh:"))
    );
    let http5 = FakeHttp::new();
    let prints5: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print5 = |line: &str| prints5.borrow_mut().push(line.to_string());
    assert!(!install_dotnet_9_linux(
        &script, &home, &base_env, &http5, &no_run, &print5
    ));
    assert!(
        prints5
            .borrow()
            .iter()
            .any(|line| line.starts_with("Failed to download dotnet-install.sh:"))
    );
    assert_eq!(http5.requests()[0].timeout_ms, Some(60_000));
}

#[test]
fn ensure_dotnet_9_flow_and_env_update() {
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    let installer_called = Cell::new(false);
    let installer = |_: &dyn Fn(&str)| {
        installer_called.set(true);
        false
    };
    let env_calls: RefCell<Vec<(String, String)>> = RefCell::new(Vec::new());
    let env_apply = |key: &str, value: &str| {
        env_calls
            .borrow_mut()
            .push((key.to_string(), value.to_string()));
    };
    let found = ensure_dotnet_9_with(
        true,
        &|| Some("/found/dotnet.exe".to_string()),
        &installer,
        &installer,
        "/usr/bin",
        &env_apply,
        &print_fn,
    );
    assert!(found);
    assert!(!installer_called.get());
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == ".NET 9 found: /found/dotnet.exe")
    );

    // Installer succeeds on Windows; path appears on the second lookup.
    let prints2: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print2 = |line: &str| prints2.borrow_mut().push(line.to_string());
    let lookups = Cell::new(0usize);
    let find = || {
        let count = lookups.get() + 1;
        lookups.set(count);
        if count == 1 {
            None
        } else {
            Some("C:/dotnet/dotnet.exe".to_string())
        }
    };
    let win_ok = |_: &dyn Fn(&str)| true;
    let linux_unused = |_: &dyn Fn(&str)| false;
    let env_calls2: RefCell<Vec<(String, String)>> = RefCell::new(Vec::new());
    let env_apply2 = |key: &str, value: &str| {
        env_calls2
            .borrow_mut()
            .push((key.to_string(), value.to_string()));
    };
    assert!(ensure_dotnet_9_with(
        true,
        &find,
        &win_ok,
        &linux_unused,
        "C:/Windows",
        &env_apply2,
        &print2
    ));
    assert!(
        prints2
            .borrow()
            .iter()
            .any(|line| line == ".NET 9 not found. Attempting auto-install...")
    );
    assert!(
        prints2
            .borrow()
            .iter()
            .any(|line| line == ".NET 9 installed: C:/dotnet/dotnet.exe")
    );
    let env = env_calls2.borrow();
    assert!(
        env.iter()
            .any(|(k, v)| k == "DOTNET_ROOT" && v == "C:/dotnet")
    );
    assert!(
        env.iter()
            .any(|(k, v)| k == "PATH" && v == "C:/dotnet;C:/Windows")
    );

    // Already-present PATH entry is not duplicated.
    let lookups3 = Cell::new(0usize);
    let find3 = || {
        let count = lookups3.get() + 1;
        lookups3.set(count);
        if count == 1 {
            None
        } else {
            Some("/dotnet/dotnet".to_string())
        }
    };
    let env_calls3: RefCell<Vec<(String, String)>> = RefCell::new(Vec::new());
    let env_apply3 = |key: &str, value: &str| {
        env_calls3
            .borrow_mut()
            .push((key.to_string(), value.to_string()));
    };
    let prints3: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print3 = |line: &str| prints3.borrow_mut().push(line.to_string());
    let win_unused = |_: &dyn Fn(&str)| false;
    let linux_ok = |_: &dyn Fn(&str)| true;
    assert!(ensure_dotnet_9_with(
        false,
        &find3,
        &win_unused,
        &linux_ok,
        "/usr/bin:/dotnet",
        &env_apply3,
        &print3
    ));
    assert!(
        env_calls3
            .borrow()
            .iter()
            .any(|(k, v)| k == "DOTNET_ROOT" && v == "/dotnet")
    );
    assert!(!env_calls3.borrow().iter().any(|(k, _)| k == "PATH"));

    // Installer failure prints manual instructions for each platform.
    for is_windows in [true, false] {
        let prints4: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let print4 = |line: &str| prints4.borrow_mut().push(line.to_string());
        let fail = |_: &dyn Fn(&str)| false;
        let noop_env = |_: &str, _: &str| {};
        assert!(!ensure_dotnet_9_with(
            is_windows,
            &|| None,
            &fail,
            &fail,
            "",
            &noop_env,
            &print4
        ));
        assert!(
            prints4
                .borrow()
                .iter()
                .any(|line| line == ".NET 9 installation failed. Please install manually:")
        );
        if is_windows {
            assert!(
                prints4.borrow().iter().any(|line| line
                    == "  Download from: https://dotnet.microsoft.com/download/dotnet/9.0")
            );
        } else {
            assert!(prints4.borrow().iter().any(|line| line
                == "  curl -sSL https://dot.net/v1/dotnet-install.sh | bash -s -- --channel 9.0 --runtime dotnet"));
        }
    }

    let (root, path) = compute_dotnet_env_update("C:/dotnet/dotnet.exe", "C:/Windows", ";");
    assert_eq!(root, "C:/dotnet");
    assert_eq!(path, "C:/dotnet;C:/Windows");
    let (_, existing) =
        compute_dotnet_env_update("C:/dotnet/dotnet.exe", "C:/Windows;C:/dotnet", ";");
    assert_eq!(existing, "C:/Windows;C:/dotnet");
}
