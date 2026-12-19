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

//! .NET 9 runtime installer orchestration ported from
//! `sff/downloads/dotnet_utils.py` (the lookup helpers live in
//! [`crate::linux_tools`]).

use std::path::Path;

use crate::http::{HttpClient, HttpRequest};

/// Official Windows installer script URL.
pub const DOTNET_INSTALL_PS1_URL: &str = "https://dot.net/v1/dotnet-install.ps1";
/// Official Linux installer script URL.
pub const DOTNET_INSTALL_SH_URL: &str = "https://dot.net/v1/dotnet-install.sh";

/// Outcome of one installer process run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    /// Process exited with a code.
    Exited(i32),
    /// Process exceeded its timeout.
    TimedOut,
}

/// Output streamed by the Linux installer script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptRun {
    /// Output lines in order.
    pub lines: Vec<String>,
    /// Exit code.
    pub returncode: i32,
}

/// Builds the PowerShell installer command for a root folder and script path.
pub fn windows_install_command(root: &Path, script: &Path) -> (String, Vec<String>) {
    (
        "powershell".to_string(),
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
        ],
    )
}

/// Installs .NET 9 on Windows by downloading and running the PowerShell script.
pub fn install_dotnet_9_windows(
    root: &Path,
    script_path: &Path,
    http: &dyn HttpClient,
    run_powershell: &dyn Fn(&Path, &Path) -> Result<InstallOutcome, String>,
    exists: &dyn Fn(&Path) -> bool,
    print_fn: &dyn Fn(&str),
) -> bool {
    for attempt in 0..2 {
        print_fn(&format!(
            "Installing .NET 9 runtime (attempt {}/2)...",
            attempt + 1
        ));
        print_fn("Downloading dotnet-install.ps1...");
        let download = (|| -> Result<Vec<u8>, String> {
            let request = HttpRequest::get(DOTNET_INSTALL_PS1_URL).timeout_ms(30_000);
            let response = http.send(&request).map_err(|err| err.to_string())?;
            if !response.is_success() {
                return Err(format!("HTTP {}", response.status));
            }
            Ok(response.body)
        })();
        let script_bytes = match download {
            Ok(bytes) => bytes,
            Err(err) => {
                print_fn(&format!("Error installing .NET 9: {err}"));
                continue;
            }
        };
        if let Err(err) = std::fs::write(script_path, &script_bytes) {
            print_fn(&format!("Error installing .NET 9: {err}"));
            let _ = std::fs::remove_file(script_path);
            continue;
        }
        let outcome = run_powershell(script_path, root);
        match &outcome {
            Ok(InstallOutcome::Exited(0)) => {
                if exists(&root.join("dotnet.exe")) {
                    print_fn(".NET 9 installed successfully.");
                    let _ = std::fs::remove_file(script_path);
                    return true;
                }
            }
            Ok(InstallOutcome::TimedOut) => {
                print_fn("Timeout while installing .NET 9.");
            }
            Ok(InstallOutcome::Exited(_)) => {}
            Err(err) => {
                print_fn(&format!("Error installing .NET 9: {err}"));
            }
        }
        let _ = std::fs::remove_file(script_path);
    }
    false
}

fn set_env(pairs: &mut Vec<(String, String)>, key: &str, value: String) {
    if let Some(entry) = pairs.iter_mut().find(|(existing, _)| existing == key) {
        entry.1 = value;
    } else {
        pairs.push((key.to_string(), value));
    }
}

