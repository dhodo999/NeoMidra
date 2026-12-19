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

//! Linux tooling helpers.
//!
//! Port of `sff/linux/permissions.py`, `sff/linux/slscheevo.py`,
//! `sff/linux/flat_file_repair.py`, `sff/quick_tools/steam_updates.py` and
//! the lookup half of `sff/downloads/dotnet_utils.py`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::library::steam_libs;

/// ELF header magic.
pub const ELF_MAGIC: &[u8; 4] = b"\x7fELF";

/// File extensions that always get `+x`.
pub const LINUX_EXTS: [&str; 4] = [".sh", ".x86", ".x86_64", ".bin"];

/// Whether 4 bytes start with the ELF magic.
pub fn is_elf_magic(magic: &[u8]) -> bool {
    magic.starts_with(ELF_MAGIC)
}

fn read_magic(path: &Path) -> Option<[u8; 4]> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0u8; 4];
    file.read_exact(&mut header).ok()?;
    Some(header)
}

/// Whether `path` should carry executable permissions: known Linux
/// extensions, or an extensionless ELF binary of at least 1 KiB.
pub fn needs_executable(path: &Path) -> bool {
    let suffix = path
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    if LINUX_EXTS.contains(&suffix.as_str()) {
        return true;
    }
    if !suffix.is_empty() {
        return false;
    }
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() < 1024 {
        return false;
    }
    read_magic(path).is_some_and(|magic| is_elf_magic(&magic))
}

fn collect_files(directory: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_files(&path, out);
        } else if path.is_file() {
            out.push(path);
        }
    }
}

/// Adds execute bits to Linux executables under `game_dir`; returns how many
/// files changed. On non-Unix hosts this is a no-op returning 0.
pub fn set_executable_permissions(game_dir: &Path, log: &dyn Fn(&str)) -> usize {
    let _ = &log;
    if !game_dir.is_dir() {
        return 0;
    }
    let mut files = Vec::new();
    collect_files(game_dir, &mut files);
    if !cfg!(unix) {
        return 0;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut count = 0;
        for path in files {
            if !needs_executable(&path) {
                continue;
            }
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            let current = meta.permissions().mode();
            let new_mode = current | 0o111;
            if new_mode == current {
                continue;
            }
            match std::fs::set_permissions(&path, std::fs::Permissions::from_mode(new_mode)) {
                Ok(()) => {
                    count += 1;
                    log(&format!("  chmod +x: {name}"));
                }
                Err(err) => log(&format!("  chmod failed for {name}: {err}")),
            }
        }
        if count > 0 {
            log(&format!("Set executable on {count} file(s)."));
        }
        return count;
    }
    #[allow(unreachable_code)]
    0
}

/// Path of the SLScheevo script.
pub fn slscheevo_script(root_folder: &Path) -> PathBuf {
    root_folder
        .join("third_party")
        .join("linux")
        .join("slscheevo")
        .join("SLScheevo.py")
}

/// SLScheevo save directory (`~/.local/share/SteaMidra/SLScheevo`), creating
/// it and seeding the stats template when available.
pub fn slscheevo_save_dir(home: &Path, root_folder: &Path) -> PathBuf {
    let save_dir = home
        .join(".local")
        .join("share")
        .join("SteaMidra")
        .join("SLScheevo");
    let _ = std::fs::create_dir_all(&save_dir);
    let data_dir = save_dir.join("data");
    let _ = std::fs::create_dir_all(&data_dir);
    let template_src = slscheevo_script(root_folder)
        .parent()
        .map(|parent| parent.join("data").join("UserGameStats_TEMPLATE.bin"));
    let template_dst = data_dir.join("UserGameStats_TEMPLATE.bin");
    if let Some(source) = template_src
        && source.exists()
        && !template_dst.exists()
    {
        let _ = std::fs::copy(source, &template_dst);
    }
    save_dir
}

