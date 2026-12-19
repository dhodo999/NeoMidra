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

//! SteamDB HTML manifest import: depot/manifest pairs out of saved pages.
//!
//! Port of `sff/manifest/html_manifest_import.py`: manifest table rows first
//! (with optional branch/date cells), then `/depot/<id>/history/?changeid=M:`
//! links, then the first depot id plus first large manifest number.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

/// Failure while parsing saved HTML.
#[derive(Debug)]
pub enum ImportError {
    /// The HTML text was empty.
    EmptyHtml,
    /// No depot id could be located.
    NoDepotId,
    /// A depot id was found but no manifest id.
    NoManifestId,
    /// Reading an HTML file failed.
    Io(std::io::Error),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImportError::EmptyHtml => write!(f, "HTML file is empty"),
            ImportError::NoDepotId => write!(f, "No depot ID found in the HTML"),
            ImportError::NoManifestId => write!(f, "No manifest ID found in the HTML"),
            ImportError::Io(err) => write!(f, "i/o error: {err}"),
        }
    }
}

impl std::error::Error for ImportError {}

impl From<std::io::Error> for ImportError {
    fn from(err: std::io::Error) -> ImportError {
        ImportError::Io(err)
    }
}

/// One `(depot_id, manifest_id)` pair with optional table metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestEntry {
    /// Depot id as decimal text.
    pub depot_id: String,
    /// Manifest id as decimal text.
    pub manifest_id: String,
    /// Branch from a `data-branch` attribute on the table row.
    pub branch: Option<String>,
    /// Date cell text when the row has one.
    pub date: Option<String>,
}

/// Entries parsed from one HTML file, ready for the import UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestGroup {
    /// File name of the source page.
    pub label: String,
    /// Always `"Imported"`.
    pub date: String,
    /// Always `"manual"`.
    pub branch: String,
    /// Always `"Imported HTML"`.
    pub source: String,
    /// Deduplicated entries from this file.
    pub entries: Vec<ManifestEntry>,
    /// True when every entry belongs to the same depot and there are several.
    pub single_depot_choices: bool,
}

/// Parses depot/manifest pairs out of one saved SteamDB page.
pub fn parse_depot_manifest_html(raw_html: &str) -> Result<Vec<ManifestEntry>, ImportError> {
    let text = html_escape::decode_html_entities(raw_html);
    if text.trim().is_empty() {
        return Err(ImportError::EmptyHtml);
    }
    let paired = rows_from_manifest_table(&text);
    if !paired.is_empty() {
        return Ok(paired);
    }
    let paired = pairs_from_history_links(&text);
    if !paired.is_empty() {
        return Ok(paired);
    }
    let Some(depot_id) = first_depot_id(&text) else {
        return Err(ImportError::NoDepotId);
    };
    let Some(manifest_id) = first_manifest_id(&text, &depot_id) else {
        return Err(ImportError::NoManifestId);
    };
    Ok(vec![ManifestEntry {
        depot_id,
        manifest_id,
        branch: None,
        date: None,
    }])
}

/// Reads and parses one HTML file, replacing invalid UTF-8 instead of failing.
pub fn parse_depot_manifest_html_file(path: &Path) -> Result<Vec<ManifestEntry>, ImportError> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&bytes);
    parse_depot_manifest_html(&text)
}

/// Parses several HTML files into deduplicated groups, skipping files that do
/// not parse.
pub fn parse_depot_manifest_html_files(
    paths: &[PathBuf],
) -> Result<Vec<ManifestGroup>, ImportError> {
    let mut groups = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for path in paths {
        let parsed = match parse_depot_manifest_html_file(path) {
            Ok(parsed) => parsed,
            Err(ImportError::Io(err)) => return Err(ImportError::Io(err)),
            Err(_) => continue,
        };
        let mut entries = Vec::new();
        let mut depots: HashSet<String> = HashSet::new();
        for entry in parsed {
            if entry.depot_id.is_empty() || entry.manifest_id.is_empty() {
                continue;
            }
            let key = format!("{}:{}", entry.depot_id, entry.manifest_id);
            if !seen.insert(key) {
                continue;
            }
            depots.insert(entry.depot_id.clone());
            entries.push(entry);
        }
        if entries.is_empty() {
            continue;
        }
        let single_depot_choices = depots.len() == 1 && entries.len() > 1;
        groups.push(ManifestGroup {
            label: path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_string(),
            date: "Imported".to_string(),
            branch: "manual".to_string(),
            source: "Imported HTML".to_string(),
            entries,
            single_depot_choices,
        });
    }
    Ok(groups)
}

/// Flattens groups back into a single entry list.
pub fn flatten_manifest_groups(groups: &[ManifestGroup]) -> Vec<ManifestEntry> {
    let mut entries = Vec::new();
    for group in groups {
        for entry in &group.entries {
            if !entry.depot_id.is_empty() && !entry.manifest_id.is_empty() {
                entries.push(entry.clone());
            }
        }
    }
    entries
}

