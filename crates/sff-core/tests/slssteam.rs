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

//! Tests for SLSsteam install/patch helpers (`sff/linux/slssteam.py`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::path::Path;

use common::{FakeHttp, TempDir};
use sff_core::dotnet_utils::ScriptRun;
use sff_core::slssteam::{
    HEADCRAB_PATCH_URL, HEADCRAB_RESET_URL, HEADCRAB_URL, HashFixContext, HeadcrabContext,
    JupiterContext, SLSTEAM_UPDATE_URL, UpdateInfo, UpdateNotifyContext,
    bashrc_has_broken_prompt_guard, check_and_notify_update_with, check_update_available,
    clean_system_tool_env, cr_filter, create_steam_cfg, detect_steam_type, fix_hash_mismatch_with,
    flatpak_steam_dir, get_installed_version, get_slssteam_config_dir, get_slssteam_install_dir,
    is_installed, is_steamos, migrate_existing_games, patch_slssteam_config, patch_steam_jupiter,
    patch_steam_sh, steam_is_running_with, version_file,
};

fn read(path: &std::path::Path) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn paths_detection_install_state_and_versions() {
    let tmp = TempDir::new("sls-paths");
    let home = tmp.path();
    assert_eq!(detect_steam_type(home), "native");
    let flatpak_root = home
        .join(".var")
        .join("app")
        .join("com.valvesoftware.Steam");
    fs::create_dir_all(flatpak_root.join(".steam").join("steam")).unwrap();
    assert_eq!(detect_steam_type(home), "flatpak");
    assert_eq!(
        get_slssteam_install_dir(home, "native"),
        home.join(".local/share/SLSsteam")
    );
    assert_eq!(
        get_slssteam_install_dir(home, "flatpak"),
        flatpak_root.join(".local").join("share").join("SLSsteam")
    );
    assert_eq!(
        get_slssteam_config_dir(home, "native"),
        home.join(".config/SLSsteam")
    );
    assert_eq!(
        get_slssteam_config_dir(home, "flatpak"),
        flatpak_root.join(".config").join("SLSsteam")
    );
    assert_eq!(
        version_file(home),
        home.join(".local")
            .join("share")
            .join("SteaMidra")
            .join("SLSsteam")
            .join("VERSION")
    );

    assert!(!is_installed(false, home));
    assert!(!is_installed(true, home));
    fs::create_dir_all(get_slssteam_install_dir(home, "flatpak")).unwrap();
    fs::write(
        get_slssteam_install_dir(home, "flatpak").join("SLSsteam.so"),
        b"so",
    )
    .unwrap();
    assert!(is_installed(true, home));
    assert_eq!(get_installed_version(home).as_deref(), Some("unknown"));
    let vfile = version_file(home);
    fs::create_dir_all(vfile.parent().unwrap()).unwrap();
    fs::write(&vfile, "  v1.2.3 \n").unwrap();
    assert_eq!(get_installed_version(home).as_deref(), Some("v1.2.3"));
    fs::write(&vfile, "   \n").unwrap();
    assert_eq!(get_installed_version(home).as_deref(), Some("unknown"));

    // Version file alone is enough on a fresh home.
    let home2 = tmp.path().join("home2");
    let vfile2 = version_file(&home2);
    fs::create_dir_all(vfile2.parent().unwrap()).unwrap();
    fs::write(&vfile2, "v2").unwrap();
    assert_eq!(get_installed_version(&home2).as_deref(), Some("v2"));
    assert_eq!(get_installed_version(&tmp.path().join("empty")), None);

    assert!(!steam_is_running_with(false, &|| true));
    assert!(steam_is_running_with(true, &|| true));
    assert!(!steam_is_running_with(true, &|| false));

    let env = vec![
        ("LD_AUDIT".to_string(), "x".to_string()),
        ("PYTHONHOME".to_string(), "y".to_string()),
        ("KEEP".to_string(), "1".to_string()),
    ];
    assert_eq!(
        clean_system_tool_env(&env),
        vec![("KEEP".to_string(), "1".to_string())]
    );
}

