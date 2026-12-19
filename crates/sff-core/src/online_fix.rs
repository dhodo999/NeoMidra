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

//! Online-Fix.me page discovery.
//!
//! Port of `sff/game/online_fix.py`: game URL normalization, search-result
//! link extraction, title scoring (difflib `SequenceMatcher` ratio
//! re-implemented), direct search plus Google/Bing fallback behind
//! [`HttpClient`], the once-only migration notice flag, archiver detection,
//! the Multiplayer Fix search/open flow, and backed-up archive extraction.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::http::{HttpClient, HttpRequest};
use crate::settings::SettingsStore;

/// Official Online-Fix site.
pub const ONLINE_FIX_BASE_URL: &str = "https://online-fix.me";
/// Official Online-Fix Discord invite.
pub const ONLINE_FIX_DISCORD: &str = "https://discord.gg/ZJx6seG";
/// Settings key marking the new-system notice as shown.
pub const NEW_SYSTEM_SHOWN_SETTING: &str = "online_fix_new_system_shown";
/// Browser user agent sent with search requests.
pub const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125.0 Safari/537.36";

/// Finds an archive extractor for the current platform: `("winrar"|"7z", path)`.
pub fn detect_archiver() -> (Option<&'static str>, Option<PathBuf>) {
    #[cfg(windows)]
    let is_windows = true;
    #[cfg(not(windows))]
    let is_windows = false;
    let exists = |path: &str| std::path::Path::new(path).exists();
    detect_archiver_with(&which, &exists, is_windows)
}

/// Testable core of [`detect_archiver`].
pub fn detect_archiver_with(
    which: &dyn Fn(&str) -> Option<PathBuf>,
    exists: &dyn Fn(&str) -> bool,
    is_windows: bool,
) -> (Option<&'static str>, Option<PathBuf>) {
    if is_windows {
        let winrar_candidates = [
            which("winrar"),
            Some(PathBuf::from(r"C:\Program Files\WinRAR\winrar.exe")),
            Some(PathBuf::from(r"C:\Program Files (x86)\WinRAR\winrar.exe")),
        ];
        for candidate in winrar_candidates.into_iter().flatten() {
            if exists(&candidate.to_string_lossy()) {
                return (Some("winrar"), Some(candidate));
            }
        }
        let seven_zip_candidates = [
            which("7z"),
            Some(PathBuf::from(r"C:\Program Files\7-Zip\7z.exe")),
            Some(PathBuf::from(r"C:\Program Files (x86)\7-Zip\7z.exe")),
        ];
        for candidate in seven_zip_candidates.into_iter().flatten() {
            if exists(&candidate.to_string_lossy()) {
                return (Some("7z"), Some(candidate));
            }
        }
        return (None, None);
    }
    for name in ["7z", "7zz", "7zip"] {
        if let Some(path) = which(name) {
            return (Some("7z"), Some(path));
        }
    }
    if let Some(path) = which("unrar") {
        return (Some("winrar"), Some(path));
    }
    (None, None)
}

/// Minimal `which`: looks for an executable on `PATH`.
pub fn which(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let extensions: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    for dir in std::env::split_paths(&path_var) {
        for extension in extensions {
            let candidate = dir.join(format!("{name}{extension}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Percent-decodes `input`; `+` becomes a space when `plus_as_space` is set.
pub fn percent_decode(input: &str, plus_as_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
        {
            out.push((high << 4) | low);
            index += 3;
            continue;
        }
        if byte == b'+' && plus_as_space {
            out.push(b' ');
        } else {
            out.push(byte);
        }
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Python `urllib.parse.quote` with the default `safe="/"`.
pub fn quote(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for byte in input.bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b'~' | b'/');
        if keep {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0F) as usize] as char);
        }
    }
    out
}

fn form_query_value(query: &str, wanted_key: &str) -> Option<String> {
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if percent_decode(key, true) == wanted_key {
            return Some(percent_decode(value, true));
        }
    }
    None
}