/// Builds the SLScheevo invocation arguments.
pub fn build_slscheevo_command(
    python_cmd: &str,
    script: &Path,
    save_dir: &Path,
    app_ids: &[i64],
) -> Vec<String> {
    let joined = app_ids
        .iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join(",");
    vec![
        python_cmd.to_string(),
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

/// SLScheevo treats exit codes 0 and 10 as success.
pub fn slscheevo_success(code: i32) -> bool {
    code == 0 || code == 10
}

/// Outcome of moving one flat (backslash-named) entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlatOutcome {
    /// Name has no backslash; nothing to do.
    Ignored,
    /// Moved into its proper subdirectory.
    Repaired,
    /// Destination already exists.
    Skipped,
    /// Path would escape the game folder or the move failed.
    Failed,
}

/// Moves one root-level flat entry named `flat_name` into its proper
/// subdirectory under `game_dir`.
pub fn move_flat_file(game_dir: &Path, flat_name: &str) -> FlatOutcome {
    if !flat_name.contains('\\') {
        return FlatOutcome::Ignored;
    }
    let relative = flat_name.replace('\\', "/");
    if relative.split('/').any(|part| part == "..") {
        return FlatOutcome::Failed;
    }
    let dest = game_dir.join(&relative);
    if dest.exists() {
        return FlatOutcome::Skipped;
    }
    let source = game_dir.join(flat_name);
    let moved = dest
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::rename(&source, &dest));
    if moved.is_ok() {
        FlatOutcome::Repaired
    } else {
        FlatOutcome::Failed
    }
}

/// Summary of a flat-file repair pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RepairSummary {
    /// Game folders scanned.
    pub scanned_games: usize,
    /// Flat files moved into their real folders.
    pub repaired: usize,
    /// Files that could not be moved.
    pub failed: usize,
    /// Files left in place because the destination already existed.
    pub skipped: usize,
}

/// Repair interval: at most once per day.
pub const REPAIR_INTERVAL_SECS: u64 = 24 * 60 * 60;

fn needs_check(stamp_file: &Path, now: u64) -> bool {
    let Ok(text) = std::fs::read_to_string(stamp_file) else {
        return true;
    };
    let last = text.trim().parse::<f64>().unwrap_or(0.0);
    (now as f64 - last) >= REPAIR_INTERVAL_SECS as f64
}

fn mark_checked(stamp_file: &Path, now: u64) {
    if let Some(parent) = stamp_file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(stamp_file, now.to_string());
}

fn game_dirs(steam_root: &Path) -> Vec<PathBuf> {
    let mut libs = steam_libs(steam_root).unwrap_or_default();
    libs.push(steam_root.to_path_buf());
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for lib in libs {
        let common = lib.join("steamapps").join("common");
        if !common.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&common) else {
            continue;
        };
        let mut children: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        children.sort();
        for child in children {
            if !child.is_dir() {
                continue;
            }
            let key = std::fs::canonicalize(&child).unwrap_or_else(|_| child.clone());
            if seen.insert(key) {
                out.push(child);
            }
        }
    }
    out
}

