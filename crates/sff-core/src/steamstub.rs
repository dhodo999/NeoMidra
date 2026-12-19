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

//! SteamStub DRM unpacker helpers.
//!
//! Port of the file-scanning and restore halves of
//! `sff/game/fix_game/steamstub_unpacker.py`: Steamless binary lookup,
//! executable filtering and priority ordering, command flags, output
//! classification, backup paths and restore routines. Running the Steamless
//! process itself belongs to the process layer.

use std::path::{Path, PathBuf};

/// Windows Steamless CLI executable name.
pub const STEAMLESS_EXE: &str = "Steamless.CLI.exe";
/// Linux framework-dependent Steamless CLI assembly name.
pub const STEAMLESS_DLL: &str = "Steamless.CLI.dll";

/// Lowercased name fragments of executables that are never unpacked.
pub const SKIP_PATTERNS: [&str; 15] = [
    "unins",
    "setup",
    "install",
    "redist",
    "vcredist",
    "dxsetup",
    "dotnet",
    "directx",
    "vc_",
    "crashhandler",
    "crashreport",
    "update",
    "patch",
    "launcher",
    "UnityCrash",
];

/// Directory names never scanned for executables.
pub const SKIP_DIR_NAMES: [&str; 4] = [
    ".steamidra_exe_backups",
    ".steamlocked.bak",
    "saved_lua",
    "manifests",
];

/// Engine/redistributable folders excluded from the eligible list.
const ENGINE_MARKERS: [&str; 9] = [
    "Engine",
    "ThirdParty",
    "Redist",
    "Redistributable",
    "EOSOverlayRenderer",
    "EpicWebHelper",
    "CrashReportClient",
    "_CommonRedist",
    "Plugins",
];

/// Result of scanning Steamless stdout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SteamlessOutcome {
    /// Steamless reported a real failure on a packed file.
    Failure,
    /// The file is not SteamStub-protected (expected for most exes).
    Unprotected,
}

fn walk_all_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk_all_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn find_named(root: &Path, name: &str) -> Option<PathBuf> {
    if !root.is_dir() {
        return None;
    }
    let mut files = Vec::new();
    walk_all_files(root, &mut files);
    files
        .into_iter()
        .find(|path| path.file_name().and_then(|file| file.to_str()) == Some(name))
}

/// Resolves the Steamless binary for the given platform.
pub fn find_steamless_with(
    root: &Path,
    is_windows: bool,
    appdata: Option<&Path>,
) -> Option<PathBuf> {
    if !is_windows {
        let linux_candidates = [
            root.join("third_party")
                .join("linux")
                .join("deps")
                .join("Steamless")
                .join(STEAMLESS_DLL),
            root.join("third_party")
                .join("Steamless")
                .join(STEAMLESS_DLL),
            root.join("third_party").join(STEAMLESS_DLL),
        ];
        for candidate in linux_candidates {
            if candidate.exists() {
                return Some(candidate);
            }
        }
        if let Some(found) = find_named(&root.join("third_party"), STEAMLESS_DLL) {
            return Some(found);
        }
    }
    let mut candidates = vec![
        root.join("third_party").join(STEAMLESS_EXE),
        root.join("third_party")
            .join("Steamless")
            .join(STEAMLESS_EXE),
    ];
    if is_windows && let Some(appdata) = appdata {
        candidates.push(appdata.join("SteaMidra").join("tools").join(STEAMLESS_EXE));
    }
    for candidate in candidates {
        if candidate.exists() {
            return Some(candidate);
        }
    }
    let third_party = root.join("third_party");
    if let Some(found) = find_named(&third_party, STEAMLESS_EXE) {
        return Some(found);
    }
    find_named(&third_party, "Steamless.exe")
}

/// Resolves the Steamless binary for the host platform.
pub fn find_steamless(root: &Path) -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    find_steamless_with(root, cfg!(windows), appdata.as_deref())
}

/// True when `path` points at a `.dll`.
pub fn is_dll(path: &Path) -> bool {
    path.to_string_lossy().to_lowercase().ends_with(".dll")
}