/// Normalizes a search-result link to a canonical Online-Fix game URL, or an
/// empty string when it is not one.
pub fn online_fix_game_url(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let mut url = raw.trim().to_string();
    if url.starts_with("/url?") {
        let query = url.split_once('?').map(|(_, query)| query).unwrap_or("");
        url = form_query_value(query, "q").unwrap_or_default();
    }
    let url = percent_decode(&url, false);
    if !url.to_lowercase().contains("online-fix.me/games/") {
        return String::new();
    }
    let trimmed = url
        .split("&sa=")
        .next()
        .unwrap_or("")
        .split("&ved=")
        .next()
        .unwrap_or("")
        .to_string();
    let protocol_relative = trimmed.starts_with("//");
    let parse_target = if protocol_relative {
        format!("https:{trimmed}")
    } else {
        trimmed.clone()
    };
    let Ok(parsed) = url::Url::parse(&parse_target) else {
        return String::new();
    };
    let Some(host) = parsed.host_str() else {
        return String::new();
    };
    if host.is_empty() || !host.to_lowercase().ends_with("online-fix.me") {
        return String::new();
    }
    if !parsed.path().starts_with("/games/") {
        return String::new();
    }
    let scheme = if protocol_relative || parsed.scheme().is_empty() {
        "https"
    } else {
        parsed.scheme()
    };
    let netloc = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    };
    format!("{scheme}://{netloc}{}", parsed.path())
}

fn href_regex() -> Option<&'static regex::Regex> {
    static RE: OnceLock<Option<regex::Regex>> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r#"(?i)href=["']([^"']+)["']"#).ok())
        .as_ref()
}

/// Extracts unique Online-Fix game URLs from `href` attributes in `html`.
pub fn extract_search_urls(html: &str) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    let Some(regex) = href_regex() else {
        return urls;
    };
    for capture in regex.captures_iter(html) {
        let Some(raw) = capture.get(1) else {
            continue;
        };
        let url = online_fix_game_url(raw.as_str());
        if !url.is_empty() && !urls.contains(&url) {
            urls.push(url);
        }
    }
    urls
}

/// Lowercases and collapses every non-alphanumeric run to a single space.
pub fn norm_title(text: &str) -> String {
    let mut out = String::new();
    let mut in_gap = false;
    for ch in text.to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            if in_gap && !out.is_empty() {
                out.push(' ');
            }
            in_gap = false;
            out.push(ch);
        } else {
            in_gap = true;
        }
    }
    out
}

fn longest_match(a: &[char], b: &[char]) -> (usize, usize, usize) {
    let mut best = (0usize, 0usize, 0usize);
    let mut previous = vec![0usize; b.len() + 1];
    for (i, a_char) in a.iter().enumerate() {
        let mut current = vec![0usize; b.len() + 1];
        for (j, b_char) in b.iter().enumerate() {
            if a_char == b_char {
                let length = previous[j] + 1;
                current[j + 1] = length;
                if length > best.2 {
                    best = (i + 1 - length, j + 1 - length, length);
                }
            }
        }
        previous = current;
    }
    best
}

fn matching_chars(a: &[char], b: &[char]) -> usize {
    let (i, j, size) = longest_match(a, b);
    if size == 0 {
        return 0;
    }
    size + matching_chars(&a[..i], &b[..j]) + matching_chars(&a[i + size..], &b[j + size..])
}

fn sequence_ratio(a: &str, b: &str) -> f64 {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let total = a_chars.len() + b_chars.len();
    if total == 0 {
        return 1.0;
    }
    2.0 * matching_chars(&a_chars, &b_chars) as f64 / total as f64
}

/// Similarity score of a candidate page against the wanted game name.
pub fn score_result(game_name: &str, text: &str, href: &str) -> f64 {
    let want = norm_title(game_name);
    let decoded_href = percent_decode(href, false);
    let hay = norm_title(&format!("{text} {decoded_href}"));
    if want.is_empty() || hay.is_empty() {
        return 0.0;
    }
    let tokens: Vec<&str> = want.split(' ').filter(|token| token.len() > 1).collect();
    let token_hits = tokens.iter().filter(|token| hay.contains(**token)).count();
    let ratio = sequence_ratio(&want, &hay);
    let coverage = token_hits as f64 / tokens.len().max(1) as f64;
    let compact_want: String = want.chars().filter(|ch| *ch != ' ').collect();
    let compact_hay: String = hay.chars().filter(|ch| *ch != ' ').collect();
    let compact_hit = if !compact_want.is_empty() && compact_hay.contains(&compact_want) {
        1.0
    } else {
        0.0
    };
    ratio.max(coverage).max(compact_hit)
}