#[test]
fn patch_steam_sh_inserts_audit_line_and_dedupes() {
    let tmp = TempDir::new("sls-sh");
    let home = tmp.path();
    let steam_path = tmp.path().join("steam");
    fs::create_dir_all(&steam_path).unwrap();
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    assert!(!patch_steam_sh(&steam_path, home, &print_fn));
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line.starts_with("steam.sh not found at"))
    );

    let lines: Vec<String> = (1..=12)
        .map(|i| format!("line{i}"))
        .chain(["export LD_AUDIT=/old".to_string()])
        .collect();
    fs::write(
        steam_path.join("steam.sh"),
        format!("{}\n", lines.join("\n")),
    )
    .unwrap();
    assert!(patch_steam_sh(&steam_path, home, &print_fn));
    let install_dir = get_slssteam_install_dir(home, "native");
    let ld_line = format!(
        "export LD_AUDIT={}/library-inject.so:{}/SLSsteam.so",
        install_dir.display(),
        install_dir.display()
    );
    let patched = read(&steam_path.join("steam.sh"));
    let out_lines: Vec<&str> = patched.lines().collect();
    assert_eq!(out_lines.len(), 13);
    assert!(!out_lines.contains(&"export LD_AUDIT=/old"));
    // Old LD_AUDIT line removed first (12 lines left), inserted at index 10.
    assert_eq!(out_lines[9], "line10");
    assert_eq!(out_lines[10], ld_line);
    assert_eq!(out_lines[11], "line11");
    assert_eq!(out_lines[12], "line12");
    assert_eq!(out_lines[0], "line1");
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Patched steam.sh with LD_AUDIT")
    );
}

#[test]
fn cr_filter_blocks_cloudredirect_without_breaking_scripts() {
    let lines: Vec<String> = [
        "#!/bin/bash\n",
        "cloudredirect=\"https://x\"\n",
        "cloudredirectdir=\"/tmp/cr\"\n",
        "FlatpakCloudRedirectDir=\"/tmp/f\"\n",
        "wget https://example/cloud_redirect.zip\n",
        "curl -L https://x/CloudRedirect\n",
        "flatpak install cloudredirect\n",
        "crinstall;\n",
        "CRConfigCheck\n",
        "wherecr_install\n",
        "echo keep\n",
        "  crinstall  \n",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    let out = cr_filter(&lines);
    assert_eq!(out[0], "#!/bin/bash\n");
    assert_eq!(out[1], "# [SteaMidra] CloudRedirect line removed\n");
    assert_eq!(out[2], "cloudredirectdir=\"/tmp/cr\"\n");
    assert_eq!(out[3], "FlatpakCloudRedirectDir=\"/tmp/f\"\n");
    assert_eq!(out[4], "# [SteaMidra] CloudRedirect download blocked\n");
    assert_eq!(out[5], "# [SteaMidra] CloudRedirect download blocked\n");
    assert_eq!(out[6], "# [SteaMidra] CloudRedirect flatpak blocked\n");
    assert_eq!(out[7], "# [SteaMidra] CloudRedirect call blocked\n");
    assert_eq!(out[8], "# [SteaMidra] CloudRedirect call blocked\n");
    assert_eq!(out[9], "# [SteaMidra] CloudRedirect call blocked\n");
    assert_eq!(out[10], "echo keep\n");
    assert_eq!(out[11], "# [SteaMidra] CloudRedirect call blocked\n");
}

#[test]
fn steam_cfg_and_config_patching() {
    let tmp = TempDir::new("sls-cfg");
    let steam_path = tmp.path().join("steam");
    fs::create_dir_all(&steam_path).unwrap();
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    assert!(create_steam_cfg(&steam_path, &print_fn));
    assert_eq!(
        read(&steam_path.join("steam.cfg")),
        "BootStrapperInhibitAll=enable\nBootStrapperForceSelfUpdate=disable\n"
    );
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line.starts_with("Created steam.cfg at"))
    );
    fs::write(steam_path.join("steam.cfg"), "custom\n").unwrap();
    assert!(create_steam_cfg(&steam_path, &print_fn));
    assert_eq!(read(&steam_path.join("steam.cfg")), "custom\n");

    let config_dir = tmp.path().join("config_dir");
    assert!(!patch_slssteam_config(&config_dir, &print_fn));
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(config_dir.join("config.yaml"), "SafeMode: yes\n").unwrap();
    fs::write(config_dir.join(".headcrabd"), "marker").unwrap();
    assert!(!patch_slssteam_config(&config_dir, &print_fn));

    let config_dir2 = tmp.path().join("config_dir2");
    fs::create_dir_all(&config_dir2).unwrap();
    fs::write(
        config_dir2.join("config.yaml"),
        "SafeMode: yes\nWarnHashMissmatch: yes\nNotifyInit: no\nNotifications: no\nDisableUpdates: no\nDisableCloud: no\nDisableFamilyShareLock: no\nFakeName: \"\"\n",
    )
    .unwrap();
    assert!(patch_slssteam_config(&config_dir2, &print_fn));
    let patched = read(&config_dir2.join("config.yaml"));
    for line in [
        "SafeMode: no",
        "WarnHashMissmatch: no",
        "NotifyInit: yes",
        "Notifications: yes",
        "DisableUpdates: yes",
        "DisableCloud: yes",
        "DisableFamilyShareLock: yes",
    ] {
        assert!(
            patched.contains(&format!("{line}\n")),
            "missing {line} in {patched}"
        );
    }
    assert!(patched.contains("FakeEmail: \"\"\n"));
    assert_eq!(
        read(&config_dir2.join(".headcrabd")),
        "patched by SteaMidra\n"
    );
    assert!(prints.borrow().iter().any(|line| line
        == "SLSsteam config.yaml patched (SafeMode, WarnHashMissmatch, Notifications, DisableUpdates, DisableCloud, DisableFamilyShareLock, missing fields filled)."));
    assert!(!patch_slssteam_config(&config_dir2, &print_fn));
}

