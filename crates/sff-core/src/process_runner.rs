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

//! Real child-process runner shared by external tools (DDMod, rclone,
//! Steamless, installer scripts).
//!
//! The ported helpers keep their command execution injectable for offline
//! tests; this module provides the concrete `std::process::Command` layer
//! with output capture and optional timeout termination.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use crate::ddmod_launcher::{CommandOutput, SpawnFailure};
use crate::steamless::{SteamlessCommand, SteamlessOutcome};
use crate::steamstub::SteamStubRunRequest;

/// Poll interval while waiting on a child with a timeout.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(10);
/// Timeout applied to rclone commands.
pub const RCLONE_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// Timeout applied to Steamless runs.
pub const STEAMLESS_TIMEOUT: Duration = Duration::from_secs(120);

/// Description of one child process to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessRequest {
    /// Executable name or path.
    pub program: String,
    /// Command-line arguments.
    pub args: Vec<String>,
    /// Working directory override.
    pub current_dir: Option<PathBuf>,
    /// Extra environment variables.
    pub envs: Vec<(String, String)>,
    /// Environment variables removed from the inherited environment.
    pub env_remove: Vec<String>,
    /// Optional timeout; the child is killed when exceeded.
    pub timeout: Option<Duration>,
}

impl ProcessRequest {
    /// Creates a request for `program` with no arguments.
    pub fn new(program: impl Into<String>) -> ProcessRequest {
        ProcessRequest {
            program: program.into(),
            args: Vec::new(),
            current_dir: None,
            envs: Vec::new(),
            env_remove: Vec::new(),
            timeout: None,
        }
    }

    /// Appends one argument.
    pub fn arg(mut self, arg: impl Into<String>) -> ProcessRequest {
        self.args.push(arg.into());
        self
    }

    /// Appends a slice of arguments.
    pub fn args(mut self, args: &[String]) -> ProcessRequest {
        self.args.extend(args.iter().cloned());
        self
    }

    /// Sets the working directory.
    pub fn current_dir(mut self, dir: impl Into<PathBuf>) -> ProcessRequest {
        self.current_dir = Some(dir.into());
        self
    }

    /// Adds an environment variable.
    pub fn env(mut self, name: impl Into<String>, value: impl Into<String>) -> ProcessRequest {
        self.envs.push((name.into(), value.into()));
        self
    }

    /// Removes an inherited environment variable.
    pub fn env_remove(mut self, name: impl Into<String>) -> ProcessRequest {
        self.env_remove.push(name.into());
        self
    }

    /// Sets the timeout.
    pub fn timeout(mut self, timeout: Duration) -> ProcessRequest {
        self.timeout = Some(timeout);
        self
    }
}

/// Suppresses the console window when spawning a child on Windows.
#[cfg(windows)]
pub fn hide_console_window(command: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW)
}

/// No-op outside Windows.
#[cfg(not(windows))]
pub fn hide_console_window(command: &mut Command) -> &mut Command {
    command
}

/// Captured output of a finished child process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOutput {
    /// Exit code when the process terminated normally.
    pub exit_code: Option<i32>,
    /// UTF-8 lossy standard output.
    pub stdout: String,
    /// UTF-8 lossy standard error.
    pub stderr: String,
    /// True when the timeout killed the process.
    pub timed_out: bool,
}

impl ProcessOutput {
    /// True when the process exited 0 without timing out.
    pub fn success(&self) -> bool {
        !self.timed_out && self.exit_code == Some(0)
    }
}

fn read_pipe<R: Read>(pipe: Option<R>) -> Vec<u8> {
    let mut buffer = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.read_to_end(&mut buffer);
    }
    buffer
}

fn wait_child(
    child: &mut Child,
    timeout: Option<Duration>,
) -> io::Result<(Option<ExitStatus>, bool)> {
    let Some(timeout) = timeout else {
        let status = child.wait()?;
        return Ok((Some(status), false));
    };
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok((Some(status), false));
        }
        let now = Instant::now();
        if now >= deadline {
            let _ = child.kill();
            let status = child.wait()?;
            return Ok((Some(status), true));
        }
        let remaining = deadline.saturating_duration_since(now);
        std::thread::sleep(DEFAULT_POLL_INTERVAL.min(remaining));
    }
}

