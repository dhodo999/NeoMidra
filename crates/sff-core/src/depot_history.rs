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

//! Depot history parsing and version grouping.
//!
//! Pure parts of `sff/manifest/depot_history.py`: the patchnotes RSS and
//! SteamDB HTML parsers, the mirror tree map, Cloudflare challenge detection,
//! `group_by_version` (dated/GID/archive buckets, empty-manifest resolution,
//! fill-forward snapshots) and date filtering. HTML is scanned with regexes
//! over the flat SteamDB tables instead of BeautifulSoup; the network and
//! cache layers stay with the caller. Input history maps are `BTreeMap`s, so
//! depot iteration is sorted by id instead of dict insertion order.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use crate::http::{HttpClient, HttpRequest};

/// Compiles one of the built-in patterns; failures are covered by tests.
#[allow(clippy::expect_used)]
fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).expect("built-in depot-history pattern compiles")
}

static TABLE_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"(?is)<table\b[^>]*>(.*?)</table>"));
static ROW_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"(?is)<tr\b[^>]*>(.*?)</tr>"));
static TD_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"(?is)<td\b[^>]*>.*?</td>"));
static TH_TD_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?is)<(?:th|td)\b[^>]*>(.*?)</(?:th|td)>"));
static TAGS_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"(?s)<[^>]*>"));
static ATTR_DATE_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r#"(?i)(?:data-time|datetime)\s*=\s*["']([^"']*)["']"#));
static ISO_PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"^\d{4}-\d{2}-\d{2}"));
static DEPOT_LINK_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r#"(?i)<a\s[^>]*href\s*=\s*["']?/depot/(\d+)"#));
static TREE_PATH_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"^(\d+)_(\d+)\.manifest$"));
static ITEM_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"(?is)<item\b[^>]*>(.*?)</item>"));
static LINK_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"(?is)<link\b[^>]*>(.*?)</link>"));
static PUBDATE_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(?is)<pubDate\b[^>]*>(.*?)</pubDate>"));
static TITLE_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"(?is)<title\b[^>]*>(.*?)</title>"));
static PATCHNOTES_LINK_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"/patchnotes/(\d+)"));
static BUILD_TITLE_RE: LazyLock<Regex> = LazyLock::new(|| compile(r"Build\s+(\d+)"));
static RFC822_DATE_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"(\d{1,2})\s+(\w{3})\s+(\d{4})"));
static TEXT_DATE_RE: LazyLock<Regex> =
    LazyLock::new(|| compile(r"^(\d{1,2})\s+([A-Za-z]+)\s+(\d{4})$"));

const CF_MARKERS: [&str; 5] = [
    "just a moment",
    "cf-browser-verification",
    "cdn-cgi/challenge-platform",
    "checking your browser",
    "enable javascript and cookies",
];

const BRANCH_WORDS: [&str; 5] = ["public", "beta", "staging", "internal", "early_access"];

const MONTHS_ABBR: [(&str, &str); 12] = [
    ("Jan", "01"),
    ("Feb", "02"),
    ("Mar", "03"),
    ("Apr", "04"),
    ("May", "05"),
    ("Jun", "06"),
    ("Jul", "07"),
    ("Aug", "08"),
    ("Sep", "09"),
    ("Oct", "10"),
    ("Nov", "11"),
    ("Dec", "12"),
];

const MONTHS_FULL: [(&str, &str); 12] = [
    ("january", "01"),
    ("february", "02"),
    ("march", "03"),
    ("april", "04"),
    ("may", "05"),
    ("june", "06"),
    ("july", "07"),
    ("august", "08"),
    ("september", "09"),
    ("october", "10"),
    ("november", "11"),
    ("december", "12"),
];

/// GitHub mirror repository owner.
pub const MIRROR_OWNER: &str = "qwe213312";
/// GitHub mirror repository name.
pub const MIRROR_REPO: &str = "k25FCdfEOoEJ42S6";
/// GitHub API base URL.
pub const GITHUB_API_BASE: &str = "https://api.github.com";
/// Mirror tree cache lifetime in seconds.
pub const TREE_TTL: u64 = 3600;

/// SteamDB Patchnotes RSS URL for an app id.
pub fn patchnotes_rss_url(app_id: &str) -> String {
    format!("https://steamdb.info/api/PatchnotesRSS/?appid={app_id}")
}