#[test]
fn update_check_reports_versions_and_errors() {
    let tmp = TempDir::new("sls-upd");
    let home = tmp.path();
    let vfile = version_file(home);
    fs::create_dir_all(vfile.parent().unwrap()).unwrap();
    fs::write(&vfile, "v1.0.0").unwrap();
    let logs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let log = |line: &str| logs.borrow_mut().push(line.to_string());
    let http = FakeHttp::new().route(
        SLSTEAM_UPDATE_URL,
        200,
        serde_json::json!({"tag_name": "v1.2.3"}).to_string(),
    );
    let info = check_update_available(true, home, &http, &log);
    assert_eq!(
        info,
        UpdateInfo {
            installed: Some("v1.0.0".to_string()),
            latest: Some("v1.2.3".to_string()),
            update_available: true,
        }
    );
    assert_eq!(http.requests()[0].timeout_ms, Some(10_000));

    // Same version -> no update.
    let http_same = FakeHttp::new().route(
        SLSTEAM_UPDATE_URL,
        200,
        serde_json::json!({"tag_name": "v1.0.0"}).to_string(),
    );
    let info = check_update_available(true, home, &http_same, &log);
    assert!(!info.update_available);
    assert_eq!(info.latest.as_deref(), Some("v1.0.0"));

    // Unknown foreign install triggers update.
    let home_unknown = tmp.path().join("unknown");
    let install_dir = get_slssteam_install_dir(&home_unknown, "native");
    fs::create_dir_all(&install_dir).unwrap();
    fs::write(install_dir.join("SLSsteam.so"), b"so").unwrap();
    let info = check_update_available(true, &home_unknown, &http, &log);
    assert_eq!(info.installed.as_deref(), Some("unknown"));
    assert!(info.update_available);

    // No install -> latest known, no update.
    let home_none = tmp.path().join("none");
    let info = check_update_available(true, &home_none, &http, &log);
    assert_eq!(info.installed, None);
    assert_eq!(info.latest.as_deref(), Some("v1.2.3"));
    assert!(!info.update_available);

    // Non-Linux performs no request.
    let empty = FakeHttp::new();
    let info = check_update_available(false, home, &empty, &log);
    assert_eq!(empty.request_count(), 0);
    assert_eq!(
        info,
        UpdateInfo {
            installed: None,
            latest: None,
            update_available: false
        }
    );

    // HTTP error and transport error log warnings and leave latest None.
    let http_err = FakeHttp::new().route(SLSTEAM_UPDATE_URL, 500, "");
    let info = check_update_available(true, home, &http_err, &log);
    assert_eq!(info.latest, None);
    assert!(!info.update_available);
    assert!(
        logs.borrow()
            .iter()
            .any(|line| line.starts_with("Could not check for SLSsteam updates:"))
    );
    let http_down = FakeHttp::new();
    let info = check_update_available(true, home, &http_down, &log);
    assert_eq!(info.latest, None);
    assert!(
        logs.borrow()
            .iter()
            .filter(|line| line.starts_with("Could not check for SLSsteam updates:"))
            .count()
            >= 2
    );
}

