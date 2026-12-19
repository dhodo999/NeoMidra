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

//! Steamless DRM-removal helper ported from `sff/linux/steamless.py`.
//! Executable discovery is pure; process execution is injected.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

/// Minimum executable size considered by Steamless.
pub const MIN_EXE_SIZE: u64 = 100 * 1024;

/// Regex skip patterns copied from the predecessor.
pub const SKIP_PATTERNS: [&str; 15] = [
    r"^unins.*\.exe$",
    r"^setup.*\.exe$",
    r"^config.*\.exe$",
    r"^launcher.*\.exe$",
    r"^updater.*\.exe$",
    r"^patch.*\.exe$",
    r"^redist.*\.exe$",
    r"^vcredist.*\.exe$",
    r"^dxsetup.*\.exe$",
    r"^physx.*\.exe$",
    r".*crash.*\.exe$",
    r".*handler.*\.exe$",
    r"^unity.*\.exe$",
    r".*unity.*\.exe$",
    r".*\.original\.exe$",
];

fn compiled_patterns() -> &'static [Regex] {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        SKIP_PATTERNS
            .iter()
            .filter_map(|pattern| Regex::new(pattern).ok())
            .collect()
    })
}

/// True when a lowercase executable filename matches a skip pattern.
pub fn skip_pattern_matches(name: &str) -> bool {
    let lower = name.to_lowercase();
    compiled_patterns()
        .iter()
        .any(|pattern| pattern.is_match(&lower))
}

/// Steamless folder under the app root.
pub fn steamless_dir(root: &Path) -> PathBuf {
    root.join("third_party")
        .join("linux")
        .join("deps")
        .join("Steamless")
}

/// One candidate executable found by the scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExeCandidate {
    /// Full path to the executable.
    pub path: PathBuf,
    /// File name.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    /// Heuristic priority used for ordering.
    pub priority: i64,
}

fn collect_executables(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_executables(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

/// Finds likely game executables ordered by heuristic priority.
pub fn find_game_executables(game_dir: &Path, game_name: &str) -> Vec<ExeCandidate> {
    let mut files = Vec::new();
    collect_executables(game_dir, &mut files);
    let game_key = game_name.to_lowercase().replace(' ', "");
    let mut results: Vec<ExeCandidate> = Vec::new();
    for path in files {
        let Some(name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        if !name.ends_with(".exe") {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let size = meta.len();
        if size < MIN_EXE_SIZE {
            continue;
        }
        let name_lower = name.to_lowercase();
        if skip_pattern_matches(&name_lower) {
            continue;
        }
        let mut priority = 0i64;
        if !game_key.is_empty() && name_lower.replace(' ', "").contains(&game_key) {
            priority += 3;
        }
        if let Ok(relative) = path.strip_prefix(game_dir)
            && relative.components().count() == 1
        {
            priority += 2;
        }
        priority += (size / (10 * 1024 * 1024)) as i64;
        results.push(ExeCandidate {
            path,
            name,
            size,
            priority,
        });
    }
    results.sort_by_key(|item| std::cmp::Reverse(item.priority));
    results
}

/// Invocation handed to the injected Steamless runner.
pub struct SteamlessCommand<'a> {
    /// dotnet executable path.
    pub dotnet_path: &'a Path,
    /// Steamless CLI DLL path.
    pub dll: &'a Path,
    /// Target executable path.
    pub exe_path: &'a Path,
    /// Arguments after the DLL path.
    pub args: Vec<String>,
    /// Working directory.
    pub cwd: PathBuf,
    /// Value for `DOTNET_ROOT`.
    pub dotnet_root: PathBuf,
}

/// Result of one Steamless invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SteamlessOutcome {
    /// Process exited with a code and captured stdout.
    Code {
        /// Exit code.
        code: i32,
        /// Captured output.
        stdout: String,
    },
    /// Process timed out.
    Timeout,
}

/// Injected .NET 9 bootstrap hook.
pub type EnsureDotnet<'a> = dyn Fn(&dyn Fn(&str)) -> bool + 'a;

/// Injected dependencies and output sink for [`process_game`].
pub struct SteamlessContext<'a> {
    /// App root containing `third_party`.
    pub root: &'a Path,
    /// Located dotnet executable.
    pub dotnet_path: Option<&'a Path>,
    /// Ensures .NET 9 is installed.
    pub ensure_dotnet: &'a EnsureDotnet<'a>,
    /// Runs the Steamless CLI.
    pub run: &'a dyn Fn(&SteamlessCommand<'_>) -> Result<SteamlessOutcome, String>,
    /// Output sink.
    pub log: &'a dyn Fn(&str),
}

/// Removes Steam DRM from candidate executables.
pub fn process_game(game_dir: &Path, game_name: &str, ctx: &SteamlessContext<'_>) -> bool {
    if !(ctx.ensure_dotnet)(ctx.log) {
        return false;
    }
    let exe_files = find_game_executables(game_dir, game_name);
    if exe_files.is_empty() {
        (ctx.log)("No suitable .exe files found for Steamless.");
        return false;
    }
    let Some(dotnet_path) = ctx.dotnet_path else {
        (ctx.log)(".NET 9 not available.");
        return false;
    };
    let dir = steamless_dir(ctx.root);
    let dll = dir.join("Steamless.CLI.dll");
    if !dll.exists() {
        (ctx.log)(&format!("Steamless.CLI.dll not found at {}", dll.display()));
        return false;
    }
    let dotnet_root = dotnet_path.parent().unwrap_or(Path::new("")).to_path_buf();
    let mut success_count = 0usize;
    for exe_info in exe_files {
        (ctx.log)(&format!("Running Steamless on: {}", exe_info.name));
        let args = vec![
            "-f".to_string(),
            exe_info.path.display().to_string(),
            "--quiet".to_string(),
            "--realign".to_string(),
        ];
        let command = SteamlessCommand {
            dotnet_path,
            dll: &dll,
            exe_path: &exe_info.path,
            args,
            cwd: dir.clone(),
            dotnet_root: dotnet_root.clone(),
        };
        match (ctx.run)(&command) {
            Ok(SteamlessOutcome::Code { code: 0, .. }) => {
                (ctx.log)(&format!("  DRM removed: {}", exe_info.name));
                success_count += 1;
            }
            Ok(SteamlessOutcome::Code { code: 1, .. }) => {
                (ctx.log)(&format!("  No DRM found: {}", exe_info.name));
            }
            Ok(SteamlessOutcome::Code { code, stdout }) => {
                (ctx.log)(&format!("  Steamless error ({code}): {}", exe_info.name));
                if !stdout.is_empty() {
                    let excerpt: String = stdout.chars().take(300).collect();
                    (ctx.log)(&excerpt);
                }
            }
            Ok(SteamlessOutcome::Timeout) => {
                (ctx.log)(&format!("  Steamless timed out on {}", exe_info.name));
            }
            Err(err) => {
                (ctx.log)(&format!("  Steamless exception: {err}"));
            }
        }
    }
    success_count > 0
}