/// GitHub mirror recursive tree URL.
pub fn mirror_tree_url() -> String {
    format!("{GITHUB_API_BASE}/repos/{MIRROR_OWNER}/{MIRROR_REPO}/git/trees/main?recursive=1")
}

/// GitHub commits URL for a mirror file.
pub fn mirror_file_commits_url(filename: &str) -> String {
    format!(
        "{GITHUB_API_BASE}/repos/{MIRROR_OWNER}/{MIRROR_REPO}/commits?path={filename}&per_page=1"
    )
}

/// Path of the per-app build-id cache.
pub fn build_ids_cache_path(dir: &Path, app_id: &str) -> PathBuf {
    dir.join(format!("build_ids_{app_id}.json"))
}

/// Path of the per-app depot history cache.
pub fn depot_cache_path(dir: &Path, app_id: &str) -> PathBuf {
    dir.join(format!("depot_cache_{app_id}.json"))
}

/// Path of the GitHub mirror tree cache.
pub fn mirror_tree_cache_path(dir: &Path) -> PathBuf {
    dir.join("mirror_tree_cache.json")
}

/// Path of the GitHub file-date cache.
pub fn github_dates_cache_path(dir: &Path) -> PathBuf {
    dir.join("github_dates.json")
}

fn read_json_file(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Loads cached `{date -> build_id}` entries for an app.
pub fn load_build_ids_cache(dir: &Path, app_id: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(value) = read_json_file(&build_ids_cache_path(dir, app_id)) else {
        return out;
    };
    if let Some(map) = value.get("build_ids").and_then(Value::as_object) {
        for (date, build) in map {
            if let Some(text) = build.as_str() {
                out.insert(date.clone(), text.to_string());
            }
        }
    }
    out
}

/// Saves `{date -> build_id}` entries for an app.
pub fn save_build_ids_cache(
    dir: &Path,
    app_id: &str,
    build_ids: &BTreeMap<String, String>,
) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let document = json!({"app_id": app_id, "build_ids": build_ids});
    std::fs::write(
        build_ids_cache_path(dir, app_id),
        serde_json::to_string(&document).unwrap_or_else(|_| "{}".to_string()),
    )
}

/// Fetches build ids from the SteamDB patchnotes RSS feed, caching the result.
pub fn ensure_build_ids(
    http: &dyn HttpClient,
    dir: &Path,
    app_id: &str,
    log: &dyn Fn(&str),
) -> BTreeMap<String, String> {
    let cached = load_build_ids_cache(dir, app_id);
    if !cached.is_empty() {
        log(&format!(
            "[depot-history] Loaded {} build ids for app {app_id} from disk",
            cached.len()
        ));
        return cached;
    }
    let request = HttpRequest::get(patchnotes_rss_url(app_id))
        .header("User-Agent", "SteaMidra/5")
        .timeout_ms(15_000);
    let response = match http.send(&request) {
        Ok(response) if response.is_success() => response,
        Ok(response) => {
            log(&format!(
                "[depot-history] Patchnotes RSS returned HTTP {} for app {app_id}",
                response.status
            ));
            return BTreeMap::new();
        }
        Err(err) => {
            log(&format!(
                "[depot-history] Patchnotes RSS fetch failed for app {app_id}: {err}"
            ));
            return BTreeMap::new();
        }
    };
    let text = String::from_utf8_lossy(&response.body);
    let build_ids = parse_patchnotes_rss(&text);
    if !build_ids.is_empty() {
        if let Err(err) = save_build_ids_cache(dir, app_id, &build_ids) {
            log(&format!(
                "[depot-history] build_ids cache save error for app {app_id}: {err}"
            ));
        }
        log(&format!(
            "[depot-history] Parsed {} build ids for app {app_id}",
            build_ids.len()
        ));
    } else {
        log(&format!(
            "[depot-history] Patchnotes RSS returned 0 build ids for app {app_id}"
        ));
    }
    build_ids
}

