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

//! Tests for Linux Steam process management
//! (`sff/linux/steam_process.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

use common::TempDir;
use sff_core::linux_steam_process::{
    BrokenInstall, KillContext, MapReadError, SYSTEM_TOOL_ENV_KEYS, SlsLaunchContext, SpawnError,
    StartContext, StartStatus, clean_env_pairs, default_library_inject_paths,
    default_slssteam_paths, find_manual_steam_so, manual_steam_roots, parse_proc_maps, start_steam,
    start_steam_with_slssteam,
};

type SpawnLog = RefCell<Vec<(String, Vec<(String, String)>)>>;

fn no_broken() -> Result<Vec<BrokenInstall>, String> {
    Ok(Vec::new())
}

fn spawn_ok(log: &SpawnLog) -> impl Fn(&str, &[(String, String)]) -> Result<(), SpawnError> + '_ {
    move |program, env| {
        log.borrow_mut().push((program.to_string(), env.to_vec()));
        Ok(())
    }
}

fn spawn_missing(
    log: &SpawnLog,
) -> impl Fn(&str, &[(String, String)]) -> Result<(), SpawnError> + '_ {
    move |program, env| {
        log.borrow_mut().push((program.to_string(), env.to_vec()));
        Err(SpawnError::NotFound)
    }
}

#[test]
fn default_paths_manual_roots_and_manual_so_lookup() {
    let tmp = TempDir::new("lsp-paths");
    let home = tmp.path();
    let sls = default_slssteam_paths(home);
    assert_eq!(
        sls,
        vec![
            home.join(".local/share/SLSsteam/SLSsteam.so"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/SLSsteam/SLSsteam.so"),
        ]
    );
    let lib = default_library_inject_paths(home);
    assert_eq!(
        lib,
        vec![
            home.join(".local/share/SLSsteam/library-inject.so"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/SLSsteam/library-inject.so"),
        ]
    );
    let custom = tmp.path().join("custom");
    assert_eq!(
        manual_steam_roots(home, Some(&custom)),
        vec![
            custom.clone(),
            home.join(".steam/steam"),
            home.join(".local/share/Steam"),
            home.join(".var/app/com.valvesoftware.Steam/.steam/steam"),
        ]
    );
    // Duplicate steam_path equal to a default root is de-duplicated.
    let duplicate = home.join(".steam/steam");
    let roots = manual_steam_roots(home, Some(&duplicate));
    assert_eq!(roots.len(), 3);
    assert_eq!(roots[0], duplicate);
    // Manual lookup finds the file in the steam_path folder first.
    fs::create_dir_all(custom.clone()).unwrap();
    fs::write(custom.join("SLSteam.so"), b"so").unwrap();
    assert_eq!(
        find_manual_steam_so("SLSteam.so", home, Some(&custom)),
        Some(custom.join("SLSteam.so"))
    );
    assert_eq!(find_manual_steam_so("library-inject.so", home, None), None);
    fs::create_dir_all(home.join(".local/share/Steam")).unwrap();
    fs::write(home.join(".local/share/Steam/library-inject.so"), b"so").unwrap();
    assert_eq!(
        find_manual_steam_so("library-inject.so", home, None),
        Some(home.join(".local/share/Steam/library-inject.so"))
    );
}

#[test]
fn parse_proc_maps_caches_existing_paths() {
    let tmp = TempDir::new("lsp-maps");
    let sls = tmp.path().join("SLSsteam.so");
    let lib = tmp.path().join("library-inject.so");
    let lib_alt = tmp.path().join("libSLS-library-inject.so");
    fs::write(&sls, b"so").unwrap();
    fs::write(&lib, b"so").unwrap();
    fs::write(&lib_alt, b"so").unwrap();
    let missing = tmp.path().join("missing.so");
    let text = format!(
        "7f00-7f10 r-xp 00000000 08:01 1 {sls}\n7f20-7f30 r-xp 00000000 08:01 2 {lib}\nshort line\n7f40-7f50 r-xp 00000000 08:01 3 {missing}\n7f60-7f70 r-xp 00000000 08:01 4 {lib_alt}\n",
        sls = sls.display(),
        lib = lib.display(),
        missing = missing.display(),
        lib_alt = lib_alt.display(),
    );
    let cached = parse_proc_maps(&text);
    assert_eq!(cached.slssteam_so, Some(sls.display().to_string()));
    // Later matching lines override earlier ones, and paths must exist.
    assert_eq!(
        cached.library_inject_so,
        Some(lib_alt.display().to_string())
    );
    let no_match = parse_proc_maps(&format!("1-2 r-xp 0 0 1 {}\n", missing.display()));
    assert_eq!(no_match.slssteam_so, None);
    assert_eq!(no_match.library_inject_so, None);
}

#[test]
fn kill_steam_reports_states_and_caches_maps_paths() {
    let tmp = TempDir::new("lsp-kill");
    let sls = tmp.path().join("SLSsteam.so");
    fs::write(&sls, b"so").unwrap();
    let maps = format!("7f00-7f10 r-xp 0 08:01 1 {}\n", sls.display());
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());

    // Non-Linux is rejected immediately.
    let ctx = KillContext {
        is_linux: false,
        find_steam_pid: &|| Some(42),
        read_maps: &|_| Ok(String::new()),
        kill: &|_| Ok(()),
        print_fn: &print_fn,
        log: &log,
    };
    let result = sff_core::linux_steam_process::kill_steam(&ctx);
    assert!(!result.killed);
    assert_eq!(
        prints.borrow()[0],
        "kill_steam() is only supported on Linux."
    );

    // No process found.
    let ctx = KillContext {
        is_linux: true,
        find_steam_pid: &|| None,
        read_maps: &|_| Ok(String::new()),
        kill: &|_| Ok(()),
        print_fn: &print_fn,
        log: &log,
    };
    let result = sff_core::linux_steam_process::kill_steam(&ctx);
    assert!(!result.killed);
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Steam process not found (may already be stopped).")
    );

    // Success caches both paths and reports the PID.
    let maps_text = maps.clone();
    let ctx = KillContext {
        is_linux: true,
        find_steam_pid: &|| Some(42),
        read_maps: &|pid| {
            assert_eq!(pid, 42);
            Ok(maps_text.clone())
        },
        kill: &|pid| {
            assert_eq!(pid, 42);
            Ok(())
        },
        print_fn: &print_fn,
        log: &log,
    };
    let result = sff_core::linux_steam_process::kill_steam(&ctx);
    assert!(result.killed);
    assert_eq!(result.slssteam_so, Some(sls.display().to_string()));
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Steam process killed (PID 42).")
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.starts_with("Cached SLSsteam.so path from maps:"))
    );

    // Permission error reading maps is logged, then kill still succeeds.
    let ctx = KillContext {
        is_linux: true,
        find_steam_pid: &|| Some(7),
        read_maps: &|_| Err(MapReadError::PermissionDenied),
        kill: &|_| Ok(()),
        print_fn: &print_fn,
        log: &log,
    };
    let result = sff_core::linux_steam_process::kill_steam(&ctx);
    assert!(result.killed);
    assert_eq!(result.slssteam_so, None);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.starts_with("Permission denied reading /proc/7/maps"))
    );

    // Kill failure reports and returns false.
    let ctx = KillContext {
        is_linux: true,
        find_steam_pid: &|| Some(8),
        read_maps: &|_| Err(MapReadError::Other("gone".to_string())),
        kill: &|_| Err("denied".to_string()),
        print_fn: &print_fn,
        log: &log,
    };
    let result = sff_core::linux_steam_process::kill_steam(&ctx);
    assert!(!result.killed);
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Failed to kill Steam: denied")
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == "Could not read /proc/8/maps: gone")
    );
}

