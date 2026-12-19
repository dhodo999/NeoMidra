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

//! Archive helpers: read Lua/manifests out of ZIP archives and extract them
//! safely.
//!
//! Port of `sff/zip.py`. Differences from the predecessor: only ZIP archives
//! are handled for now (no 7z/rar), errors are returned instead of swallowed,
//! and `read_lua_from_zip` no longer writes manifests as a side effect —
//! callers pair it with [`extract_manifests_from_zip_bytes`].

use std::fmt;
use std::io::{self, Cursor, Read, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Failure from an archive operation.
#[derive(Debug)]
pub enum ArchiveError {
    /// Filesystem error.
    Io(io::Error),
    /// Malformed or unreadable archive.
    Zip(String),
    /// A Lua member was not valid UTF-8.
    InvalidUtf8,
    /// Archive format has no pure-Rust extractor or helper tool.
    Unsupported(String),
    /// External extraction tool failed or was missing.
    Tool(String),
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ArchiveError::Io(err) => write!(f, "i/o error: {err}"),
            ArchiveError::Zip(reason) => write!(f, "invalid archive: {reason}"),
            ArchiveError::InvalidUtf8 => write!(f, "archive member is not valid utf-8"),
            ArchiveError::Unsupported(kind) => write!(f, "unsupported archive type: {kind}"),
            ArchiveError::Tool(reason) => write!(f, "archive extraction failed: {reason}"),
        }
    }
}

impl std::error::Error for ArchiveError {}

impl From<io::Error> for ArchiveError {
    fn from(err: io::Error) -> ArchiveError {
        ArchiveError::Io(err)
    }
}

/// Normalizes an archive member path: Windows separators to `/`, drops empty
/// and `.` parts, refuses `..`. Returns `None` when nothing usable is left.
pub fn sanitize_member_path(name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let replaced = name.replace('\\', "/");
    let bytes = replaced.as_bytes();
    let cleaned = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        &replaced[2..]
    } else {
        replaced.as_str()
    };
    let parts: Vec<&str> = cleaned
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.contains(&"..") {
        return None;
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

/// Returns the first `.lua` member of a ZIP archive as UTF-8 text.
pub fn read_lua_from_zip_bytes(data: &[u8]) -> Result<Option<String>, ArchiveError> {
    let mut archive = ZipArchive::new(Cursor::new(data)).map_err(zip_err)?;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(zip_err)?;
        let name = file.name().map_err(zip_err)?.to_string();
        if !name.to_ascii_lowercase().ends_with(".lua") {
            continue;
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let text = String::from_utf8(bytes).map_err(|_| ArchiveError::InvalidUtf8)?;
        return Ok(Some(text));
    }
    Ok(None)
}

/// Returns the `index`-th member of a ZIP archive as raw bytes, or `None`
/// when the archive has fewer members or the bytes are not a ZIP (predecessor
/// `read_nth_file_from_zip_bytes`).
pub fn read_nth_file_from_zip_bytes(
    index: usize,
    data: &[u8],
) -> Result<Option<Vec<u8>>, ArchiveError> {
    let Ok(mut archive) = ZipArchive::new(Cursor::new(data)) else {
        return Ok(None);
    };
    if index >= archive.len() {
        return Ok(None);
    }
    let mut file = archive.by_index(index).map_err(zip_err)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

/// Writes every `.manifest` member of a ZIP archive into `depotcache` (and
/// optionally into `staging`), returning the file names written in archive
/// order.
pub fn extract_manifests_from_zip_bytes(
    data: &[u8],
    depotcache: &Path,
    staging: Option<&Path>,
) -> Result<Vec<String>, ArchiveError> {
    let mut archive = ZipArchive::new(Cursor::new(data)).map_err(zip_err)?;
    let mut written = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(zip_err)?;
        let name = file.name().map_err(zip_err)?.to_string();
        if !name.to_ascii_lowercase().ends_with(".manifest") {
            continue;
        }
        let Some(filename) = base_name(&name) else {
            continue;
        };
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        std::fs::create_dir_all(depotcache)?;
        std::fs::write(depotcache.join(&filename), &bytes)?;
        if let Some(staging) = staging {
            std::fs::create_dir_all(staging)?;
            std::fs::write(staging.join(&filename), &bytes)?;
        }
        written.push(filename);
    }
    Ok(written)
}

fn list_relative_files(root: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<std::path::PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                walk(base, &path, out);
            } else if path.is_file()
                && let Ok(relative) = path.strip_prefix(base)
            {
                out.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

/// Extracts an archive by extension, using the pure-Rust ZIP path for `.zip`
/// and external helper commands (`tar`, `7z`, `unrar`) for other formats.
/// Returns the relative files written under `dest`, sorted.
pub fn extract_archive_with_tools(
    archive: &Path,
    dest: &Path,
    password: Option<&str>,
    which: &dyn Fn(&str) -> Option<std::path::PathBuf>,
    run: &dyn Fn(&[String]) -> Result<bool, String>,
    log: &dyn Fn(&str),
) -> Result<Vec<String>, ArchiveError> {
    let lower = archive
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if lower.ends_with(".zip") {
        let bytes = std::fs::read(archive)?;
        std::fs::create_dir_all(dest)?;
        return match password {
            Some(password) => safe_extract_zip_with_password(&bytes, dest, password),
            None => safe_extract_zip(&bytes, dest),
        };
    }
    let extension = if lower.ends_with(".tar.bz2") {
        ".tar.bz2"
    } else if lower.ends_with(".tbz2") {
        ".tbz2"
    } else if lower.ends_with(".7z") {
        ".7z"
    } else if lower.ends_with(".rar") {
        ".rar"
    } else {
        let suffix = std::path::Path::new(&lower)
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| format!(".{ext}"))
            .unwrap_or_else(|| lower.clone());
        return Err(ArchiveError::Unsupported(suffix));
    };
    std::fs::create_dir_all(dest)?;
    let password_suffix = password
        .filter(|value| !value.is_empty())
        .map(|value| format!("-p{value}"));
    let (program, argv) = match extension {
        ".tar.bz2" | ".tbz2" => {
            let tar = which("tar")
                .ok_or_else(|| ArchiveError::Tool(format!("archiver not found for {extension}")))?;
            (
                tar.clone(),
                vec![
                    tar.display().to_string(),
                    "-xjf".to_string(),
                    archive.display().to_string(),
                    "-C".to_string(),
                    dest.display().to_string(),
                ],
            )
        }
        ".7z" => {
            let tool = which("7z")
                .or_else(|| which("7zz"))
                .or_else(|| which("7zip"))
                .ok_or_else(|| ArchiveError::Tool("archiver not found for .7z".to_string()))?;
            let mut argv = vec![tool.display().to_string(), "x".to_string()];
            if let Some(password_suffix) = &password_suffix {
                argv.push(password_suffix.clone());
            }
            argv.push("-y".to_string());
            argv.push(format!("-o{}", dest.display()));
            argv.push(archive.display().to_string());
            (tool, argv)
        }
        ".rar" => {
            let tool = which("unrar")
                .or_else(|| which("winrar"))
                .ok_or_else(|| ArchiveError::Tool("archiver not found for .rar".to_string()))?;
            let mut argv = vec![tool.display().to_string(), "x".to_string()];
            if let Some(password_suffix) = &password_suffix {
                argv.push(password_suffix.clone());
            }
            argv.push("-y".to_string());
            argv.push(archive.display().to_string());
            argv.push(format!("{}{}", dest.display(), std::path::MAIN_SEPARATOR));
            (tool, argv)
        }
        _ => unreachable!(),
    };
    let _ = program;
    log(&format!(
        "[archive] Extracting {} to {}",
        archive.display(),
        dest.display()
    ));
    match run(&argv) {
        Ok(true) => Ok(list_relative_files(dest)),
        Ok(false) => Err(ArchiveError::Tool("archiver failed".to_string())),
        Err(err) => Err(ArchiveError::Tool(err)),
    }
}

/// Zips every file under `folder` (relative member names) into `output`.
pub fn zip_folder(folder: &Path, output: &Path) -> Result<(), ArchiveError> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    add_dir_to_zip(&mut writer, folder, folder, options)?;
    let bytes = writer.finish().map_err(zip_err)?.into_inner();
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(output, bytes)?;
    Ok(())
}

