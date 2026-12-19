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

//! Process helpers ported from `sff/core/processes.py`.
//!
//! Process enumeration uses the pure-Rust `sysinfo` crate instead of psutil
//! and platform commands. Windows registry/admin/shell calls go through
//! `windows-sys`; the launch flow keeps the predecessor's order (direct spawn
//! when not elevated, `explorer.exe` bounce when elevated, `ShellExecuteW`
//! last resort).

use std::path::{Path, PathBuf};

/// True when a process with this name (case-insensitive) is running.
pub fn is_proc_running(process_name: &str) -> bool {
    let wanted = process_name.to_lowercase();
    let Ok(mut system) = sysinfo::System::new() else {
        return false;
    };
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    system
        .processes()
        .values()
        .any(|process| matches_name(process, &wanted))
}

/// Finds the first process id with this name (case-insensitive).
pub fn find_process_pid(process_name: &str) -> Option<u32> {
    let wanted = process_name.to_lowercase();
    let Ok(mut system) = sysinfo::System::new() else {
        return None;
    };
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    system
        .processes()
        .values()
        .find(|process| matches_name(process, &wanted))
        .map(|process| process.pid().as_u32())
}

/// Kills every process with this name, returning whether any kill succeeded.
pub fn kill_process_by_name(process_name: &str) -> bool {
    let wanted = process_name.to_lowercase();
    let Ok(mut system) = sysinfo::System::new() else {
        return false;
    };
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let mut killed = false;
    for process in system.processes().values() {
        if matches_name(process, &wanted) && process.kill() {
            killed = true;
        }
    }
    killed
}

fn matches_name(process: &sysinfo::Process, wanted: &str) -> bool {
    process.name().to_string_lossy().to_lowercase() == wanted
}

/// True when the current process has admin/elevated rights (Windows only;
/// always false elsewhere).
#[cfg(windows)]
pub fn is_running_elevated() -> bool {
    #[allow(unsafe_code)]
    unsafe {
        windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0
    }
}

/// True when the current process has admin/elevated rights (Windows only;
/// always false elsewhere).
#[cfg(not(windows))]
pub fn is_running_elevated() -> bool {
    false
}

/// Resolves `<steam_path>/steam.exe` when it exists.
pub fn resolve_steam_exe(steam_path: &Path) -> Option<PathBuf> {
    let target = steam_path.join("steam.exe");
    if !target.exists() {
        return None;
    }
    Some(crate::library::resolve_path(&target).unwrap_or(target))
}

/// Launches Steam without inheriting elevation, returning `(success, message)`.
pub fn launch_steam_unelevated(steam_exe: &Path, cwd: Option<&Path>) -> (bool, String) {
    if !steam_exe.exists() {
        return (
            false,
            format!("steam.exe not found at {}", steam_exe.display()),
        );
    }
    let cwd_dir = cwd
        .map(Path::to_path_buf)
        .or_else(|| steam_exe.parent().map(Path::to_path_buf))
        .unwrap_or_default();

    if !is_running_elevated() && spawn_command(steam_exe, None, &cwd_dir).is_ok() {
        return (true, "Steam launched".to_string());
    }

    #[cfg(windows)]
    {
        if let Some(explorer) = explorer_path()
            && spawn_command(&explorer, Some(steam_exe), &cwd_dir).is_ok()
        {
            return (true, "Steam launched via explorer".to_string());
        }
        if let Some(code) = shell_execute(steam_exe, &cwd_dir) {
            if code > 32 {
                return (true, "Steam launched via ShellExecute".to_string());
            }
            return (
                false,
                format!(
                    "ShellExecute failed (code {code}). Close SteaMidra and start Steam from the Start Menu."
                ),
            );
        }
    }

    (
        false,
        format!("All launch strategies failed for {}", steam_exe.display()),
    )
}

fn spawn_command(program: &Path, arg: Option<&Path>, cwd: &Path) -> std::io::Result<()> {
    let mut command = std::process::Command::new(program);
    if let Some(arg) = arg {
        command.arg(arg);
    }
    if !cwd.as_os_str().is_empty() {
        command.current_dir(cwd);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.spawn().map(|_| ())
}

#[cfg(windows)]
fn explorer_path() -> Option<PathBuf> {
    let windir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let explorer = windir.join("explorer.exe");
    explorer.exists().then_some(explorer)
}

#[cfg(windows)]
fn shell_execute(exe: &Path, cwd: &Path) -> Option<isize> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }
    let verb = wide(OsStr::new("open"));
    let file = wide(exe.as_os_str());
    let dir = wide(cwd.as_os_str());
    #[allow(unsafe_code)]
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            dir.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    Some(result as isize)
}