#[test]
fn headcrab_setup_filters_script_runs_and_patches() {
    let tmp = TempDir::new("sls-hc");
    let home = tmp.path().join("home");
    let steam_path = tmp.path().join("steam");
    let temp_dir = tmp.path().join("tmp");
    fs::create_dir_all(&steam_path).unwrap();
    fs::create_dir_all(&temp_dir).unwrap();
    fs::write(steam_path.join("steam.sh"), "#!/bin/bash\nline1\nline2\n").unwrap();
    let config_dir = get_slssteam_config_dir(&home, "native");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.yaml"),
        "SafeMode: yes\nFakeName: \"\"\n",
    )
    .unwrap();
    let http = FakeHttp::new().route(
        HEADCRAB_URL,
        200,
        "#!/bin/bash\ncloudredirect=\"x\"\ncrinstall\nnormal line\n",
    );
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    let seen_script: RefCell<String> = RefCell::new(String::new());
    let zombies = RefCell::new(0usize);
    let run =
        |script_path: &std::path::Path, env: &[(String, String)]| -> Result<ScriptRun, String> {
            *seen_script.borrow_mut() = read(script_path);
            assert!(!env.iter().any(|(k, _)| k == "LD_LIBRARY_PATH"));
            Ok(ScriptRun {
                lines: vec!["install ok   ".to_string(), "".to_string()],
                returncode: 0,
            })
        };
    let cleanup = || {
        *zombies.borrow_mut() += 1;
    };
    let env = vec![
        ("LD_PRELOAD".to_string(), "x".to_string()),
        ("KEEP".to_string(), "1".to_string()),
    ];
    let ctx = HeadcrabContext {
        is_linux: true,
        home: &home,
        steam_path: &steam_path,
        temp_dir: &temp_dir,
        base_env: &env,
        http: &http,
        run_bash: &run,
        cleanup_zombies: &cleanup,
        print_fn: &print_fn,
    };
    assert!(sff_core::slssteam::setup_via_headcrab(&ctx));
    let script = seen_script.borrow().clone();
    assert!(!script.contains("cloudredirect=\"x\""));
    assert!(script.contains("# [SteaMidra] CloudRedirect line removed"));
    assert!(script.contains("# [SteaMidra] CloudRedirect call blocked"));
    assert!(script.contains("normal line"));
    assert!(!temp_dir.join("headcrab_install.sh").exists());
    assert_eq!(*zombies.borrow(), 1);
    assert_eq!(http.requests()[0].timeout_ms, Some(60_000));
    assert!(read(&steam_path.join("steam.cfg")).starts_with("BootStrapperInhibitAll=enable\n"));
    assert!(read(&steam_path.join("steam.sh")).contains("export LD_AUDIT="));
    assert_eq!(
        read(&config_dir.join(".headcrabd")),
        "patched by SteaMidra\n"
    );
    assert!(prints.borrow().iter().any(|line| line
        == "
[headcrab] SLSsteam installation completed."));
    assert!(prints.borrow().iter().any(|line| line == "install ok"));

    // Download failure.
    let http_404 = FakeHttp::new().route(HEADCRAB_URL, 404, "");
    let prints2: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print2 = |line: &str| prints2.borrow_mut().push(line.to_string());
    let never_run = |_: &std::path::Path, _: &[(String, String)]| -> Result<ScriptRun, String> {
        Err("should not run".to_string())
    };
    let ctx2 = HeadcrabContext {
        is_linux: true,
        home: &home,
        steam_path: &steam_path,
        temp_dir: &temp_dir,
        base_env: &env,
        http: &http_404,
        run_bash: &never_run,
        cleanup_zombies: &cleanup,
        print_fn: &print2,
    };
    assert!(!sff_core::slssteam::setup_via_headcrab(&ctx2));
    assert!(
        prints2
            .borrow()
            .iter()
            .any(|line| line.starts_with("headcrab download failed:"))
    );

    // Non-zero installer exit and run error.
    let http_ok = FakeHttp::new().route(HEADCRAB_URL, 200, "script\n");
    let run_fail = |_: &std::path::Path, _: &[(String, String)]| -> Result<ScriptRun, String> {
        Ok(ScriptRun {
            lines: vec![],
            returncode: 2,
        })
    };
    let prints3: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print3 = |line: &str| prints3.borrow_mut().push(line.to_string());
    let ctx3 = HeadcrabContext {
        is_linux: true,
        home: &home,
        steam_path: &steam_path,
        temp_dir: &temp_dir,
        base_env: &env,
        http: &http_ok,
        run_bash: &run_fail,
        cleanup_zombies: &cleanup,
        print_fn: &print3,
    };
    assert!(!sff_core::slssteam::setup_via_headcrab(&ctx3));
    assert!(
        prints3
            .borrow()
            .iter()
            .any(|line| line == "\n[headcrab] Installer exited with code 2")
    );
    assert!(!temp_dir.join("headcrab_install.sh").exists());
    let run_err = |_: &std::path::Path, _: &[(String, String)]| -> Result<ScriptRun, String> {
        Err("bash missing".to_string())
    };
    let prints4: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print4 = |line: &str| prints4.borrow_mut().push(line.to_string());
    let ctx4 = HeadcrabContext {
        is_linux: true,
        home: &home,
        steam_path: &steam_path,
        temp_dir: &temp_dir,
        base_env: &env,
        http: &http_ok,
        run_bash: &run_err,
        cleanup_zombies: &cleanup,
        print_fn: &print4,
    };
    assert!(!sff_core::slssteam::setup_via_headcrab(&ctx4));
    assert!(
        prints4
            .borrow()
            .iter()
            .any(|line| line == "headcrab failed: bash missing")
    );
    // Non-Linux does nothing.
    let empty = FakeHttp::new();
    let ctx_non = HeadcrabContext {
        is_linux: false,
        home: &home,
        steam_path: &steam_path,
        temp_dir: &temp_dir,
        base_env: &env,
        http: &empty,
        run_bash: &never_run,
        cleanup_zombies: &cleanup,
        print_fn: &print4,
    };
    assert!(!sff_core::slssteam::setup_via_headcrab(&ctx_non));
    assert_eq!(empty.request_count(), 0);
}

#[test]
fn migrate_existing_games_scans_lua_and_acf_once() {
    let tmp = TempDir::new("sls-mig");
    let home = tmp.path().join("home");
    let config_dir = get_slssteam_config_dir(&home, "native");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.yaml"),
        "AdditionalApps:\nFakeName: \"\"\n",
    )
    .unwrap();
    let steam_path = home.join(".steam").join("steam");
    let stplug = steam_path.join("config").join("stplug-in");
    fs::create_dir_all(&stplug).unwrap();
    for name in ["730.lua", "570.lua", "0.lua", "abc.lua"] {
        fs::write(stplug.join(name), "-- x").unwrap();
    }
    let library = tmp.path().join("library");
    let steamapps = steam_path.join("steamapps");
    let lib_steamapps = library.join("steamapps");
    fs::create_dir_all(&steamapps).unwrap();
    fs::create_dir_all(&lib_steamapps).unwrap();
    fs::write(
        steamapps.join("appmanifest_100.acf"),
        "\"AppState\"\n{\n}\n",
    )
    .unwrap();
    fs::write(
        lib_steamapps.join("appmanifest_730.acf"),
        "\"AppState\"\n{\n}\n",
    )
    .unwrap();
    fs::write(
        lib_steamapps.join("appmanifest_0.acf"),
        "\"AppState\"\n{\n}\n",
    )
    .unwrap();
    fs::create_dir_all(steam_path.join("config")).unwrap();
    let libraries = format!(
        "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
        steam_path.to_string_lossy().replace('\\', "/"),
        library.to_string_lossy().replace('\\', "/"),
    );
    fs::write(
        steam_path.join("config").join("libraryfolders.vdf"),
        libraries,
    )
    .unwrap();
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    assert_eq!(migrate_existing_games(true, &home, &print_fn), 3);
    let config = read(&config_dir.join("config.yaml"));
    assert!(config.contains("  - 100   # migrated from existing install\n"));
    assert!(config.contains("  - 570   # migrated from existing install\n"));
    assert!(config.contains("  - 730   # migrated from existing install\n"));
    assert_eq!(read(&config_dir.join(".sm_migrated")), "ok\n");
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "[migrate] Added 3 existing game(s) to SLSsteam config.")
    );
    // Second run and non-Linux do nothing.
    assert_eq!(migrate_existing_games(true, &home, &print_fn), 0);
    assert_eq!(migrate_existing_games(false, &home, &print_fn), 0);

    // No games found still writes marker and returns 0.
    let home2 = tmp.path().join("home2");
    let config_dir2 = get_slssteam_config_dir(&home2, "native");
    fs::create_dir_all(&config_dir2).unwrap();
    fs::write(config_dir2.join("config.yaml"), "FakeName: \"\"\n").unwrap();
    assert_eq!(migrate_existing_games(true, &home2, &print_fn), 0);
    assert_eq!(read(&config_dir2.join(".sm_migrated")), "ok\n");
}