#[test]
fn start_with_slssteam_cleans_env_and_sets_ld_audit() {
    let tmp = TempDir::new("lsp-sls");
    let sls = tmp.path().join("SLSsteam.so");
    let lib = tmp.path().join("library-inject.so");
    fs::write(&sls, b"so").unwrap();
    fs::write(&lib, b"so").unwrap();
    let env = vec![
        ("LD_PRELOAD".to_string(), "old".to_string()),
        ("LD_LIBRARY_PATH".to_string(), "libs".to_string()),
        ("PYTHONHOME".to_string(), "py".to_string()),
        ("STEAM_COMPAT".to_string(), "keep".to_string()),
    ];
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let spawns: SpawnLog = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let spawn = spawn_ok(&spawns);
    let ctx = SlsLaunchContext {
        is_linux: true,
        env: &env,
        spawn: &spawn,
        print_fn: &print_fn,
        log: &log,
    };
    let status =
        start_steam_with_slssteam(&sls.display().to_string(), &lib.display().to_string(), &ctx);
    assert_eq!(status, StartStatus::Success);
    assert_eq!(status.as_str(), "SUCCESS");
    let recorded = spawns.borrow();
    assert_eq!(recorded[0].0, "steam");
    let sent = &recorded[0].1;
    assert!(!sent.iter().any(|(k, _)| k == "LD_PRELOAD"));
    assert!(!sent.iter().any(|(k, _)| k == "LD_LIBRARY_PATH"));
    assert!(!sent.iter().any(|(k, _)| k == "PYTHONHOME"));
    assert!(sent.iter().any(|(k, v)| k == "STEAM_COMPAT" && v == "keep"));
    let expected_audit = format!("{}:{}", lib.display(), sls.display());
    assert!(
        sent.iter()
            .any(|(k, v)| k == "LD_AUDIT" && *v == expected_audit)
    );
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Steam started with SLSteam injection.")
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line == &format!("Starting Steam with LD_AUDIT={expected_audit}"))
    );
    drop(recorded);

    // Non-Linux fails before checking paths.
    let ctx_non_linux = SlsLaunchContext {
        is_linux: false,
        env: &env,
        spawn: &spawn,
        print_fn: &print_fn,
        log: &log,
    };
    assert_eq!(
        start_steam_with_slssteam("missing", "missing", &ctx_non_linux),
        StartStatus::Failed
    );

    // Missing .so returns NEEDS_USER_PATH with message.
    assert_eq!(
        start_steam_with_slssteam(
            &tmp.path().join("none.so").display().to_string(),
            &lib.display().to_string(),
            &ctx
        ),
        StartStatus::NeedsUserPath
    );
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line.starts_with("SLSteam.so not found:"))
    );

    // Missing steam binary.
    let spawn_nf = spawn_missing(&spawns);
    let ctx_nf = SlsLaunchContext {
        is_linux: true,
        env: &env,
        spawn: &spawn_nf,
        print_fn: &print_fn,
        log: &log,
    };
    assert_eq!(
        start_steam_with_slssteam(
            &sls.display().to_string(),
            &lib.display().to_string(),
            &ctx_nf
        ),
        StartStatus::Failed
    );
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "steam command not found in PATH.")
    );

    // Generic spawn error.
    let fail_spawn = |_: &str, _: &[(String, String)]| Err(SpawnError::Other("boom".to_string()));
    let ctx_fail = SlsLaunchContext {
        is_linux: true,
        env: &env,
        spawn: &fail_spawn,
        print_fn: &print_fn,
        log: &log,
    };
    assert_eq!(
        start_steam_with_slssteam(
            &sls.display().to_string(),
            &lib.display().to_string(),
            &ctx_fail
        ),
        StartStatus::Failed
    );
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Failed to start Steam with SLSteam: boom")
    );
    let _ = SYSTEM_TOOL_ENV_KEYS;
}