/// Runs a child process, capturing stdout/stderr and enforcing its timeout.
pub fn run_process(request: &ProcessRequest) -> io::Result<ProcessOutput> {
    let mut command = Command::new(&request.program);
    command
        .args(&request.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = &request.current_dir {
        command.current_dir(dir);
    }
    for (name, value) in &request.envs {
        command.env(name, value);
    }
    for name in &request.env_remove {
        command.env_remove(name);
    }
    hide_console_window(&mut command);
    let mut child = command.spawn()?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let stdout_thread = std::thread::spawn(move || read_pipe(stdout_pipe));
    let stderr_thread = std::thread::spawn(move || read_pipe(stderr_pipe));
    let waited = wait_child(&mut child, request.timeout);
    let stdout_bytes = stdout_thread.join().unwrap_or_default();
    let stderr_bytes = stderr_thread.join().unwrap_or_default();
    let (status, timed_out) = waited?;
    Ok(ProcessOutput {
        exit_code: status.and_then(|status| status.code()),
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        timed_out,
    })
}

/// Spawn adapter for [`crate::ddmod_launcher::run_command_with`].
pub fn run_command_capture(program: &Path, args: &[String]) -> Result<CommandOutput, SpawnFailure> {
    let request = ProcessRequest::new(program.to_string_lossy().into_owned()).args(args);
    match run_process(&request) {
        Ok(output) => {
            if output.timed_out {
                return Err(SpawnFailure::Other("process timed out".to_string()));
            }
            Ok(CommandOutput {
                returncode: output.exit_code.unwrap_or(-1),
                stdout: output.stdout,
                stderr: output.stderr,
            })
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Err(SpawnFailure::NotFound),
        Err(err) => Err(SpawnFailure::Other(err.to_string())),
    }
}

/// Runner adapter matching the rclone callback used by `cloud_saves`.
///
/// Returns `(exit_code, stderr_or_stdout)`.
pub fn run_rclone(argv: &[String]) -> (i32, String) {
    let Some((program, args)) = argv.split_first() else {
        return (-1, "empty rclone command".to_string());
    };
    let request = ProcessRequest::new(program.clone())
        .args(args)
        .timeout(RCLONE_TIMEOUT);
    match run_process(&request) {
        Ok(output) => {
            let mut text = output.stderr.trim().to_string();
            if text.is_empty() {
                text = output.stdout.trim().to_string();
            }
            if output.timed_out {
                if text.is_empty() {
                    text = "rclone timed out".to_string();
                } else {
                    text = format!("rclone timed out: {text}");
                }
                return (-1, text);
            }
            (output.exit_code.unwrap_or(-1), text)
        }
        Err(err) => (-1, err.to_string()),
    }
}

/// Runner adapter matching the Steamless callback used by `steamless::process_game`.
pub fn run_steamless(command: &SteamlessCommand<'_>) -> Result<SteamlessOutcome, String> {
    let mut args = vec![command.dll.display().to_string()];
    args.extend(command.args.iter().cloned());
    let request = ProcessRequest::new(command.dotnet_path.display().to_string())
        .args(&args)
        .current_dir(&command.cwd)
        .env("DOTNET_ROOT", command.dotnet_root.display().to_string())
        .timeout(STEAMLESS_TIMEOUT);
    match run_process(&request) {
        Ok(output) if output.timed_out => Ok(SteamlessOutcome::Timeout),
        Ok(output) => {
            let stdout = if output.stdout.trim().is_empty() {
                output.stderr
            } else {
                output.stdout
            };
            Ok(SteamlessOutcome::Code {
                code: output.exit_code.unwrap_or(-1),
                stdout,
            })
        }
        Err(err) => Err(err.to_string()),
    }
}

/// Concrete runner for SteamStub unpacking commands (Steamless exe, dotnet
/// assembly, or wine fallback), injecting `DOTNET_ROOT` when supplied.
pub fn run_steamstub(request: &SteamStubRunRequest<'_>) -> Result<ProcessOutput, String> {
    let mut process = ProcessRequest::new(request.program.display().to_string())
        .args(&request.args)
        .current_dir(&request.cwd)
        .timeout(STEAMLESS_TIMEOUT);
    if let Some(root) = &request.dotnet_root {
        process = process.env("DOTNET_ROOT", root.display().to_string());
    }
    run_process(&process).map_err(|err| err.to_string())
}