#[test]
fn steamos_and_jupiter_patch_helpers() {
    let tmp = TempDir::new("sls-jup");
    let jupiter = tmp.path().join("steam-jupiter");
    let os_release = tmp.path().join("os-release");
    fs::write(&jupiter, "#!/bin/bash\n").unwrap();
    fs::write(&os_release, "NAME=SteamOS\n").unwrap();
    assert!(is_steamos(true, &jupiter, &os_release));
    assert!(!is_steamos(false, &jupiter, &os_release));
    assert!(!is_steamos(true, &tmp.path().join("missing"), &os_release));
    fs::write(&os_release, "NAME=Arch\n").unwrap();
    assert!(!is_steamos(true, &jupiter, &os_release));
    assert!(!is_steamos(true, &jupiter, &tmp.path().join("missing")));

    let bashrc = tmp.path().join(".bashrc");
    assert!(!bashrc_has_broken_prompt_guard(&bashrc));
    fs::write(&bashrc, "echo hi\n  [[ $- != *i* ]] && return  \n").unwrap();
    assert!(bashrc_has_broken_prompt_guard(&bashrc));
    fs::write(&bashrc, "# [[ $- != *i* ]] && return\n").unwrap();
    assert!(!bashrc_has_broken_prompt_guard(&bashrc));

    let home = tmp.path().join("home");
    let temp_dir = tmp.path().join("tmp");
    fs::create_dir_all(&temp_dir).unwrap();
    let script = tmp.path().join("steam-jupiter");
    fs::write(
        &script,
        "#!/bin/bash\necho before\nexec /usr/bin/steam \"$@\"\n",
    )
    .unwrap();
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    let sudo_calls: RefCell<Vec<Vec<String>>> = RefCell::new(Vec::new());
    let run_sudo = |args: &[String]| -> Result<(), String> {
        sudo_calls.borrow_mut().push(args.to_vec());
        // Simulate cp invocations.
        if args.first().map(String::as_str) == Some("cp") && args.len() == 3 {
            let source = std::path::Path::new(&args[1]);
            let dest = std::path::Path::new(&args[2]);
            if source.exists() {
                fs::copy(source, dest).unwrap();
            }
        }
        Ok(())
    };
    let ctx = JupiterContext {
        is_linux: true,
        home: &home,
        jupiter_path: &script,
        temp_dir: &temp_dir,
        run_sudo: &run_sudo,
        print_fn: &print_fn,
    };
    assert!(patch_steam_jupiter(&ctx));
    let installed_dir = get_slssteam_install_dir(&home, "native");
    let ld_line = format!(
        "export LD_AUDIT={}/library-inject.so:{}/SLSsteam.so",
        installed_dir.display(),
        installed_dir.display()
    );
    let patched = read(&script);
    assert!(patched.contains(&format!("echo before\n{ld_line}\nexec /usr/bin/steam")));
    assert!(read(&tmp.path().join("steam-jupiter.bak")).contains("echo before"));
    assert_eq!(sudo_calls.borrow().len(), 3);
    assert_eq!(
        sudo_calls.borrow()[0],
        vec![
            "cp".to_string(),
            script.display().to_string(),
            tmp.path().join("steam-jupiter.bak").display().to_string(),
        ]
    );
    assert_eq!(sudo_calls.borrow()[1][0], "cp");
    assert_eq!(sudo_calls.borrow()[2][0], "chmod");
    assert_eq!(sudo_calls.borrow()[2][1], "755");
    assert!(!temp_dir.join("steam-jupiter.patched").exists());
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Gaming Mode patched. Reboot into Gaming Mode to test.")
    );
    // Already patched -> true without sudo calls.
    let calls_before = sudo_calls.borrow().len();
    assert!(patch_steam_jupiter(&ctx));
    assert_eq!(sudo_calls.borrow().len(), calls_before);
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "Gaming Mode already patched. Nothing to do.")
    );

    // Missing exec line refuses to patch.
    let script2 = tmp.path().join("steam-jupiter2");
    fs::write(&script2, "#!/bin/bash\necho no exec\n").unwrap();
    let prints2: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print2 = |line: &str| prints2.borrow_mut().push(line.to_string());
    let ctx2 = JupiterContext {
        is_linux: true,
        home: &home,
        jupiter_path: &script2,
        temp_dir: &temp_dir,
        run_sudo: &run_sudo,
        print_fn: &print2,
    };
    assert!(!patch_steam_jupiter(&ctx2));
    assert!(
        prints2
            .borrow()
            .iter()
            .any(|line| line == "No exec line found in steam-jupiter; refusing to patch.")
    );
    // Missing file and non-Linux.
    let ctx_missing = JupiterContext {
        is_linux: true,
        home: &home,
        jupiter_path: &tmp.path().join("none"),
        temp_dir: &temp_dir,
        run_sudo: &run_sudo,
        print_fn: &print2,
    };
    assert!(!patch_steam_jupiter(&ctx_missing));
    assert!(
        prints2
            .borrow()
            .iter()
            .any(|line| line == "steam-jupiter not found. Not a Steam Deck?")
    );
    let ctx_non = JupiterContext {
        is_linux: false,
        home: &home,
        jupiter_path: &script,
        temp_dir: &temp_dir,
        run_sudo: &run_sudo,
        print_fn: &print2,
    };
    assert!(!patch_steam_jupiter(&ctx_non));
    // Sudo failure message.
    let script3 = tmp.path().join("steam-jupiter3");
    fs::write(&script3, "#!/bin/bash\nexec /usr/bin/steam\n").unwrap();
    let fail_sudo = |_: &[String]| -> Result<(), String> { Err("exit status 1".to_string()) };
    let prints3: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print3 = |line: &str| prints3.borrow_mut().push(line.to_string());
    let ctx3 = JupiterContext {
        is_linux: true,
        home: &home,
        jupiter_path: &script3,
        temp_dir: &temp_dir,
        run_sudo: &fail_sudo,
        print_fn: &print3,
    };
    assert!(!patch_steam_jupiter(&ctx3));
    assert!(prints3.borrow().iter().any(|line| line
        == "sudo write failed (exit status 1). In Konsole: sudo steamos-readonly disable"));
}