/// Loads cached depot history (`depot_id -> entries`).
pub fn load_app_depot_cache(
    dir: &Path,
    app_id: &str,
) -> Option<BTreeMap<String, Vec<ManifestEntry>>> {
    let value = read_json_file(&depot_cache_path(dir, app_id))?;
    if value.get("version").and_then(Value::as_u64) != Some(1) {
        return None;
    }
    let depots = value.get("depots").and_then(Value::as_object)?;
    let mut out = BTreeMap::new();
    for (depot_id, entries) in depots {
        let Some(list) = entries.as_array() else {
            continue;
        };
        let parsed: Vec<ManifestEntry> = list
            .iter()
            .filter_map(|entry| {
                let manifest_id = entry.get("manifest_id")?.as_str()?.to_string();
                Some(ManifestEntry {
                    manifest_id,
                    date: entry
                        .get("date")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    branch: entry
                        .get("branch")
                        .and_then(Value::as_str)
                        .unwrap_or("public")
                        .to_string(),
                    size_mb: entry.get("size_mb").and_then(Value::as_f64).unwrap_or(0.0),
                    source: entry
                        .get("source")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                })
            })
            .collect();
        out.insert(depot_id.clone(), parsed);
    }
    Some(out)
}

/// Saves depot history (`depot_id -> entries`) for an app.
pub fn save_app_depot_cache(
    dir: &Path,
    app_id: &str,
    result: &BTreeMap<String, Vec<ManifestEntry>>,
) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut depots = serde_json::Map::new();
    for (depot_id, entries) in result {
        let list: Vec<Value> = entries
            .iter()
            .map(|entry| {
                json!({
                    "manifest_id": entry.manifest_id,
                    "date": entry.date,
                    "branch": entry.branch,
                    "size_mb": entry.size_mb,
                    "source": entry.source,
                })
            })
            .collect();
        depots.insert(depot_id.clone(), Value::Array(list));
    }
    let document = json!({"version": 1, "app_id": app_id, "depots": depots});
    std::fs::write(
        depot_cache_path(dir, app_id),
        serde_json::to_string_pretty(&document).unwrap_or_else(|_| "{}".to_string()),
    )
}