/// Extracts a ZIP archive under `dest`, skipping unsafe member paths.
/// Returns the relative paths written, in archive order.
pub fn safe_extract_zip(data: &[u8], dest: &Path) -> Result<Vec<String>, ArchiveError> {
    let mut archive = ZipArchive::new(Cursor::new(data)).map_err(zip_err)?;
    let mut written = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(zip_err)?;
        let raw_name = file.name().map_err(zip_err)?.to_string();
        let Some(relative) = sanitize_member_path(&raw_name) else {
            continue;
        };
        let target = dest.join(&relative);
        if file.is_dir() || raw_name.ends_with('/') || raw_name.ends_with('\\') {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        std::fs::write(&target, &bytes)?;
        written.push(relative);
    }
    Ok(written)
}

/// Extracts a ZIP archive under `dest`, decrypting entries with `password`.
/// Returns the relative paths written, in archive order.
pub fn safe_extract_zip_with_password(
    data: &[u8],
    dest: &Path,
    password: &str,
) -> Result<Vec<String>, ArchiveError> {
    let mut archive = ZipArchive::new(Cursor::new(data)).map_err(zip_err)?;
    let mut written = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive
            .by_index_decrypt(index, password.as_bytes())
            .map_err(zip_err)?;
        let raw_name = file.name().map_err(zip_err)?.to_string();
        let Some(relative) = sanitize_member_path(&raw_name) else {
            continue;
        };
        let target = dest.join(&relative);
        if file.is_dir() || raw_name.ends_with('/') || raw_name.ends_with('\\') {
            std::fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        std::fs::write(&target, &bytes)?;
        written.push(relative);
    }
    Ok(written)
}

fn add_dir_to_zip(
    writer: &mut ZipWriter<Cursor<Vec<u8>>>,
    root: &Path,
    dir: &Path,
    options: SimpleFileOptions,
) -> Result<(), ArchiveError> {
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        paths.push(entry?.path());
    }
    paths.sort();
    for path in paths {
        if path.is_dir() {
            add_dir_to_zip(writer, root, &path, options)?;
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .map_err(|_| ArchiveError::Zip("file outside the source folder".to_string()))?;
        let name = relative.to_string_lossy().replace('\\', "/");
        writer.start_file(name, options).map_err(zip_err)?;
        let bytes = std::fs::read(&path)?;
        writer.write_all(&bytes)?;
    }
    Ok(())
}

fn base_name(name: &str) -> Option<String> {
    name.replace('\\', "/")
        .rsplit('/')
        .next()
        .filter(|part| !part.is_empty())
        .map(|part| part.to_string())
}

fn zip_err(err: zip::result::ZipError) -> ArchiveError {
    ArchiveError::Zip(err.to_string())
}