/// Steamless CLI arguments before the target path.
pub fn unpack_args(use_experimental: bool) -> Vec<&'static str> {
    let mut args = Vec::new();
    if use_experimental {
        args.push("--exp");
    }
    args.push("--realign");
    args.push("--recalcchecksum");
    args
}

/// `<name>.exe.steamstub.bak` beside the executable.
pub fn backup_path_for(exe_path: &Path) -> PathBuf {
    let mut os = exe_path.as_os_str().to_os_string();
    os.push(".steamstub.bak");
    PathBuf::from(os)
}

/// `<name>.unpacked.exe` beside the executable (Steamless output name).
pub fn unpacked_path_for(exe_path: &Path) -> PathBuf {
    let stem = exe_path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    exe_path.with_file_name(format!("{stem}.unpacked.exe"))
}

/// True for installers, redistributables, backup artefacts and SteaMidra's own
/// staging folders.
pub fn should_skip(exe_path: &Path) -> bool {
    if exe_path.components().any(|component| {
        let text = component.as_os_str().to_string_lossy();
        SKIP_DIR_NAMES.contains(&text.as_ref())
    }) {
        return true;
    }
    let name = exe_path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.ends_with(".steamstub.bak") || name.ends_with(".unpacked.exe") {
        return true;
    }
    SKIP_PATTERNS.iter().any(|pattern| name.contains(pattern))
}

fn has_exe_extension(path: &Path) -> bool {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some(ext) if cfg!(windows) => ext.eq_ignore_ascii_case("exe"),
        Some(ext) => ext == "exe",
        None => false,
    }
}

/// Scans `game_dir` for executables worth offering to Steamless, largest
/// first.
pub fn eligible_executables(game_dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    walk_all_files(game_dir, &mut all);
    let mut prioritized: Vec<(PathBuf, u64)> = Vec::new();
    for path in all {
        if !has_exe_extension(&path) || should_skip(&path) {
            continue;
        }
        let relative = path.strip_prefix(game_dir).unwrap_or(&path);
        let parts: Vec<String> = relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect();
        let depth = parts.len();
        if parts[..parts.len().saturating_sub(1)]
            .iter()
            .any(|part| ENGINE_MARKERS.contains(&part.as_str()))
        {
            continue;
        }
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        let size = metadata.len();
        if size < 2 * 1024 * 1024 && depth > 2 {
            continue;
        }
        prioritized.push((path, size));
    }
    prioritized.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
    prioritized.into_iter().map(|(path, _)| path).collect()
}

/// Classifies Steamless stdout: real unpack failure vs unprotected/benign.
pub fn classify_output(stdout: &str) -> SteamlessOutcome {
    let lower = stdout.to_lowercase();
    let failure_markers = [
        "all unpackers failed",
        "failed to unpack",
        "decryption failed",
        "unsupported header",
    ];
    let no_stub_markers = ["not packed", "no .bind section", "is not packed"];
    let looks_like_failure = failure_markers.iter().any(|marker| lower.contains(marker));
    let looks_unprotected = no_stub_markers.iter().any(|marker| lower.contains(marker));
    if looks_like_failure && !looks_unprotected {
        SteamlessOutcome::Failure
    } else {
        SteamlessOutcome::Unprotected
    }
}

/// Steamless wrapper holding the resolved binary path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamStubUnpacker {
    steamless_path: Option<PathBuf>,
}

impl SteamStubUnpacker {
    /// Wraps an explicit Steamless path (`None` when none was found).
    pub fn new(steamless_path: Option<PathBuf>) -> SteamStubUnpacker {
        SteamStubUnpacker { steamless_path }
    }

    /// The resolved Steamless path.
    pub fn steamless_path(&self) -> Option<&Path> {
        self.steamless_path.as_deref()
    }

