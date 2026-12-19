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

//! Steam `config/libraryfolders.vdf` helpers.
//!
//! Port of the library-folder functions in `sff/core/storage/vdf.py`.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::vdf::{Value, Vdf, VdfError};

/// Failure from a library-folder operation.
#[derive(Debug)]
pub enum LibraryError {
    /// Filesystem error.
    Io(io::Error),
    /// The VDF text could not be parsed.
    Vdf(VdfError),
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LibraryError::Io(err) => write!(f, "i/o error: {err}"),
            LibraryError::Vdf(err) => write!(f, "vdf error: {err}"),
        }
    }
}

impl std::error::Error for LibraryError {}

impl From<io::Error> for LibraryError {
    fn from(err: io::Error) -> LibraryError {
        LibraryError::Io(err)
    }
}

impl From<VdfError> for LibraryError {
    fn from(err: VdfError) -> LibraryError {
        LibraryError::Vdf(err)
    }
}

/// Path to `libraryfolders.vdf` for a Steam root.
pub fn library_folders_path(steam_path: &Path) -> PathBuf {
    steam_path.join("config").join("libraryfolders.vdf")
}

/// Canonical form used for path comparisons and written back into the VDF,
/// without the Windows `\\?\` verbatim prefix.
pub fn resolve_path(path: &Path) -> Result<PathBuf, LibraryError> {
    let canonical = std::fs::canonicalize(path)?;
    Ok(strip_verbatim(canonical))
}

fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(rest.to_string());
    }
    path
}

/// Existing Steam library folders in file order.
pub fn steam_libs(steam_path: &Path) -> Result<Vec<PathBuf>, LibraryError> {
    let file = library_folders_path(steam_path);
    let text = std::fs::read_to_string(&file)?;
    let doc = Vdf::parse(&text)?;
    let Some(folders) = doc.get_block("libraryfolders") else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (key, value) in folders.entries() {
        if key.eq_ignore_ascii_case("contentstatsid") {
            continue;
        }
        let Value::Block(library) = value else {
            continue;
        };
        let Some(raw) = library.get_str("path") else {
            continue;
        };
        let path = PathBuf::from(raw);
        if path.exists() {
            out.push(path);
        }
    }
    Ok(out)
}

/// Marks `app_id` as installed in `library_path`, creating the library entry
/// when it is absent. Returns `Ok(false)` when nothing needed changing.
pub fn ensure_library_has_app(
    steam_path: &Path,
    library_path: &Path,
    app_id: u32,
) -> Result<bool, LibraryError> {
    let file = library_folders_path(steam_path);
    if !file.exists() {
        return Ok(false);
    }
    let text = std::fs::read_to_string(&file)?;
    let mut doc = Vdf::parse(&text)?;
    let target = resolve_path(library_path)?;
    let app_key = app_id.to_string();
    let folders = doc.ensure_block("libraryfolders");

    let existing_key = folders
        .entries()
        .iter()
        .filter(|(key, _)| !key.eq_ignore_ascii_case("contentstatsid"))
        .find_map(|(key, value)| {
            let Value::Block(library) = value else {
                return None;
            };
            let raw = library.get_str("path")?;
            let resolved = resolve_path(Path::new(raw)).ok()?;
            (resolved == target).then(|| key.clone())
        });

    let folder_key = match existing_key {
        Some(key) => key,
        None => {
            let key = next_library_index(folders).to_string();
            folders
                .ensure_block(&key)
                .set_str("path", &target.to_string_lossy());
            key
        }
    };

    let apps = folders.ensure_block(&folder_key).ensure_block("apps");
    if apps.get_str(&app_key) == Some("1") {
        return Ok(false);
    }
    apps.set_str(&app_key, "1");
    write_atomic(&file, &doc.dump())?;
    Ok(true)
}

fn next_library_index(folders: &Vdf) -> u32 {
    folders
        .entries()
        .iter()
        .filter_map(|(key, _)| key.parse::<u32>().ok())
        .max()
        .map_or(0, |highest| highest + 1)
}

fn write_atomic(file: &Path, text: &str) -> io::Result<()> {
    let tmp = file.with_extension("vdf.tmp");
    std::fs::write(&tmp, text)?;
    if let Err(err) = std::fs::rename(&tmp, file) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}