/// Loads the GitHub mirror tree, fetching it when the cache is missing or stale.
pub fn fetch_mirror_tree(
    http: &dyn HttpClient,
    cache_dir: &Path,
    now: u64,
    log: &dyn Fn(&str),
) -> Vec<Value> {
    let cache_path = mirror_tree_cache_path(cache_dir);
    let cached = read_json_file(&cache_path);
    if let Some(cached) = &cached
        && let Some(tree) = cached.get("tree").and_then(Value::as_array)
        && now.saturating_sub(cached.get("ts").and_then(Value::as_u64).unwrap_or(0)) < TREE_TTL
    {
        log(&format!(
            "[depot-history] Mirror tree loaded from disk ({} items)",
            tree.len()
        ));
        return tree.clone();
    }
    let mut request = HttpRequest::get(mirror_tree_url())
        .header("Accept", "application/vnd.github.v3+json")
        .timeout_ms(30_000);
    for key in ["GITHUB_TOKEN", "GH_TOKEN"] {
        if let Ok(token) = std::env::var(key)
            && !token.is_empty()
        {
            request = request.header("Authorization", format!("Bearer {token}"));
            break;
        }
    }
    match http.send(&request) {
        Ok(response) if response.is_success() => {
            if let Some(value) = response.json()
                && let Some(tree) = value.get("tree").and_then(Value::as_array)
            {
                let document = json!({"ts": now, "tree": tree});
                if std::fs::create_dir_all(cache_dir).is_ok() {
                    let _ = std::fs::write(
                        &cache_path,
                        serde_json::to_string(&document).unwrap_or_else(|_| "{}".to_string()),
                    );
                }
                log(&format!(
                    "[depot-history] Mirror tree fetched ({} items)",
                    tree.len()
                ));
                return tree.clone();
            }
            log("[depot-history] Mirror tree response had no tree array");
        }
        Ok(response) => {
            log(&format!(
                "[depot-history] Mirror tree fetch returned HTTP {}",
                response.status
            ));
        }
        Err(err) => {
            log(&format!("[depot-history] Mirror tree fetch failed: {err}"));
        }
    }
    cached
        .and_then(|value| value.get("tree").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

/// Loads cached commit dates for mirror files.
pub fn load_github_dates(cache_dir: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(value) = read_json_file(&github_dates_cache_path(cache_dir))
        && let Some(map) = value.as_object()
    {
        for (name, date) in map {
            if let Some(text) = date.as_str() {
                out.insert(name.clone(), text.to_string());
            }
        }
    }
    out
}

/// Saves the GitHub file-date cache.
pub fn save_github_dates(
    cache_dir: &Path,
    dates: &BTreeMap<String, String>,
) -> std::io::Result<()> {
    std::fs::create_dir_all(cache_dir)?;
    std::fs::write(
        github_dates_cache_path(cache_dir),
        serde_json::to_string(dates).unwrap_or_else(|_| "{}".to_string()),
    )
}

/// Resolves the commit date of a mirror file, using the on-disk date cache.
pub fn fetch_file_date(
    http: &dyn HttpClient,
    cache_dir: &Path,
    filename: &str,
    log: &dyn Fn(&str),
) -> String {
    let mut dates = load_github_dates(cache_dir);
    if let Some(date) = dates.get(filename) {
        return date.clone();
    }
    let request = HttpRequest::get(mirror_file_commits_url(filename))
        .header("Accept", "application/vnd.github.v3+json")
        .timeout_ms(12_000);
    let date = match http.send(&request) {
        Ok(response) if response.is_success() => response
            .json()
            .and_then(|value| {
                value
                    .as_array()
                    .and_then(|items| items.first())
                    .and_then(|item| item.get("commit"))
                    .and_then(|commit| commit.get("committer"))
                    .and_then(|committer| committer.get("date"))
                    .and_then(Value::as_str)
                    .map(|raw| raw.chars().take(10).collect::<String>())
            })
            .unwrap_or_else(|| "N/A".to_string()),
        Ok(response) => {
            log(&format!(
                "[depot-history] Date fetch for {filename} returned HTTP {}",
                response.status
            ));
            "N/A".to_string()
        }
        Err(err) => {
            log(&format!(
                "[depot-history] Date fetch failed for {filename}: {err}"
            ));
            "N/A".to_string()
        }
    };
    if date != "N/A" {
        dates.insert(filename.to_string(), date.clone());
        if let Err(err) = save_github_dates(cache_dir, &dates) {
            log(&format!(
                "[depot-history] dates cache save error for {filename}: {err}"
            ));
        }
    }
    date
}

/// One historical manifest row.
#[derive(Debug, Clone, PartialEq)]
pub struct ManifestEntry {
    /// Manifest GID.
    pub manifest_id: String,
    /// ISO date (`YYYY-MM-DD`) or a token like `N/A`.
    pub date: String,
    /// Branch name (`public`, `beta`, ...).
    pub branch: String,
    /// Size in MB when known.
    pub size_mb: f64,
    /// Where the entry came from (`SteamDB`, `Mirror`, `Steam CM`, ...).
    pub source: String,
}

impl ManifestEntry {
    /// Predecessor `__str__` format.
    pub fn display(&self) -> String {
        let size_str = if self.size_mb != 0.0 {
            format!("  ({:.0} MB)", self.size_mb)
        } else {
            String::new()
        };
        format!(
            "{}  —  {}  [{}]{}",
            self.date, self.manifest_id, self.branch, size_str
        )
    }
}

/// A logical game version: every depot belonging to one
/// `(date, branch, source)` bucket.
#[derive(Debug, Clone, PartialEq)]
pub struct VersionGroup {
    /// Human-readable header line.
    pub label: String,
    /// ISO date, `0000-00-00` for unknown, zero-padded GID otherwise.
    pub date: String,
    /// Branch name.
    pub branch: String,
    /// Source label.
    pub source: String,
    /// `(depot_id, manifest_id)` pairs in display order.
    pub entries: Vec<(String, String)>,
    /// Depot id -> entry metadata.
    pub entry_map: BTreeMap<String, ManifestEntry>,
    /// SteamDB build id resolved for the group date, empty when unknown.
    pub build_id: String,
}

/// True when `date` starts with `YYYY-MM-DD`.
pub fn is_real_date(date: &str) -> bool {
    ISO_PREFIX_RE.is_match(date)
}

/// Parses `8 May 2023` -> `2023-05-08`, empty string on failure.
pub fn parse_text_date(text: &str) -> String {
    let trimmed = text.trim();
    let Some(captures) = TEXT_DATE_RE.captures(trimmed) else {
        return String::new();
    };
    let (Some(day), Some(month_name), Some(year)) =
        (captures.get(1), captures.get(2), captures.get(3))
    else {
        return String::new();
    };
    let lower = month_name.as_str().to_lowercase();
    let Some((_, month)) = MONTHS_FULL.iter().find(|(name, _)| *name == lower) else {
        return String::new();
    };
    let Ok(day_number) = day.as_str().parse::<u32>() else {
        return String::new();
    };
    format!("{}-{month}-{day_number:02}", year.as_str())
}

/// True for empty input or a Cloudflare challenge page.
pub fn is_cf_challenge(html: &str) -> bool {
    if html.is_empty() {
        return true;
    }
    let lower = html.to_lowercase();
    CF_MARKERS.iter().any(|marker| lower.contains(marker))
}

/// Depot ids referenced by `/depot/<id>` links on an app depots page.
pub fn parse_steamdb_app_depots(html: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut depot_ids = Vec::new();
    for captures in DEPOT_LINK_RE.captures_iter(html) {
        if let Some(id) = captures.get(1) {
            let id = id.as_str().to_string();
            if seen.insert(id.clone()) {
                depot_ids.push(id);
            }
        }
    }
    depot_ids
}

/// Groups mirror tree `path` entries (`<depot>_<gid>.manifest`) by depot id.
pub fn build_tree_map(tree: &[Value]) -> BTreeMap<String, Vec<String>> {
    let mut result: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for item in tree {
        let Some(path) = item.get("path").and_then(Value::as_str) else {
            continue;
        };
        let Some(captures) = TREE_PATH_RE.captures(path) else {
            continue;
        };
        if let (Some(depot), Some(gid)) = (captures.get(1), captures.get(2)) {
            result
                .entry(depot.as_str().to_string())
                .or_default()
                .push(gid.as_str().to_string());
        }
    }
    result
}

/// Parses the SteamDB PatchnotesRSS feed into `{date: build_id}`.
pub fn parse_patchnotes_rss(xml_text: &str) -> BTreeMap<String, String> {
    let mut build_ids = BTreeMap::new();
    for item in ITEM_RE.captures_iter(xml_text) {
        let Some(item) = item.get(1) else {
            continue;
        };
        let item = item.as_str();
        let Some(link) = tag_text(LINK_RE.captures(item)) else {
            continue;
        };
        let Some(pub_date) = tag_text(PUBDATE_RE.captures(item)) else {
            continue;
        };
        let build_id = PATCHNOTES_LINK_RE
            .captures(&link)
            .and_then(|captures| captures.get(1).map(|m| m.as_str().to_string()))
            .or_else(|| {
                tag_text(TITLE_RE.captures(item)).and_then(|title| {
                    BUILD_TITLE_RE
                        .captures(&title)
                        .and_then(|captures| captures.get(1).map(|m| m.as_str().to_string()))
                })
            });
        let Some(build_id) = build_id else {
            continue;
        };
        let Some(date) = rfc822_date(&pub_date) else {
            continue;
        };
        build_ids.entry(date).or_insert(build_id);
    }
    build_ids
}

/// Parses a SteamDB patchnotes table into `{date: build_id}`.
pub fn parse_steamdb_patchnotes(html: &str) -> BTreeMap<String, String> {
    let mut build_ids = BTreeMap::new();
    let Some(table) = TABLE_RE
        .captures_iter(html)
        .map(|captures| captures.get(1).map(|m| m.as_str()).unwrap_or(""))
        .find(|table| {
            TH_TD_RE.captures_iter(table).any(|cell| {
                cell.get(1).is_some_and(|text| {
                    strip_tags(text.as_str())
                        .to_lowercase()
                        .replace(' ', "")
                        .contains("buildid")
                })
            })
        })
    else {
        return build_ids;
    };
    for row in ROW_RE
        .captures_iter(table)
        .filter_map(|captures| captures.get(1).map(|m| m.as_str()))
    {
        let cells: Vec<String> = TD_RE
            .find_iter(row)
            .map(|matched| matched.as_str().to_string())
            .collect();
        if cells.len() < 2 {
            continue;
        }
        let mut date = String::new();
        let mut build_id = String::new();
        for cell in &cells {
            let text = strip_tags(cell);
            if date.is_empty()
                && let Some(found) = attr_date(cell)
            {
                date = found;
            }
            if date.is_empty() {
                let parsed = parse_text_date(&text);
                if !parsed.is_empty() {
                    date = parsed;
                }
            }
            if build_id.is_empty() && text.len() >= 7 && is_digits(&text) {
                build_id = text;
            }
        }
        if !date.is_empty() && !build_id.is_empty() {
            build_ids.entry(date).or_insert(build_id);
        }
    }
    build_ids
}

/// Parses the SteamDB depot/manifests table into deduplicated entries.
pub fn parse_steamdb_html(html: &str) -> Vec<ManifestEntry> {
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    for table in TABLE_RE
        .captures_iter(html)
        .filter_map(|captures| captures.get(1).map(|m| m.as_str()))
    {
        for row in ROW_RE
            .captures_iter(table)
            .filter_map(|captures| captures.get(1).map(|m| m.as_str()))
        {
            let cells: Vec<String> = TD_RE
                .find_iter(row)
                .map(|matched| matched.as_str().to_string())
                .collect();
            if cells.len() < 2 {
                continue;
            }
            let manifest_id = cells
                .iter()
                .map(|cell| strip_tags(cell))
                .find(|text| text.len() >= 15 && is_digits(text));
            let Some(manifest_id) = manifest_id else {
                continue;
            };
            let mut date = "unknown".to_string();
            for cell in &cells {
                if let Some(found) = attr_date(cell) {
                    date = found;
                    break;
                }
            }
            let mut branch = "public".to_string();
            for cell in &cells {
                let lower = strip_tags(cell).to_lowercase();
                if BRANCH_WORDS.contains(&lower.as_str()) {
                    branch = lower;
                    break;
                }
            }
            if !seen.insert(manifest_id.clone()) {
                continue;
            }
            entries.push(ManifestEntry {
                manifest_id,
                date,
                branch,
                size_mb: 0.0,
                source: "SteamDB".to_string(),
            });
        }
    }
    entries
}

/// Groups depot history entries into version groups, newest first.
pub fn group_by_version(
    depot_history: &BTreeMap<String, Vec<ManifestEntry>>,
    build_ids: Option<&BTreeMap<String, String>>,
) -> Vec<VersionGroup> {
    let find_bid = |date_str: &str| -> String {
        let Some(map) = build_ids else {
            return String::new();
        };
        if date_str == "__archive__" {
            return String::new();
        }
        if let Some(bid) = map.get(date_str) {
            return bid.clone();
        }
        let Some(target) = parse_iso_days(date_str) else {
            return String::new();
        };
        let mut best_bid = String::new();
        let mut best_delta = 4;
        for (bd_str, bid) in map {
            let Some(bd) = parse_iso_days(bd_str) else {
                continue;
            };
            let delta = (target - bd).abs();
            if delta < best_delta {
                best_delta = delta;
                best_bid = bid.clone();
            }
        }
        best_bid
    };

    let dated_gids: BTreeSet<&str> = depot_history
        .values()
        .flat_map(|entries| entries.iter())
        .filter(|entry| is_real_date(&entry.date))
        .map(|entry| entry.manifest_id.as_str())
        .collect();

    struct Bucket {
        date: String,
        branch: String,
        source: String,
        items: Vec<(String, ManifestEntry)>,
    }
    let mut buckets: Vec<Bucket> = Vec::new();
    for (depot_id, entries) in depot_history {
        for entry in entries {
            let bucket_date = if is_real_date(&entry.date) {
                entry.date.clone()
            } else if dated_gids.contains(entry.manifest_id.as_str()) {
                continue;
            } else if is_digits(&entry.manifest_id) {
                let trimmed = entry.manifest_id.trim_start_matches('0');
                let trimmed = if trimmed.is_empty() { "0" } else { trimmed };
                format!("__gid__{trimmed:0>30}")
            } else {
                "__archive__".to_string()
            };
            if let Some(bucket) = buckets.iter_mut().find(|bucket| {
                bucket.date == bucket_date
                    && bucket.branch == entry.branch
                    && bucket.source == entry.source
            }) {
                bucket.items.push((depot_id.clone(), entry.clone()));
            } else {
                buckets.push(Bucket {
                    date: bucket_date,
                    branch: entry.branch.clone(),
                    source: entry.source.clone(),
                    items: vec![(depot_id.clone(), entry.clone())],
                });
            }
        }
    }

    let mut groups: Vec<VersionGroup> = Vec::new();
    for bucket in buckets {
        let unique_depots: BTreeSet<&str> = bucket
            .items
            .iter()
            .map(|(depot_id, _)| depot_id.as_str())
            .collect();
        let depot_word = if unique_depots.len() == 1 {
            "depot"
        } else {
            "depots"
        };
        let (mut label, sort_date) = if bucket.date == "__archive__" {
            (
                format!(
                    "Unknown date  —  {}  —  {}  ({} {depot_word})",
                    bucket.branch,
                    bucket.source,
                    unique_depots.len()
                ),
                "0000-00-00".to_string(),
            )
        } else if let Some(padded) = bucket.date.strip_prefix("__gid__") {
            let gid_txt = padded.trim_start_matches('0');
            let gid_txt = if gid_txt.is_empty() { "0" } else { gid_txt };
            let short = &gid_txt[..gid_txt.len().min(6)];
            (
                format!(
                    "Archived  —  {}  —  {}  (GID {short})",
                    bucket.branch, bucket.source
                ),
                padded.to_string(),
            )
        } else {
            (
                format!(
                    "{}  —  {}  —  {}  ({} {depot_word})",
                    bucket.date,
                    bucket.branch,
                    bucket.source,
                    unique_depots.len()
                ),
                bucket.date.clone(),
            )
        };
        let mut entry_map = BTreeMap::new();
        let mut entries_list = Vec::new();
        let mut seen_pairs: BTreeSet<(String, String)> = BTreeSet::new();
        for (depot_id, entry) in bucket.items {
            let pair = (depot_id.clone(), entry.manifest_id.clone());
            if seen_pairs.insert(pair.clone()) {
                entries_list.push(pair);
                entry_map.insert(depot_id, entry);
            }
        }
        let bid = find_bid(&bucket.date);
        if !bid.is_empty() {
            label.push_str(&format!("  —  Build {bid}"));
        }
        groups.push(VersionGroup {
            label,
            date: sort_date,
            branch: bucket.branch,
            source: bucket.source,
            entries: entries_list,
            entry_map,
            build_id: bid,
        });
    }

    groups.sort_by(|a, b| {
        let key = |group: &VersionGroup| {
            format!(
                "{}{}",
                if group.date.len() == 10 { "1" } else { "0" },
                group.date
            )
        };
        key(b).cmp(&key(a))
    });

    for group in &mut groups {
        for index in 0..group.entries.len() {
            if !group.entries[index].1.is_empty() {
                continue;
            }
            let depot_id = group.entries[index].0.clone();
            let Some(all_hist) = depot_history.get(&depot_id) else {
                continue;
            };
            let dated_le: Vec<&ManifestEntry> = all_hist
                .iter()
                .filter(|entry| {
                    !entry.manifest_id.is_empty()
                        && entry.source != "Steam CM"
                        && is_real_date(&entry.date)
                        && entry.date.as_str() <= group.date.as_str()
                })
                .collect();
            let best: Option<ManifestEntry> =
                if let Some(best_ref) = dated_le.iter().max_by(|a, b| a.date.cmp(&b.date)) {
                    Some((*best_ref).clone())
                } else {
                    let non_cm_nd: Vec<&ManifestEntry> = all_hist
                        .iter()
                        .filter(|entry| {
                            !entry.manifest_id.is_empty()
                                && entry.source != "Steam CM"
                                && !is_real_date(&entry.date)
                        })
                        .collect();
                    if let Some(first) = non_cm_nd.first() {
                        Some((*first).clone())
                    } else {
                        let non_cm_d: Vec<&ManifestEntry> = all_hist
                            .iter()
                            .filter(|entry| {
                                !entry.manifest_id.is_empty()
                                    && entry.source != "Steam CM"
                                    && is_real_date(&entry.date)
                            })
                            .collect();
                        if let Some(oldest) = non_cm_d.iter().min_by(|a, b| a.date.cmp(&b.date)) {
                            Some((*oldest).clone())
                        } else {
                            all_hist
                                .iter()
                                .find(|entry| {
                                    !entry.manifest_id.is_empty() && entry.source == "Steam CM"
                                })
                                .cloned()
                        }
                    }
                };
            if let Some(best) = best {
                group.entries[index].1 = best.manifest_id.clone();
                group.entry_map.insert(depot_id, best);
            }
        }
    }

    let all_depot_ids: Vec<String> = depot_history.keys().cloned().collect();
    for group in &mut groups {
        if group.date == "0000-00-00" || group.source == "Steam CM" {
            continue;
        }
        let in_group: BTreeSet<String> = group
            .entries
            .iter()
            .map(|(depot_id, _)| depot_id.clone())
            .collect();
        let mut added = 0;
        for depot_id in &all_depot_ids {
            if in_group.contains(depot_id) {
                continue;
            }
            let Some(depot_entries) = depot_history.get(depot_id) else {
                continue;
            };
            let dated_non_cm: Vec<&ManifestEntry> = depot_entries
                .iter()
                .filter(|entry| {
                    !entry.manifest_id.is_empty()
                        && entry.source != "Steam CM"
                        && is_real_date(&entry.date)
                })
                .collect();
            if !dated_non_cm.is_empty()
                && dated_non_cm
                    .iter()
                    .all(|entry| entry.date.as_str() > group.date.as_str())
            {
                continue;
            }
            let candidates: Vec<&ManifestEntry> = dated_non_cm
                .iter()
                .copied()
                .filter(|entry| entry.date.as_str() <= group.date.as_str())
                .collect();
            let best: Option<ManifestEntry> = if let Some(best_ref) =
                candidates.iter().max_by(|a, b| a.date.cmp(&b.date))
            {
                Some((*best_ref).clone())
            } else {
                let non_dated: Vec<&ManifestEntry> = depot_entries
                    .iter()
                    .filter(|entry| entry.source != "Steam CM" && !is_real_date(&entry.date))
                    .collect();
                if let Some(first) = non_dated.first() {
                    Some((*first).clone())
                } else if depot_entries.is_empty() {
                    None
                } else {
                    let cm_fb = depot_entries
                        .iter()
                        .find(|entry| !entry.manifest_id.is_empty() && entry.source == "Steam CM")
                        .cloned();
                    Some(cm_fb.unwrap_or_else(|| ManifestEntry {
                        manifest_id: String::new(),
                        date: String::new(),
                        branch: group.branch.clone(),
                        size_mb: 0.0,
                        source: String::new(),
                    }))
                }
            };
            let Some(best) = best else {
                continue;
            };
            let pair = (depot_id.clone(), best.manifest_id.clone());
            if !group.entries.contains(&pair) {
                group.entries.push(pair);
                group.entry_map.insert(depot_id.clone(), best);
                added += 1;
            }
        }
        if added > 0 {
            let unique_depots: BTreeSet<&str> = group
                .entries
                .iter()
                .map(|(depot_id, _)| depot_id.as_str())
                .collect();
            let depot_word = if unique_depots.len() == 1 {
                "depot"
            } else {
                "depots"
            };
            let bid_suffix = if group.build_id.is_empty() {
                String::new()
            } else {
                format!("  —  Build {}", group.build_id)
            };
            let source = group.source.clone();
            let branch = group.branch.clone();
            group.label = format!(
                "{}  —  {branch}  —  {source}  ({} {depot_word}){bid_suffix}",
                group.date,
                unique_depots.len()
            );
        }
    }

    groups
}

/// Entries whose date starts with `target_date`.
pub fn get_manifests_for_date(entries: &[ManifestEntry], target_date: &str) -> Vec<ManifestEntry> {
    entries
        .iter()
        .filter(|entry| entry.date.starts_with(target_date))
        .cloned()
        .collect()
}

fn tag_text(captures: Option<regex::Captures<'_>>) -> Option<String> {
    let captures = captures?;
    let raw = captures.get(1)?.as_str();
    Some(
        html_escape::decode_html_entities(&strip_tags(raw))
            .trim()
            .to_string(),
    )
}

fn strip_tags(fragment: &str) -> String {
    let without_tags = TAGS_RE.replace_all(fragment, "");
    html_escape::decode_html_entities(&without_tags).to_string()
}

fn attr_date(fragment: &str) -> Option<String> {
    for captures in ATTR_DATE_RE.captures_iter(fragment) {
        if let Some(value) = captures.get(1) {
            let value = value.as_str();
            if is_real_date(value) {
                return Some(value[..10].to_string());
            }
        }
    }
    None
}

fn rfc822_date(raw: &str) -> Option<String> {
    let captures = RFC822_DATE_RE.captures(raw)?;
    let day = captures.get(1)?.as_str();
    let month_abbr = captures.get(2)?.as_str();
    let year = captures.get(3)?.as_str();
    let (_, month) = MONTHS_ABBR.iter().find(|(name, _)| *name == month_abbr)?;
    let day_number = day.parse::<u32>().ok()?;
    Some(format!("{year}-{month}-{day_number:02}"))
}

fn is_digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn parse_iso_days(date: &str) -> Option<i64> {
    if date.len() < 10 {
        return None;
    }
    let year: i64 = date.get(0..4)?.parse().ok()?;
    let month: i64 = date.get(5..7)?.parse().ok()?;
    let day: i64 = date.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(days_from_civil(year, month, day))
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let shifted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}