/// Direct search URL on online-fix.me.
pub fn direct_search_url(game_name: &str) -> String {
    format!(
        "{ONLINE_FIX_BASE_URL}/index.php?do=search&subaction=search&story={}",
        quote(game_name)
    )
}

/// Google and Bing site-search URLs used as fallback.
pub fn discovery_search_urls(game_name: &str) -> [String; 2] {
    let encoded = quote(&format!(
        "site:online-fix.me/games {game_name} online fix me"
    ));
    [
        format!("https://www.google.com/search?q={encoded}"),
        format!("https://www.bing.com/search?q={encoded}"),
    ]
}

fn best_match_url(game_name: &str, html: &str) -> String {
    let mut best_url = String::new();
    let mut best_score = 0.0_f64;
    for candidate in extract_search_urls(html) {
        let score = score_result(game_name, &candidate, &candidate);
        if score > best_score {
            best_score = score;
            best_url = candidate;
        }
    }
    if !best_url.is_empty() && best_score >= 0.6 {
        best_url
    } else {
        String::new()
    }
}

/// Searches online-fix.me directly; returns the best URL scoring at least 0.6.
pub fn search_online_fix_direct_with(http: &dyn HttpClient, game_name: &str) -> String {
    let request = HttpRequest::get(direct_search_url(game_name))
        .header("User-Agent", BROWSER_USER_AGENT)
        .timeout_ms(15_000);
    let Ok(response) = http.send(&request) else {
        return String::new();
    };
    if response.status >= 400 {
        return String::new();
    }
    let html = String::from_utf8_lossy(&response.body);
    best_match_url(game_name, &html)
}

/// Falls back to Google then Bing site search; returns the best URL scoring at
/// least 0.6.
pub fn discover_online_fix_page_with(http: &dyn HttpClient, game_name: &str) -> String {
    let mut best_url = String::new();
    let mut best_score = 0.0_f64;
    for url in discovery_search_urls(game_name) {
        let request = HttpRequest::get(url)
            .header("User-Agent", BROWSER_USER_AGENT)
            .header("Accept-Language", "en-US,en;q=0.9")
            .timeout_ms(12_000);
        let Ok(response) = http.send(&request) else {
            continue;
        };
        if response.status >= 400 {
            continue;
        }
        let html = String::from_utf8_lossy(&response.body);
        for candidate in extract_search_urls(&html) {
            let score = score_result(game_name, &candidate, &candidate);
            if score > best_score {
                best_score = score;
                best_url = candidate.clone();
            }
        }
    }
    if !best_url.is_empty() && best_score >= 0.6 {
        best_url
    } else {
        String::new()
    }
}

fn value_is_truthy(value: &rmpv::Value) -> bool {
    match value {
        rmpv::Value::Boolean(flag) => *flag,
        other => other
            .as_str()
            .map(|text| {
                matches!(
                    text.trim().to_lowercase().as_str(),
                    "1" | "true" | "yes" | "on"
                )
            })
            .unwrap_or(false),
    }
}

/// True until the one-time new-system notice has been marked as shown.
pub fn should_show_new_system_message(settings: &SettingsStore) -> bool {
    match settings.get(NEW_SYSTEM_SHOWN_SETTING).ok().flatten() {
        Some(value) => !value_is_truthy(&value),
        None => true,
    }
}

/// Marks the new-system notice as shown.
pub fn mark_new_system_message_shown(settings: &SettingsStore) {
    let _ = settings.set(NEW_SYSTEM_SHOWN_SETTING, rmpv::Value::Boolean(true));
}

/// One-time notice text shown before the first Multiplayer Fix run.
const NEW_SYSTEM_MESSAGE: [&str; 29] = [
    "",
    "============================================================",
    " Online-Fix system changed",
    "============================================================",
    "",
    "The old automatic Online-Fix download system has been removed. This",
    "does NOT mean LC Online-Fix was removed or broken.",
    "",
    "You should always try LC Online-Fix first.",
    "",
    "How to use this now:",
    "",
    "1. Select or search for your game in SteaMidra.",
    "2. Try LC Online-Fix on the game first.",
    "3. If LC Online-Fix does not work for that game, SteaMidra can help",
    "   search/open the correct Online-Fix page for you.",
    "4. After the Online-Fix page opens, read and follow their official",
    "   guide manually.",
    "5. Make sure your game version and platform match what the Online-Fix",
    "   guide says.",
    "",
    "This change was made because I do not want SteaMidra to automatically",
    "download Online-Fix files or cause extra problems for Online-Fix.",
    "SteaMidra will only help you find/open the page, then you follow their",
    "guide yourself.",
    "",
    "Official Online-Fix website:",
    "  https://online-fix.me",
    "",
];