    /// True when Steamless exists and the required runtime is available.
    pub fn is_available_with(
        &self,
        is_windows: bool,
        dotnet_available: bool,
        wine_available: bool,
    ) -> bool {
        let Some(path) = &self.steamless_path else {
            return false;
        };
        if !path.exists() {
            return false;
        }
        if is_windows {
            return true;
        }
        if is_dll(path) {
            dotnet_available
        } else {
            wine_available
        }
    }

    /// Restores one executable from its `.steamstub.bak` backup.
    pub fn restore_file(file_path: &Path) -> bool {
        let backup = backup_path_for(file_path);
        if !backup.exists() {
            return false;
        }
        if std::fs::copy(&backup, file_path).is_err() {
            return false;
        }
        let _ = std::fs::remove_file(&backup);
        true
    }

    /// Restores every `.steamstub.bak` below `directory`, skipping backup
    /// folders, and logs progress through `log`. Returns how many were
    /// restored.
    pub fn restore_directory_in(directory: &Path, log: &dyn Fn(&str)) -> usize {
        let mut files = Vec::new();
        walk_all_files(directory, &mut files);
        let mut restored = 0;
        for bak in files {
            if bak
                .file_name()
                .and_then(|name| name.to_str())
                .is_none_or(|name| !name.ends_with(".steamstub.bak"))
            {
                continue;
            }
            if bak.components().any(|component| {
                let text = component.as_os_str().to_string_lossy();
                SKIP_DIR_NAMES.contains(&text.as_ref())
            }) {
                continue;
            }
            let original_name = bak
                .file_name()
                .map(|name| name.to_string_lossy().replace(".steamstub.bak", ""))
                .unwrap_or_default();
            let Some(parent) = bak.parent() else {
                continue;
            };
            let original_path = parent.join(&original_name);
            match std::fs::copy(&bak, &original_path) {
                Ok(_) => {
                    let _ = std::fs::remove_file(&bak);
                    restored += 1;
                    log(&format!("Restored {original_name}"));
                }
                Err(err) => log(&format!("Failed to restore {original_name}: {err}")),
            }
        }
        log(&format!("Restored {restored} SteamStub backup(s)"));
        restored
    }
}

/// Command details passed to a Steamless process runner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamStubRunRequest<'a> {
    /// Executable to run (`Steamless.CLI.exe`, `dotnet`, or `wine`).
    pub program: &'a Path,
    /// Arguments passed to the program.
    pub args: Vec<String>,
    /// Working directory (the Steamless binary folder).
    pub cwd: PathBuf,
    /// `DOTNET_ROOT` value for the Linux DLL invocation.
    pub dotnet_root: Option<PathBuf>,
}

/// Injected Steamless process runner.
pub type SteamStubRunner<'a> =
    dyn Fn(&SteamStubRunRequest<'_>) -> Result<crate::process_runner::ProcessOutput, String> + 'a;

/// Injectable platform/runtime context for SteamStub unpacking.
pub struct SteamStubRunContext<'a> {
    /// Host is Windows (invoke Steamless.CLI.exe directly).
    pub is_windows: bool,
    /// Resolved .NET 9 executable for the Linux DLL path.
    pub dotnet_path: Option<&'a Path>,
    /// Resolved `wine` executable for the Linux EXE fallback.
    pub wine_program: Option<&'a Path>,
    /// Process runner hook.
    pub runner: &'a SteamStubRunner<'a>,
    /// Output sink.
    pub log: &'a dyn Fn(&str),
}

fn tail_chars(text: &str, limit: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let start = chars.len().saturating_sub(limit);
    chars[start..].iter().collect()
}

