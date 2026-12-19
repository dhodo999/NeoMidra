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

//! Process runner and report text for DepotDownloaderMod, ported from
//! `sff/store/ddmod_launcher.py` (Qt signals stay with the GUI layer).

use std::path::Path;

/// Captured output of a finished child process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    /// Process exit code.
    pub returncode: i32,
    /// Standard output.
    pub stdout: String,
    /// Standard error.
    pub stderr: String,
}

/// Why a child process could not be spawned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpawnFailure {
    /// Executable does not exist.
    NotFound,
    /// Any other spawn failure.
    Other(String),
}

/// Spawn closure used by [`run_command_with`].
pub type SpawnFn<'a> = dyn Fn(&Path, &[String]) -> Result<CommandOutput, SpawnFailure> + 'a;

/// Runs a command via the injected spawner and returns `(rc, stdout, stderr)`.
pub fn run_command_with(
    exe_path: &Path,
    args: &[String],
    spawn: &SpawnFn<'_>,
) -> (i32, String, String) {
    match spawn(exe_path, args) {
        Ok(output) => (output.returncode, output.stdout, output.stderr),
        Err(SpawnFailure::NotFound) => (
            -1,
            String::new(),
            format!("Executable not found: {}", exe_path.display()),
        ),
        Err(SpawnFailure::Other(message)) => (-1, String::new(), message),
    }
}

/// Formats the dialog title and body for a finished run.
pub fn format_report(returncode: i32, stdout: String, stderr: String) -> (String, String) {
    if returncode == 0 {
        let trimmed = stdout.trim();
        let body = if trimmed.is_empty() {
            "Done.".to_string()
        } else {
            trimmed.to_string()
        };
        ("DDMod success".to_string(), body)
    } else {
        let stderr = stderr.trim();
        let stdout = stdout.trim();
        let body = if !stderr.is_empty() {
            stderr.to_string()
        } else if !stdout.is_empty() {
            stdout.to_string()
        } else {
            "(no output)".to_string()
        };
        (
            "DDMod failed".to_string(),
            format!("Exit {returncode}\n\n{body}"),
        )
    }
}