fn show_new_system_message(settings: &SettingsStore, print_fn: &dyn Fn(&str)) {
    if !should_show_new_system_message(settings) {
        return;
    }
    for line in NEW_SYSTEM_MESSAGE {
        print_fn(line);
    }
    print_fn("Online-Fix Discord:");
    print_fn(&format!("  {ONLINE_FIX_DISCORD}"));
    print_fn("");
    print_fn("This message is only shown once.");
    print_fn("");
    mark_new_system_message_shown(settings);
}

/// Injectable environment for [`apply_multiplayer_fix`].
pub struct MultiplayerFixContext<'a> {
    /// HTTP client used for search requests.
    pub http: &'a dyn HttpClient,
    /// Settings store holding the one-time notice flag.
    pub settings: &'a SettingsStore,
    /// Opens a URL in the user's browser.
    pub open_browser: &'a dyn Fn(&str) -> Result<(), String>,
    /// User-facing output.
    pub print_fn: &'a dyn Fn(&str),
}

fn open_fix_url(ctx: &MultiplayerFixContext<'_>, url: &str) {
    (ctx.print_fn)(&format!("Opening: {url}"));
    if let Err(err) = (ctx.open_browser)(url) {
        (ctx.print_fn)(&format!("  [!] Could not open browser: {err}"));
    }
}

/// Searches Online-Fix and opens the matching page (or the main site).
pub fn apply_multiplayer_fix(game_name: &str, ctx: &MultiplayerFixContext<'_>) -> bool {
    show_new_system_message(ctx.settings, ctx.print_fn);
    (ctx.print_fn)("");
    (ctx.print_fn)("Multiplayer Fix (online-fix.me)");
    (ctx.print_fn)(&format!("Game: {game_name}"));
    (ctx.print_fn)("");
    (ctx.print_fn)("Searching online-fix.me for the game...");
    let direct = search_online_fix_direct_with(ctx.http, game_name);
    if !direct.is_empty() {
        (ctx.print_fn)(&format!("Found: {direct}"));
        open_fix_url(ctx, &direct);
        return true;
    }
    (ctx.print_fn)("Trying search engine fallback...");
    let fallback = discover_online_fix_page_with(ctx.http, game_name);
    if !fallback.is_empty() {
        (ctx.print_fn)(&format!("Found: {fallback}"));
        open_fix_url(ctx, &fallback);
        return true;
    }
    (ctx.print_fn)("Could not find a specific page. Opening the main site...");
    (ctx.print_fn)("Browse to the correct game page manually.");
    open_fix_url(ctx, ONLINE_FIX_BASE_URL);
    (ctx.print_fn)("");
    (ctx.print_fn)("Tips:");
    (ctx.print_fn)(&format!(
        "  1. Use the search on {ONLINE_FIX_BASE_URL} to find your game"
    ));
    (ctx.print_fn)("  2. Read and follow their official guide manually");
    (ctx.print_fn)(&format!(
        "  3. Join their Discord for help: {ONLINE_FIX_DISCORD}"
    ));
    true
}

/// Callback running an external archiver command.
pub type ArchiveRunner<'a> = dyn Fn(&[String]) -> Result<bool, String> + 'a;

/// Injectable environment for [`extract_archive_with_backup`].
pub struct ArchiveExtractContext<'a> {
    /// Archive file to extract.
    pub archive: &'a Path,
    /// Destination game folder.
    pub target: &'a Path,
    /// Archiver family, `"winrar"` or `"7z"`.
    pub archiver_type: &'a str,
    /// Archiver executable path.
    pub archiver_path: &'a Path,
    /// Archive password.
    pub password: &'a str,
    /// Runs the archiver command.
    pub run: &'a ArchiveRunner<'a>,
    /// User-facing output.
    pub print_fn: &'a dyn Fn(&str),
}