impl SteamStubUnpacker {
    /// Unpacks one executable through an injected runner, backing up the
    /// original and replacing it with `<name>.unpacked.exe` when Steamless
    /// produced output.
    pub fn unpack_file_with(
        &self,
        exe_path: &Path,
        use_experimental: bool,
        ctx: &SteamStubRunContext<'_>,
    ) -> bool {
        let log = ctx.log;
        let name = exe_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !exe_path.exists() {
            return false;
        }
        let Some(steamless) = self.steamless_path.as_ref() else {
            return false;
        };
        let backup_path = backup_path_for(exe_path);
        let unpacked_path = unpacked_path_for(exe_path);
        let cwd = steamless
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let mut args: Vec<String> = unpack_args(use_experimental)
            .into_iter()
            .map(String::from)
            .collect();
        let (program, request_args, dotnet_root): (&Path, Vec<String>, Option<PathBuf>) =
            if !ctx.is_windows && is_dll(steamless) {
                let Some(dotnet) = ctx.dotnet_path else {
                    log("Steamless: .NET 9 not found — install via Linux Tools Setup");
                    return false;
                };
                let mut cmd_args = vec![steamless.display().to_string()];
                cmd_args.extend(args);
                cmd_args.push(exe_path.display().to_string());
                (dotnet, cmd_args, dotnet.parent().map(Path::to_path_buf))
            } else if !ctx.is_windows {
                let Some(wine) = ctx.wine_program else {
                    log("Steamless: wine not found — install Wine to run Steamless.CLI.exe");
                    return false;
                };
                let mut cmd_args = vec![steamless.display().to_string()];
                cmd_args.extend(args);
                cmd_args.push(exe_path.display().to_string());
                (wine, cmd_args, None)
            } else {
                args.push(exe_path.display().to_string());
                (steamless.as_path(), args, None)
            };
        let request = SteamStubRunRequest {
            program,
            args: request_args,
            cwd,
            dotnet_root,
        };
        let output = match (ctx.runner)(&request) {
            Ok(output) => output,
            Err(err) => {
                log(&format!("Failed to unpack {name}: {err}"));
                return false;
            }
        };
        if output.timed_out {
            log(&format!("Steamless timed out on {name}"));
            return false;
        }
        if unpacked_path.exists() {
            if let Err(err) = std::fs::copy(exe_path, &backup_path) {
                log(&format!("Failed to unpack {name}: {err}"));
                return false;
            }
            if let Err(err) = std::fs::copy(&unpacked_path, exe_path) {
                log(&format!("Failed to unpack {name}: {err}"));
                return false;
            }
            let _ = std::fs::remove_file(&unpacked_path);
            log(&format!("✓ Unpacked SteamStub from {name}"));
            return true;
        }
        let stdout = output.stdout.trim().to_string();
        let stderr = output.stderr.trim().to_string();
        if classify_output(&stdout) == SteamlessOutcome::Failure {
            log(&format!("× SteamStub unpack failed on {name}"));
            if !stdout.is_empty() {
                log(&tail_chars(&stdout, 1500));
            }
            if !stderr.is_empty() {
                log(&tail_chars(&stderr, 500));
            }
        }
        false
    }

    /// Scans `directory` recursively and unpacks eligible executables,
    /// returning how many were unpacked.
    pub fn unpack_directory_with(
        &self,
        directory: &Path,
        use_experimental: bool,
        ctx: &SteamStubRunContext<'_>,
    ) -> usize {
        let log = ctx.log;
        if !self.is_available_with(
            ctx.is_windows,
            ctx.dotnet_path.is_some(),
            ctx.wine_program.is_some(),
        ) {
            log("Steamless not found — cannot unpack SteamStub");
            return 0;
        }
        if !directory.exists() {
            log(&format!("Directory not found: {}", directory.display()));
            return 0;
        }
        let mut all = Vec::new();
        walk_all_files(directory, &mut all);
        let total = all
            .iter()
            .filter(|path| has_exe_extension(path) && !should_skip(path))
            .count();
        let prioritized = eligible_executables(directory);
        log(&format!(
            "Found {total} executable(s); {} eligible for SteamStub scan",
            prioritized.len()
        ));
        let mut unpacked_count = 0usize;
        for exe_path in prioritized {
            if self.unpack_file_with(&exe_path, use_experimental, ctx) {
                unpacked_count += 1;
            }
        }
        log(&format!(
            "Unpacked {unpacked_count} SteamStub-protected file(s)"
        ));
        unpacked_count
    }
}
