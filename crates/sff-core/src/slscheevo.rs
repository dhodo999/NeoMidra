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

//! SLScheevo achievement generation helpers ported from
//! `sff/linux/slscheevo.py`. Process execution is injected.

use std::fs;
use std::path::{Path, PathBuf};

/// Exit codes treated as successful by SLScheevo.
pub const SUCCESS_CODES: [i32; 2] = [0, 10];

/// Script path under the app root.
pub fn slscheevo_script_path(root: &Path) -> PathBuf {
    root.join("third_party")
        .join("linux")
        .join("slscheevo")
        .join("SLScheevo.py")
}

/// True when the SLScheevo script is present.
pub fn is_available(root: &Path) -> bool {
    slscheevo_script_path(root).exists()
}

/// Ensures the SLScheevo save directory and template exist, returning it.
pub fn get_save_dir(root: &Path, home: &Path) -> PathBuf {
    let save_dir = home
        .join(".local")
        .join("share")
        .join("SteaMidra")
        .join("SLScheevo");
    let _ = fs::create_dir_all(&save_dir);
    let data_dir = save_dir.join("data");
    let _ = fs::create_dir_all(&data_dir);
    let script = slscheevo_script_path(root);
    let template_src = script
        .parent()
        .unwrap_or(Path::new(""))
        .join("data")
        .join("UserGameStats_TEMPLATE.bin");
    let template_dst = data_dir.join("UserGameStats_TEMPLATE.bin");
    if template_src.exists() && !template_dst.exists() {
        let _ = fs::copy(&template_src, &template_dst);
    }
    save_dir
}

/// Builds the SLScheevo command line.
pub fn build_command(
    python_fallback: &str,
    script: &Path,
    save_dir: &Path,
    app_ids: &[i64],
    _home: &Path,
) -> Vec<String> {
    let venv_python = script
        .parent()
        .unwrap_or(Path::new(""))
        .join(".venv")
        .join("bin")
        .join("python");
    let python = if venv_python.exists() {
        venv_python.display().to_string()
    } else {
        python_fallback.to_string()
    };
    let joined = app_ids
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",");
    vec![
        python,
        script.display().to_string(),
        "--noclear".to_string(),
        "--save-dir".to_string(),
        save_dir.display().to_string(),
        "--silent".to_string(),
        "--max-tries".to_string(),
        "101".to_string(),
        "--appid".to_string(),
        joined,
    ]
}

/// Injected process runner returning `(exit_code, lines)` or an error string.
pub type SLScheevoRunner<'a> = dyn Fn(&[String], &Path) -> Result<(i32, Vec<String>), String> + 'a;

/// Runs SLScheevo through an injected process runner.
pub fn generate(
    root: &Path,
    home: &Path,
    python_fallback: &str,
    app_ids: &[i64],
    run: &SLScheevoRunner<'_>,
    log: &dyn Fn(&str),
) -> bool {
    if !is_available(root) {
        log("SLScheevo not found. Cannot generate achievements.");
        return false;
    }
    let save_dir = get_save_dir(root, home);
    let script = slscheevo_script_path(root);
    let cmd = build_command(python_fallback, &script, &save_dir, app_ids, home);
    let joined = app_ids
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    log(&format!("Running SLScheevo for AppID(s): [{joined}]"));
    let cwd = script.parent().unwrap_or(Path::new(""));
    match run(&cmd, cwd) {
        Ok((code, lines)) => {
            for line in lines {
                let trimmed = line.trim_end();
                if !trimmed.is_empty() {
                    log(trimmed);
                }
            }
            if SUCCESS_CODES.contains(&code) {
                log("Achievement generation complete.");
                true
            } else {
                log(&format!("SLScheevo exited with code {code}"));
                false
            }
        }
        Err(err) => {
            log(&format!("SLScheevo error: {err}"));
            false
        }
    }
}