fn make_executable(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(path)?.permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(path, permissions)?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// Callback running the downloaded Linux installer script.
pub type RunScriptFn<'a> = dyn Fn(&Path, &[(String, String)]) -> Result<ScriptRun, String> + 'a;
/// Installer callback receiving a print sink.
pub type InstallFn<'a> = dyn Fn(&dyn Fn(&str)) -> bool + 'a;

/// Installs .NET 9 on Linux by downloading and running the shell script.
pub fn install_dotnet_9_linux(
    script_path: &Path,
    home: &Path,
    base_env: &[(String, String)],
    http: &dyn HttpClient,
    run_script: &RunScriptFn<'_>,
    print_fn: &dyn Fn(&str),
) -> bool {
    print_fn("Downloading dotnet-install.sh...");
    let request = HttpRequest::get(DOTNET_INSTALL_SH_URL).timeout_ms(60_000);
    let response = match http.send(&request) {
        Ok(response) => response,
        Err(err) => {
            print_fn(&format!("Failed to download dotnet-install.sh: {err}"));
            return false;
        }
    };
    if !response.is_success() {
        print_fn(&format!(
            "Failed to download dotnet-install.sh: HTTP {}",
            response.status
        ));
        return false;
    }
    if let Some(parent) = script_path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        print_fn(&format!("Failed to download dotnet-install.sh: {err}"));
        return false;
    }
    if let Err(err) = std::fs::write(script_path, &response.body) {
        print_fn(&format!("Failed to download dotnet-install.sh: {err}"));
        return false;
    }
    let result = (|| -> bool {
        if let Err(err) = make_executable(script_path) {
            print_fn(&format!("dotnet-install.sh failed: {err}"));
            return false;
        }
        let mut env: Vec<(String, String)> = base_env
            .iter()
            .filter(|(key, _)| key != "LD_LIBRARY_PATH" && key != "LD_PRELOAD")
            .cloned()
            .collect();
        set_env(
            &mut env,
            "DOTNET_ROOT",
            home.join(".dotnet").display().to_string(),
        );
        print_fn("Installing .NET 9 runtime (this may take a minute)...");
        match run_script(script_path, &env) {
            Ok(run) => {
                for line in &run.lines {
                    let trimmed = line.trim_end();
                    if !trimmed.is_empty() {
                        print_fn(trimmed);
                    }
                }
                run.returncode == 0
            }
            Err(err) => {
                print_fn(&format!("dotnet-install.sh failed: {err}"));
                false
            }
        }
    })();
    let _ = std::fs::remove_file(script_path);
    result
}

/// Computes the root directory and updated `PATH` for an installed dotnet path.
pub fn compute_dotnet_env_update(
    installed_path: &str,
    current_path: &str,
    separator: &str,
) -> (String, String) {
    let root = Path::new(installed_path)
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned())
        .unwrap_or_default();
    let already_present =
        !separator.is_empty() && current_path.split(separator).any(|segment| segment == root);
    let new_path = if already_present {
        current_path.to_string()
    } else {
        format!("{root}{separator}{current_path}")
    };
    (root, new_path)
}

/// Finds or installs .NET 9, updating `DOTNET_ROOT`/`PATH` through `env_apply`.
pub fn ensure_dotnet_9_with(
    is_windows: bool,
    find_path: &dyn Fn() -> Option<String>,
    install_windows: &InstallFn<'_>,
    install_linux: &InstallFn<'_>,
    current_path: &str,
    env_apply: &dyn Fn(&str, &str),
    print_fn: &dyn Fn(&str),
) -> bool {
    if let Some(path) = find_path() {
        print_fn(&format!(".NET 9 found: {path}"));
        return true;
    }
    print_fn(".NET 9 not found. Attempting auto-install...");
    let success = if is_windows {
        install_windows(print_fn)
    } else {
        install_linux(print_fn)
    };
    if success && let Some(path) = find_path() {
        let separator = if is_windows { ";" } else { ":" };
        let (root, new_path) = compute_dotnet_env_update(&path, current_path, separator);
        env_apply("DOTNET_ROOT", &root);
        let already_present = new_path == current_path && !root.is_empty();
        if !already_present {
            env_apply("PATH", &new_path);
        }
        print_fn(&format!(".NET 9 installed: {path}"));
        return true;
    }
    print_fn(".NET 9 installation failed. Please install manually:");
    if is_windows {
        print_fn("  Download from: https://dotnet.microsoft.com/download/dotnet/9.0");
    } else {
        print_fn(
            "  curl -sSL https://dot.net/v1/dotnet-install.sh | bash -s -- --channel 9.0 --runtime dotnet",
        );
    }
    false
}