#[test]
fn start_steam_resolves_paths_and_falls_back_to_plain_launch() {
    let tmp = TempDir::new("lsp-start");
    let home = tmp.path();
    let steam_path = home.join("manual");
    fs::create_dir_all(&steam_path).unwrap();
    // Default SLSteam path present; library-inject only in manual folder.
    let default_sls = default_slssteam_paths(home)[0].clone();
    fs::create_dir_all(default_sls.parent().unwrap()).unwrap();
    fs::write(&default_sls, b"so").unwrap();
    let manual_lib = steam_path.join("library-inject.so");
    fs::write(&manual_lib, b"so").unwrap();
    let env: Vec<(String, String)> = vec![
        ("LD_PRELOAD".to_string(), "x".to_string()),
        ("PATH".to_string(), "/bin".to_string()),
    ];
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let spawns: SpawnLog = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let spawn = spawn_ok(&spawns);
    let ctx = StartContext {
        is_linux: true,
        home,
        steam_path: Some(&steam_path),
        cached_slssteam: None,
        cached_library_inject: None,
        scan_broken: &no_broken,
        env: &env,
        spawn: &spawn,
        print_fn: &print_fn,
        log: &log,
    };
    assert_eq!(start_steam(&ctx), StartStatus::Success);
    let recorded = spawns.borrow();
    assert_eq!(recorded.len(), 1);
    let env_sent = &recorded[0].1;
    assert!(!env_sent.iter().any(|(k, _)| k == "LD_PRELOAD"));
    assert!(
        env_sent
            .iter()
            .any(|(k, v)| k == "LD_AUDIT" && v.contains("library-inject.so"))
    );
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.starts_with("Found SLSteam.so at default path:"))
    );

    // Missing library-inject -> plain steam launch with warning.
    let home2 = tmp.path().join("home2");
    fs::create_dir_all(&home2).unwrap();
    let prints2: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let logs2: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let spawns2: SpawnLog = RefCell::new(Vec::new());
    let print2 = |line: &str| prints2.borrow_mut().push(line.to_string());
    let log2 = |line: &str| logs2.borrow_mut().push(line.to_string());
    let spawn2 = spawn_ok(&spawns2);
    let ctx2 = StartContext {
        is_linux: true,
        home: &home2,
        steam_path: None,
        cached_slssteam: None,
        cached_library_inject: None,
        scan_broken: &no_broken,
        env: &env,
        spawn: &spawn2,
        print_fn: &print2,
        log: &log2,
    };
    assert_eq!(start_steam(&ctx2), StartStatus::Success);
    assert!(
        prints2
            .borrow()
            .iter()
            .any(|line| line == "SLSteam libraries not found: SLSteam.so, library-inject.so")
    );
    assert!(
        prints2
            .borrow()
            .iter()
            .any(|line| line == "Starting Steam without SLSteam injection.")
    );
    assert!(
        prints2
            .borrow()
            .iter()
            .any(|line| line == "Steam started (without SLSteam).")
    );
    let env_plain = &spawns2.borrow()[0].1;
    assert!(!env_plain.iter().any(|(k, _)| k == "LD_AUDIT"));

    // Broken install warnings are printed and scan failures logged.
    let broken: RefCell<Vec<BrokenInstall>> = RefCell::new(vec![BrokenInstall {
        appid: "730".to_string(),
        problems: vec!["missing manifest".to_string(), "bad acf".to_string()],
    }]);
    let scan_ok = || Ok(broken.borrow().clone());
    let prints3: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let logs3: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let spawns3: SpawnLog = RefCell::new(Vec::new());
    let print3 = |line: &str| prints3.borrow_mut().push(line.to_string());
    let log3 = |line: &str| logs3.borrow_mut().push(line.to_string());
    let spawn3 = spawn_ok(&spawns3);
    let ctx3 = StartContext {
        is_linux: true,
        home: &home2,
        steam_path: None,
        cached_slssteam: None,
        cached_library_inject: None,
        scan_broken: &scan_ok,
        env: &env,
        spawn: &spawn3,
        print_fn: &print3,
        log: &log3,
    };
    assert_eq!(start_steam(&ctx3), StartStatus::Success);
    assert!(prints3.borrow().iter().any(|line| line
        == "App 730 would be wiped by a Steam Update (missing manifest; bad acf). Re-download it through SteaMidra and do not press Update in Steam."));
    assert!(
        logs3
            .borrow()
            .iter()
            .any(|line| line == "start_steam: 1 install(s) would not survive a Steam Update")
    );

    let scan_fail = || Err("disk".to_string());
    let logs4: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log4 = |line: &str| logs4.borrow_mut().push(line.to_string());
    let ctx4 = StartContext {
        is_linux: true,
        home: &home2,
        steam_path: None,
        cached_slssteam: None,
        cached_library_inject: None,
        scan_broken: &scan_fail,
        env: &env,
        spawn: &spawn3,
        print_fn: &print3,
        log: &log4,
    };
    assert_eq!(start_steam(&ctx4), StartStatus::Success);
    assert!(
        logs4
            .borrow()
            .iter()
            .any(|line| line == "start_steam: broken-install scan failed: disk")
    );

    // Plain launch spawn failures.
    let spawn_nf = spawn_missing(&spawns3);
    let ctx5 = StartContext {
        is_linux: true,
        home: &home2,
        steam_path: None,
        cached_slssteam: None,
        cached_library_inject: None,
        scan_broken: &no_broken,
        env: &env,
        spawn: &spawn_nf,
        print_fn: &print3,
        log: &log4,
    };
    assert_eq!(start_steam(&ctx5), StartStatus::Failed);
    assert!(
        prints3
            .borrow()
            .iter()
            .any(|line| line == "steam command not found in PATH.")
    );
    let fail_spawn = |_: &str, _: &[(String, String)]| Err(SpawnError::Other("nope".to_string()));
    let ctx6 = StartContext {
        is_linux: true,
        home: &home2,
        steam_path: None,
        cached_slssteam: None,
        cached_library_inject: None,
        scan_broken: &no_broken,
        env: &env,
        spawn: &fail_spawn,
        print_fn: &print3,
        log: &log4,
    };
    assert_eq!(start_steam(&ctx6), StartStatus::Failed);
    assert!(
        prints3
            .borrow()
            .iter()
            .any(|line| line == "Failed to start Steam: nope")
    );

    // Non-Linux rejected.
    let ctx7 = StartContext {
        is_linux: false,
        home: &home2,
        steam_path: None,
        cached_slssteam: None,
        cached_library_inject: None,
        scan_broken: &no_broken,
        env: &env,
        spawn: &spawn,
        print_fn: &print3,
        log: &log4,
    };
    assert_eq!(start_steam(&ctx7), StartStatus::Failed);
    assert!(
        prints3
            .borrow()
            .iter()
            .any(|line| line == "start_steam() is only supported on Linux.")
    );
    // Clean env helper drops only the system-tool variables.
    let cleaned = clean_env_pairs(&env);
    assert_eq!(cleaned, vec![("PATH".to_string(), "/bin".to_string())]);
    let _ = (PathBuf::new(), no_broken());
}