type UrlCall = (String, Vec<(String, String)>);

#[test]
fn hash_fix_runs_reset_start_patch_and_repairs_files() {
    let tmp = TempDir::new("sls-hashfix");
    let home = tmp.path().join("home");
    let steam_path = tmp.path().join("steam");
    fs::create_dir_all(&steam_path).unwrap();
    fs::write(steam_path.join("steam.sh"), "#!/bin/bash\nline1\nline2\n").unwrap();
    let config_dir = get_slssteam_config_dir(&home, "native");
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.yaml"),
        "SafeMode: yes\nWarnHashMissmatch: yes\nNotifyInit: no\nNotifications: no\nDisableUpdates: no\nDisableCloud: no\nDisableFamilyShareLock: no\nFakeName: \"\"\n",
    )
    .unwrap();
    let calls: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let sleeps: RefCell<Vec<u64>> = RefCell::new(Vec::new());
    let run_urls: RefCell<Vec<UrlCall>> = RefCell::new(Vec::new());
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let kill_count = RefCell::new(0usize);
    let cleanup_count = RefCell::new(0usize);
    let env = vec![
        ("LD_LIBRARY_PATH".to_string(), "bad".to_string()),
        ("LD_PRELOAD".to_string(), "bad".to_string()),
        ("KEEP".to_string(), "1".to_string()),
    ];
    let kill_steam = || {
        calls.borrow_mut().push("kill".to_string());
        let mut count = kill_count.borrow_mut();
        *count += 1;
        if *count == 1 {
            Err("boom".to_string())
        } else {
            Ok(())
        }
    };
    let start_steam = || {
        calls.borrow_mut().push("start".to_string());
        Ok(())
    };
    let run_url = |url: &str, envs: &[(String, String)]| {
        calls.borrow_mut().push(format!("run:{url}"));
        run_urls.borrow_mut().push((url.to_string(), envs.to_vec()));
        Ok(ScriptRun {
            lines: vec![format!("out:{url}\n"), "   \n".to_string()],
            returncode: 0,
        })
    };
    let sleep = |secs: u64| sleeps.borrow_mut().push(secs);
    let cleanup = || *cleanup_count.borrow_mut() += 1;
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    let ctx = HashFixContext {
        is_linux: true,
        home: &home,
        steam_path: &steam_path,
        base_env: &env,
        kill_steam: &kill_steam,
        start_steam: &start_steam,
        run_url: &run_url,
        sleep_seconds: &sleep,
        cleanup_zombies: &cleanup,
        print_fn: &print_fn,
    };
    assert!(fix_hash_mismatch_with(&ctx));
    assert_eq!(
        *calls.borrow(),
        vec![
            "kill".to_string(),
            format!("run:{HEADCRAB_RESET_URL}"),
            "start".to_string(),
            "kill".to_string(),
            format!("run:{HEADCRAB_PATCH_URL}"),
        ]
    );
    assert_eq!(*sleeps.borrow(), vec![30]);
    assert_eq!(*kill_count.borrow(), 2);
    assert_eq!(*cleanup_count.borrow(), 1);
    let urls = run_urls.borrow();
    assert_eq!(urls.len(), 2);
    for (_, envs) in urls.iter() {
        assert_eq!(envs, &vec![("KEEP".to_string(), "1".to_string())]);
    }
    let logs = prints.borrow();
    assert!(
        logs.iter()
            .any(|line| line.contains("Could not kill Steam: boom"))
    );
    assert!(
        logs.iter()
            .any(|line| line == &format!("out:{HEADCRAB_RESET_URL}"))
    );
    assert!(
        logs.iter()
            .any(|line| line == &format!("out:{HEADCRAB_PATCH_URL}"))
    );
    assert!(logs.iter().any(|line| line.contains("Waiting 30 seconds")));
    assert!(
        logs.iter()
            .any(|line| line.contains("SLSsteam hash issue fixed"))
    );
    assert!(config_dir.join(".headcrabd").exists());
    assert!(read(&steam_path.join("steam.cfg")).contains("BootStrapperInhibitAll=enable"));
    assert!(read(&steam_path.join("steam.sh")).contains("LD_AUDIT="));

    let not_linux = HashFixContext {
        is_linux: false,
        ..ctx
    };
    let before = calls.borrow().len();
    assert!(!fix_hash_mismatch_with(&not_linux));
    assert_eq!(calls.borrow().len(), before);
}