/// Moves root-level files with Windows backslashes in their names into the
/// proper subdirectories. No-op on Windows hosts, empty roots, or within the
/// once-per-day window.
pub fn repair_flat_files(
    steam_root: &Path,
    stamp_file: &Path,
    now: u64,
    is_windows: bool,
    log: &dyn Fn(&str),
) -> RepairSummary {
    let mut summary = RepairSummary::default();
    if is_windows || steam_root.as_os_str().is_empty() {
        return summary;
    }
    if !needs_check(stamp_file, now) {
        return summary;
    }
    for game_dir in game_dirs(steam_root) {
        summary.scanned_games += 1;
        let Ok(entries) = std::fs::read_dir(&game_dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for entry in paths {
            if !entry.is_file() {
                continue;
            }
            let Some(name) = entry.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !name.contains('\\') {
                continue;
            }
            match move_flat_file(&game_dir, name) {
                FlatOutcome::Repaired => {
                    summary.repaired += 1;
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                FlatOutcome::Skipped => summary.skipped += 1,
                FlatOutcome::Failed => summary.failed += 1,
                FlatOutcome::Ignored => {}
            }
        }
    }
    mark_checked(stamp_file, now);
    if summary.repaired > 0 || summary.failed > 0 {
        log(&format!(
            "flat-file repair: {} repaired, {} skipped, {} failed across {} games",
            summary.repaired, summary.skipped, summary.failed, summary.scanned_games
        ));
    }
    summary
}

fn steam_cfg_path(steam_path: &Path) -> PathBuf {
    steam_path.join("steam.cfg")
}

/// `"blocked"`, `"unblocked"` or `"unknown"` from `steam.cfg`'s
/// `BootStrapperInhibitAll` line.
pub fn steam_cfg_state(steam_path: &Path) -> &'static str {
    let cfg = steam_cfg_path(steam_path);
    let Ok(text) = std::fs::read_to_string(&cfg) else {
        return "unknown";
    };
    for line in text.lines() {
        let stripped = line.trim();
        if stripped.is_empty() || stripped.starts_with('#') || !stripped.contains('=') {
            continue;
        }
        let (key, value) = stripped.split_once('=').unwrap_or((stripped, ""));
        if key.trim().to_lowercase() != "bootstrapperinhibitall" {
            continue;
        }
        return match value.trim().to_lowercase().as_str() {
            "enable" | "enabled" | "true" | "1" | "yes" => "blocked",
            "false" | "0" | "no" | "disable" | "disabled" => "unblocked",
            _ => "unknown",
        };
    }
    "unknown"
}

fn set_bootstrapper_inhibit(steam_path: &Path, value: &str) {
    let target = steam_cfg_path(steam_path);
    let existing = std::fs::read_to_string(&target).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in existing.lines() {
        let stripped = line.trim();
        if stripped.contains('=') && !stripped.starts_with('#') {
            let key = stripped
                .split_once('=')
                .map(|(key, _)| key.trim().to_lowercase());
            if key.as_deref() == Some("bootstrapperinhibitall") {
                out.push(format!("BootStrapperInhibitAll={value}"));
                replaced = true;
                continue;
            }
        }
        out.push(line.to_string());
    }
    if !replaced {
        out.push(format!("BootStrapperInhibitAll={value}"));
    }
    let joined = out.join("\n");
    let payload = format!("{}\n", joined.trim_end());
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = target.with_extension("cfg.tmp");
    if std::fs::write(&tmp, payload).is_ok() {
        let _ = std::fs::rename(&tmp, &target);
    }
}

/// Blocks Steam client updates (`BootStrapperInhibitAll=Enable`).
pub fn block_updates(steam_path: &Path) {
    set_bootstrapper_inhibit(steam_path, "Enable");
}

/// Allows Steam client updates (`BootStrapperInhibitAll=False`).
pub fn unblock_updates(steam_path: &Path) {
    set_bootstrapper_inhibit(steam_path, "False");
}

/// User-local .NET root: `%LOCALAPPDATA%/Microsoft/dotnet` on Windows,
/// `~/.dotnet` elsewhere.
pub fn dotnet_root_path(is_windows: bool, local_app_data: Option<&str>, home: &Path) -> PathBuf {
    if is_windows {
        let base = local_app_data.unwrap_or("");
        PathBuf::from(base).join("Microsoft").join("dotnet")
    } else {
        home.join(".dotnet")
    }
}

/// User-local `dotnet` executable path.
pub fn user_dotnet_path(is_windows: bool, local_app_data: Option<&str>, home: &Path) -> PathBuf {
    let root = dotnet_root_path(is_windows, local_app_data, home);
    if is_windows {
        root.join("dotnet.exe")
    } else {
        root.join("dotnet")
    }
}

/// Whether `dotnet --list-runtimes` output includes a .NET 9 runtime.
pub fn probe_has_dotnet9(output: &str) -> bool {
    output.contains("Microsoft.NETCore.App 9.")
}

/// Probes `user_dotnet` (when present) then `system_dotnet`, deduplicating
/// candidates and returning the first that reports .NET 9.
pub fn find_dotnet_with(
    user_dotnet: &Path,
    system_dotnet: Option<&Path>,
    probe: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if user_dotnet.is_file() {
        candidates.push(user_dotnet.to_path_buf());
    }
    if let Some(system) = system_dotnet {
        candidates.push(system.to_path_buf());
    }
    let mut seen: HashSet<String> = HashSet::new();
    for candidate in candidates {
        let resolved = std::fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone());
        let key = resolved.to_string_lossy().to_lowercase();
        if !seen.insert(key) {
            continue;
        }
        if probe(&candidate) {
            return Some(candidate);
        }
    }
    None
}
