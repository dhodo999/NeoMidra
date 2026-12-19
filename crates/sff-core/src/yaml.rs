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

//! Safe YAML config reader/writer ported from `sff/core/storage/yaml.py`.
//!
//! Uses `serde_yaml_ng` (YAML 1.2) behind a narrow JSON-value API so callers
//! and tests never depend on the parser crate directly. YAML 1.2 semantics keep
//! unquoted `yes`/`no` as strings; the text-preserving SLSsteam editor in
//! [`crate::yaml_config`] handles those boolean fields directly.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// Dynamic YAML document tree (JSON-compatible values).
pub type YamlValue = Value;

/// Failure from a YAML read, parse or write operation.
#[derive(Debug)]
pub enum YamlError {
    /// Filesystem error.
    Io(io::Error),
    /// Input was not valid YAML.
    Parse(String),
    /// Value could not be serialized to YAML.
    Serialize(String),
}

impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            YamlError::Io(err) => write!(f, "i/o error: {err}"),
            YamlError::Parse(reason) => write!(f, "invalid YAML: {reason}"),
            YamlError::Serialize(reason) => write!(f, "failed to serialize YAML: {reason}"),
        }
    }
}

impl std::error::Error for YamlError {}

impl From<io::Error> for YamlError {
    fn from(err: io::Error) -> YamlError {
        YamlError::Io(err)
    }
}

/// Parses YAML text into a dynamic value tree.
pub fn parse_yaml(text: &str) -> Result<YamlValue, YamlError> {
    serde_yaml_ng::from_str(text).map_err(|err| YamlError::Parse(err.to_string()))
}

/// Serializes a dynamic value tree to YAML text.
pub fn to_yaml_string(value: &YamlValue) -> Result<String, YamlError> {
    serde_yaml_ng::to_string(value).map_err(|err| YamlError::Serialize(err.to_string()))
}

/// Reads and parses a YAML file.
pub fn read_yaml_file(path: &Path) -> Result<YamlValue, YamlError> {
    let text = std::fs::read_to_string(path)?;
    parse_yaml(&text)
}

/// Writes a YAML file atomically, creating parent directories when needed.
pub fn write_yaml_file(path: &Path, value: &YamlValue) -> Result<(), YamlError> {
    let text = to_yaml_string(value)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let temp_path = temp_path_for(path);
    if let Err(err) = std::fs::write(&temp_path, text) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(err.into());
    }
    if let Err(err) = std::fs::rename(&temp_path, path) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(err.into());
    }
    Ok(())
}

fn temp_path_for(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}

/// Port of Python's `YAMLParser`: path-bound tolerant reader and writer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlParser {
    path: PathBuf,
}

impl YamlParser {
    /// Creates a parser for `path`.
    pub fn new(path: impl Into<PathBuf>) -> YamlParser {
        YamlParser { path: path.into() }
    }

    /// Bound file path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the file, returning `None` on any error (Python parity).
    pub fn read(&self) -> Option<YamlValue> {
        read_yaml_file(&self.path).ok()
    }

    /// Reads the file, surfacing missing/invalid YAML errors.
    pub fn read_result(&self) -> Result<YamlValue, YamlError> {
        read_yaml_file(&self.path)
    }

    /// Writes `data` atomically.
    pub fn write(&self, data: &YamlValue) -> Result<(), YamlError> {
        write_yaml_file(&self.path, data)
    }
}
