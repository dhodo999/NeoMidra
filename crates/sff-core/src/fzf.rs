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

//! fzf launcher helpers ported from `sff/fzf.py`. Process spawning is injected.

use std::path::Path;

/// Host platform for fzf binary lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FzfOs {
    /// Linux (uses `which fzf`).
    Linux,
    /// Windows (uses bundled `third_party/fzf/fzf.exe`).
    Windows,
    /// Unsupported platform.
    Other,
}

/// Injected process runner `(argv, stdin) -> stdout`.
pub type FzfRunner<'a> = dyn Fn(&[String], &str) -> Result<String, String> + 'a;

/// Joins choices with newlines.
pub fn build_choices_text(choices: &[String]) -> String {
    choices.join("\n")
}

/// Resolves the fzf command for the host platform.
pub fn resolve_fzf_binary(
    os_type: FzfOs,
    root: &Path,
    which: &dyn Fn(&str) -> Option<String>,
) -> Option<Vec<String>> {
    match os_type {
        FzfOs::Linux => which("fzf").map(|exe| vec![exe]),
        FzfOs::Windows => {
            let bundled = root.join("third_party").join("fzf").join("fzf.exe");
            bundled
                .is_file()
                .then(|| vec![bundled.display().to_string()])
        }
        FzfOs::Other => None,
    }
}

/// Runs fzf through an injected process runner and trims trailing newlines.
pub fn run_fzf_with(
    choices: &[String],
    os_type: FzfOs,
    root: &Path,
    which: &dyn Fn(&str) -> Option<String>,
    run: &FzfRunner<'_>,
) -> Option<String> {
    let argv = resolve_fzf_binary(os_type, root, which)?;
    let stdin_text = build_choices_text(choices);
    match run(&argv, &stdin_text) {
        Ok(stdout) => Some(stdout.trim_end_matches('\n').to_string()),
        Err(_) => None,
    }
}
