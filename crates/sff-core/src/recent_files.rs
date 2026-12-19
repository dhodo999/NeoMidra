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

//! Recent-files list stored as `recent_files.json`.
//!
//! Port of `sff/recent_files.py`. Paths are made absolute with
//! `std::path::absolute` (no symlink resolution) and saves are atomic.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// Maximum entries kept in the list.
pub const MAX_RECENT_FILES: usize = 10;

/// Failure from a recent-files operation.
#[derive(Debug)]
pub enum RecentError {
    /// Filesystem error.
    Io(io::Error),
    /// The JSON file is not valid or not shaped like `{"files": [...]}`.
    Json(String),
}

impl fmt::Display for RecentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecentError::Io(err) => write!(f, "i/o error: {err}"),
            RecentError::Json(reason) => write!(f, "recent files are not valid json: {reason}"),
        }
    }
}

impl std::error::Error for RecentError {}

impl From<io::Error> for RecentError {
    fn from(err: io::Error) -> RecentError {
        RecentError::Io(err)
    }
}

/// File-backed list of recently used paths, newest first.
#[derive(Debug)]
pub struct RecentFiles {
    path: PathBuf,
    files: Mutex<Vec<PathBuf>>,
}

impl RecentFiles {
    /// Loads the list. A missing or empty file yields an empty list; corrupt
    /// JSON returns [`RecentError::Json`] so the caller can log it and fall
    /// back to [`RecentFiles::empty`].
    pub fn open(path: PathBuf) -> Result<RecentFiles, RecentError> {
        let mut files = Vec::new();
        if path.exists() {
            let text = std::fs::read_to_string(&path)?;
            if !text.trim().is_empty() {
                let document: serde_json::Value = serde_json::from_str(&text)
                    .map_err(|err| RecentError::Json(err.to_string()))?;
                let Some(object) = document.as_object() else {
                    return Err(RecentError::Json("root must be an object".to_string()));
                };
                if let Some(list) = object.get("files") {
                    let Some(list) = list.as_array() else {
                        return Err(RecentError::Json("files must be a list".to_string()));
                    };
                    for item in list {
                        if let Some(path) = item.as_str() {
                            files.push(PathBuf::from(path));
                        }
                    }
                }
            }
        }
        Ok(RecentFiles {
            path,
            files: Mutex::new(files),
        })
    }

    /// Creates an empty list without reading the file.
    pub fn empty(path: PathBuf) -> RecentFiles {
        RecentFiles {
            path,
            files: Mutex::new(Vec::new()),
        }
    }

    /// Moves `file` to the front (absolute path), caps the list and saves.
    pub fn add(&self, file: &Path) -> Result<(), RecentError> {
        let absolute = std::path::absolute(file)?;
        {
            let mut files = self.guard();
            files.retain(|existing| existing != &absolute);
            files.insert(0, absolute);
            files.truncate(MAX_RECENT_FILES);
        }
        self.save()
    }

    /// Returns the entries that still exist, pruning missing ones on disk.
    pub fn get_all(&self) -> Result<Vec<PathBuf>, RecentError> {
        let (existing, dirty) = {
            let mut files = self.guard();
            let before = files.len();
            files.retain(|path| path.exists());
            (files.clone(), before != files.len())
        };
        if dirty {
            self.save()?;
        }
        Ok(existing)
    }

    /// Removes `file`; `Ok(false)` when it was not listed.
    pub fn remove(&self, file: &Path) -> Result<bool, RecentError> {
        let absolute = std::path::absolute(file)?;
        let existed = {
            let mut files = self.guard();
            let before = files.len();
            files.retain(|existing| existing != &absolute);
            before != files.len()
        };
        if existed {
            self.save()?;
        }
        Ok(existed)
    }

    /// Empties the list and saves.
    pub fn clear(&self) -> Result<(), RecentError> {
        self.guard().clear();
        self.save()
    }

    /// Writes the list as `{"files": [...]}`.
    pub fn save(&self) -> Result<(), RecentError> {
        let files = self.guard().clone();
        let list: Vec<serde_json::Value> = files
            .iter()
            .map(|path| serde_json::Value::String(path.to_string_lossy().to_string()))
            .collect();
        let document = serde_json::json!({ "files": list });
        let text = serde_json::to_string_pretty(&document)
            .map_err(|err| RecentError::Json(err.to_string()))?;
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = temp_sibling(&self.path);
        std::fs::write(&tmp, text)?;
        if let Err(err) = std::fs::rename(&tmp, &self.path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(RecentError::Io(err));
        }
        Ok(())
    }

    fn guard(&self) -> MutexGuard<'_, Vec<PathBuf>> {
        match self.files.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

fn temp_sibling(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    path.with_file_name(name)
}