/// Formats entries as `depot_id=manifest_id` lines.
pub fn format_manifest_entries(entries: &[ManifestEntry]) -> String {
    entries
        .iter()
        .filter(|entry| !entry.depot_id.is_empty() && !entry.manifest_id.is_empty())
        .map(|entry| format!("{}={}", entry.depot_id, entry.manifest_id))
        .collect::<Vec<_>>()
        .join("\n")
}

static PAIR_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?i)/depot/(?P<depot>\d+)/history/\?changeid=M:(?P<manifest>\d+)"));
static DEPOT_ATTR_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r#"(?i)\bdata-depotid=["'](?P<depot>\d+)["']"#));
static DEPOT_SLASH_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r#"(?i)/depot/(?P<depot>\d+)(?:/|["'#?])"#));
static DEPOT_WORD_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?i)\bDepot\s+(?P<depot>\d+)\b"));
static CHANGEID_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?i)\bchangeid=M:(?P<manifest>\d+)\b"));
static MANIFEST_MARKER_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?is)\bManifestID\b(?P<trail>.{0,1200})"));
static BIG_NUMBER_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"\b\d{9,20}\b"));
static TR_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?is)<tr\b(?P<attrs>[^>]*)>(?P<body>.*?)</tr>"));
static BRANCH_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r#"(?i)\bdata-branch=["'](?P<branch>[^"']+)["']"#));
static DATE_CELL_RE: LazyLock<Regex> = LazyLock::new(|| {
    compile(r#"(?is)<td\b[^>]*class=["'][^"']*text-right[^"']*["'][^>]*>(?P<date>.*?)</td>"#)
});
static TAG_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"<[^>]+>"));
static PREVIOUS_MARKER_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r#"(?i)Previously seen manifests|id=["']manifests["']"#));

/// Compiles one of the built-in patterns. They are constants covered by the
/// integration tests, so a failure here is a programming error.
#[allow(clippy::expect_used)]
fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("built-in html pattern compiles")
}

fn rows_from_manifest_table(text: &str) -> Vec<ManifestEntry> {
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for row in TR_RE.captures_iter(text) {
        let body = &row["body"];
        let Some(pair) = PAIR_RE.captures(body) else {
            continue;
        };
        let depot_id = pair["depot"].to_string();
        let manifest_id = pair["manifest"].to_string();
        let key = format!("{depot_id}:{manifest_id}");
        if !seen.insert(key) {
            continue;
        }
        let branch = BRANCH_RE
            .captures(&row["attrs"])
            .map(|capture| capture["branch"].to_string());
        let date = DATE_CELL_RE
            .captures(body)
            .map(|capture| clean_cell_text(&capture["date"]));
        entries.push(ManifestEntry {
            depot_id,
            manifest_id,
            branch,
            date,
        });
    }
    entries
}

fn pairs_from_history_links(text: &str) -> Vec<ManifestEntry> {
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for capture in PAIR_RE.captures_iter(text) {
        let depot_id = capture["depot"].to_string();
        let manifest_id = capture["manifest"].to_string();
        if !depot_id.chars().all(|c| c.is_ascii_digit())
            || !manifest_id.chars().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        let key = format!("{depot_id}:{manifest_id}");
        if !seen.insert(key) {
            continue;
        }
        entries.push(ManifestEntry {
            depot_id,
            manifest_id,
            branch: None,
            date: None,
        });
    }
    entries
}

fn clean_cell_text(value: &str) -> String {
    let stripped = TAG_RE.replace_all(value, "");
    let unescaped = html_escape::decode_html_entities(&stripped);
    unescaped.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn first_depot_id(text: &str) -> Option<String> {
    for pattern in [&*DEPOT_ATTR_RE, &*DEPOT_SLASH_RE, &*DEPOT_WORD_RE] {
        if let Some(capture) = pattern.captures(text) {
            return Some(capture["depot"].to_string());
        }
    }
    None
}

fn first_manifest_id(text: &str, depot_id: &str) -> Option<String> {
    if let Some(capture) = CHANGEID_RE.captures(text) {
        let manifest_id = &capture["manifest"];
        if manifest_id != depot_id {
            return Some(manifest_id.to_string());
        }
    }
    if let Some(capture) = MANIFEST_MARKER_RE.captures(text) {
        let trail = &capture["trail"];
        for candidate in BIG_NUMBER_RE.find_iter(trail) {
            if candidate.as_str() != depot_id {
                return Some(candidate.as_str().to_string());
            }
        }
    }
    let section = match PREVIOUS_MARKER_RE.find(text) {
        Some(marker) => &text[marker.start()..],
        None => text,
    };
    BIG_NUMBER_RE
        .find_iter(section)
        .map(|candidate| candidate.as_str())
        .find(|candidate| *candidate != depot_id)
        .map(|candidate| candidate.to_string())
}