#[test]
fn hash_fix_failure_paths_and_update_notification() {
    let tmp = TempDir::new("sls-hashfix-fail");
    let home = tmp.path().join("home");
    let steam_path = tmp.path().join("steam");
    fs::create_dir_all(&steam_path).unwrap();
    let prints: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let print_fn = |line: &str| prints.borrow_mut().push(line.to_string());
    let kill = || Ok(());
    let start_calls = RefCell::new(0usize);
    let start = || {
        *start_calls.borrow_mut() += 1;
        Ok(())
    };
    let fail_run = |_url: &str, _env: &[(String, String)]| Err("network down".to_string());
    let sleep = |_secs: u64| {};
    let cleanup = || {};
    let env: Vec<(String, String)> = Vec::new();
    let ctx = HashFixContext {
        is_linux: true,
        home: &home,
        steam_path: &steam_path,
        base_env: &env,
        kill_steam: &kill,
        start_steam: &start,
        run_url: &fail_run,
        sleep_seconds: &sleep,
        cleanup_zombies: &cleanup,
        print_fn: &print_fn,
    };
    assert!(!fix_hash_mismatch_with(&ctx));
    assert_eq!(*start_calls.borrow(), 0);
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line.contains("[hashfix] Reset failed: network down"))
    );

    let http = FakeHttp::new().route(
        SLSTEAM_UPDATE_URL,
        200,
        serde_json::json!({"tag_name": "v2.0.0"}).to_string(),
    );
    let installed = get_slssteam_install_dir(&home, "native");
    fs::create_dir_all(&installed).unwrap();
    fs::write(installed.join("SLSsteam.so"), b"so").unwrap();
    let vfile = version_file(&home);
    fs::create_dir_all(vfile.parent().unwrap()).unwrap();
    fs::write(&vfile, "v1.0.0").unwrap();

    let asks: RefCell<Vec<(Option<String>, String)>> = RefCell::new(Vec::new());
    let installs: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let steam_running = RefCell::new(true);
    let ask = |installed: Option<&str>, latest: &str| {
        asks.borrow_mut()
            .push((installed.map(str::to_string), latest.to_string()));
        true
    };
    let install = |steam_path: &std::path::Path, print: &dyn Fn(&str)| {
        installs.borrow_mut().push(steam_path.display().to_string());
        print("installed via headcrab");
    };
    let running = || *steam_running.borrow();
    let notify = UpdateNotifyContext {
        is_linux: true,
        home: &home,
        http: &http,
        steam_running: &running,
        ask: Some(&ask),
        install: &install,
        print_fn: &print_fn,
    };
    assert!(!check_and_notify_update_with(&notify));
    assert!(asks.borrow().is_empty());
    assert!(installs.borrow().is_empty());

    *steam_running.borrow_mut() = false;
    assert!(check_and_notify_update_with(&notify));
    assert_eq!(asks.borrow().len(), 1);
    assert_eq!(asks.borrow()[0].0.as_deref(), Some("v1.0.0"));
    assert_eq!(asks.borrow()[0].1, "v2.0.0");
    assert_eq!(installs.borrow().len(), 1);
    assert_eq!(
        Path::new(&installs.borrow()[0]),
        home.join(".steam").join("steam")
    );
    assert!(prints.borrow().iter().any(|line| {
        line.contains("SLSsteam update available: v1.0.0 -> v2.0.0. Installing...")
    }));
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "installed via headcrab")
    );

    let decline = |_installed: Option<&str>, _latest: &str| false;
    installs.borrow_mut().clear();
    prints.borrow_mut().clear();
    let notify_declined = UpdateNotifyContext {
        ask: Some(&decline),
        ..notify
    };
    assert!(!check_and_notify_update_with(&notify_declined));
    assert!(installs.borrow().is_empty());
    assert!(prints.borrow().is_empty());

    let fresh_home = tmp.path().join("fresh");
    let flatpak_steam = flatpak_steam_dir(&fresh_home);
    fs::create_dir_all(&flatpak_steam).unwrap();
    let notify_fresh = UpdateNotifyContext {
        is_linux: true,
        home: &fresh_home,
        http: &http,
        steam_running: &|| false,
        ask: None,
        install: &install,
        print_fn: &print_fn,
    };
    assert!(check_and_notify_update_with(&notify_fresh));
    assert_eq!(installs.borrow().len(), 1);
    assert_eq!(Path::new(&installs.borrow()[0]), flatpak_steam);
    assert!(
        prints
            .borrow()
            .iter()
            .any(|line| line == "SLSsteam not installed. Installing latest (v2.0.0)...")
    );

    let empty_http = FakeHttp::new();
    let notify_off = UpdateNotifyContext {
        is_linux: false,
        home: &fresh_home,
        http: &empty_http,
        steam_running: &|| false,
        ask: None,
        install: &install,
        print_fn: &print_fn,
    };
    assert!(!check_and_notify_update_with(&notify_off));
    assert_eq!(empty_http.request_count(), 0);
    let notify_down = UpdateNotifyContext {
        is_linux: true,
        home: &home,
        http: &empty_http,
        steam_running: &|| false,
        ask: None,
        install: &install,
        print_fn: &print_fn,
    };
    prints.borrow_mut().clear();
    assert!(!check_and_notify_update_with(&notify_down));
    assert!(prints.borrow().is_empty());
}