static EXTRACT_COUNTER: AtomicU64 = AtomicU64::new(0);

enum ExtractStage {
    Run(String),
    Install(String),
}

fn collect_archive_files(
    root: &Path,
    current: &Path,
    out: &mut Vec<(PathBuf, PathBuf)>,
) -> io::Result<()> {
    let mut entries: Vec<PathBuf> = fs::read_dir(current)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_archive_files(root, &path, out)?;
        } else if path.is_file() {
            let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            out.push((rel, path));
        }
    }
    Ok(())
}

/// Extracts `archive` into a temp dir, backs up replaced target files, moves
/// extracted files into `target`, and rolls back on failure.
pub fn extract_archive_with_backup(ctx: &ArchiveExtractContext<'_>) -> bool {
    let counter = EXTRACT_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temp_dir =
        std::env::temp_dir().join(format!("sff_ext_final_{}_{}", std::process::id(), counter));
    let _ = fs::remove_dir_all(&temp_dir);
    let result = (|| -> Result<(), ExtractStage> {
        let archive_arg = ctx.archive.display().to_string();
        let argv = if ctx.archiver_type == "winrar" {
            vec![
                ctx.archiver_path.display().to_string(),
                "x".to_string(),
                format!("-p{}", ctx.password),
                "-y".to_string(),
                archive_arg,
                format!("{}{}", temp_dir.display(), std::path::MAIN_SEPARATOR),
            ]
        } else {
            vec![
                ctx.archiver_path.display().to_string(),
                "x".to_string(),
                format!("-p{}", ctx.password),
                "-y".to_string(),
                format!("-o{}", temp_dir.display()),
                archive_arg,
            ]
        };
        match (ctx.run)(&argv) {
            Ok(true) => {}
            Ok(false) => {
                return Err(ExtractStage::Run("unknown error".to_string()));
            }
            Err(err) => return Err(ExtractStage::Run(err)),
        }
        let mut files = Vec::new();
        if let Err(err) = collect_archive_files(&temp_dir, &temp_dir, &mut files) {
            return Err(ExtractStage::Install(err.to_string()));
        }
        let mut backed_up: Vec<(PathBuf, PathBuf)> = Vec::new();
        for (rel, _) in &files {
            let dest = ctx.target.join(rel);
            if dest.is_file() {
                let mut bak_os = dest.as_os_str().to_os_string();
                bak_os.push(".bak");
                let backup = PathBuf::from(bak_os);
                if backup.exists() {
                    let _ = fs::remove_file(&backup);
                }
                if let Err(err) = fs::rename(&dest, &backup) {
                    for (orig, bak) in backed_up.iter().rev() {
                        let _ = fs::rename(bak, orig);
                    }
                    return Err(ExtractStage::Install(err.to_string()));
                }
                backed_up.push((dest, backup));
            }
        }
        let mut applied: Vec<PathBuf> = Vec::new();
        for (rel, src) in &files {
            let dest = ctx.target.join(rel);
            let step = (|| -> io::Result<()> {
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::rename(src, &dest)?;
                Ok(())
            })();
            match step {
                Ok(()) => applied.push(dest),
                Err(err) => {
                    for path in applied.iter().rev() {
                        let _ = fs::remove_file(path);
                    }
                    for (orig, bak) in backed_up.iter().rev() {
                        if orig.exists() {
                            let _ = fs::remove_file(orig);
                        }
                        let _ = fs::rename(bak, orig);
                    }
                    return Err(ExtractStage::Install(err.to_string()));
                }
            }
        }
        Ok(())
    })();
    let ok = match result {
        Ok(()) => {
            (ctx.print_fn)("\u{2713} Fix applied successfully!");
            true
        }
        Err(ExtractStage::Run(detail)) => {
            (ctx.print_fn)(&format!(
                "\u{2717} Extraction failed via {} ({}): {detail}",
                ctx.archiver_type,
                ctx.archiver_path.display()
            ));
            false
        }
        Err(ExtractStage::Install(detail)) => {
            (ctx.print_fn)(&format!(
                "\u{2717} Installation error: {detail}. Recovering..."
            ));
            false
        }
    };
    let _ = fs::remove_dir_all(&temp_dir);
    ok
}
