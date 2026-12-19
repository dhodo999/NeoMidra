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

//! Linux executable-bit helper ported from `sff/linux/permissions.py`.

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// ELF file magic.
pub const ELF_MAGIC: &[u8; 4] = b"\x7fELF";
/// Extensions treated as executables on Linux.
pub const LINUX_EXTS: [&str; 4] = [".sh", ".x86", ".x86_64", ".bin"];

fn is_executable_candidate(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let suffix = match name.rfind('.') {
        Some(index) if index > 0 => name[index..].to_lowercase(),
        _ => String::new(),
    };
    if LINUX_EXTS.contains(&suffix.as_str()) {
        return true;
    }
    if !suffix.is_empty() {
        return false;
    }
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() < 1024 {
        return false;
    }
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).is_ok() && &magic == ELF_MAGIC
}

fn collect_candidates(root: &Path, out: &mut Vec<PathBuf>) {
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
            collect_candidates(&path, out);
        } else if path.is_file() && is_executable_candidate(&path) {
            out.push(path);
        }
    }
}

/// Lists files under `game_dir` that should carry executable bits.
pub fn find_executable_files(game_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_candidates(game_dir, &mut out);
    out
}

/// Adds executable bits to matching files, returning the changed count.
pub fn set_executable_permissions(game_dir: &Path, log: &dyn Fn(&str)) -> usize {
    let mut count = 0usize;
    for path in find_executable_files(game_dir) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        match apply_exec_bits(&path) {
            Ok(true) => {
                count += 1;
                log(&format!("  chmod +x: {name}"));
            }
            Ok(false) => {}
            Err(err) => {
                log(&format!("  chmod failed for {name}: {err}"));
            }
        }
    }
    if count > 0 {
        log(&format!("Set executable on {count} file(s)."));
    }
    count
}

#[cfg(unix)]
fn apply_exec_bits(path: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::PermissionsExt;
    let metadata = fs::metadata(path)?;
    let current = metadata.permissions().mode();
    let new_mode = current | 0o111;
    if new_mode == current {
        return Ok(false);
    }
    fs::set_permissions(path, fs::Permissions::from_mode(new_mode))?;
    Ok(true)
}

#[cfg(not(unix))]
fn apply_exec_bits(_path: &Path) -> std::io::Result<bool> {
    Ok(true)
}
