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

//! Linux desktop shortcut creation with Steam CDN and SteamGridDB icons,
//! ported from `sff/linux/desktop_shortcuts.py`.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat};
use regex::Regex;

use crate::http::{HttpClient, HttpRequest};

/// Steam CDN header image URL template.
pub const STEAM_CDN_HEADER: &str =
    "https://cdn.akamai.steamstatic.com/steam/apps/{appid}/header.jpg";
/// SteamGridDB API base URL.
pub const SGDB_API_BASE: &str = "https://www.steamgriddb.com/api/v2";

/// Replaces forbidden filename characters with `_`, falling back to `game`.
pub fn safe_filename(name: &str) -> String {
    let Ok(pattern) = Regex::new(r#"[<>:"/\\|?*\x00-\x1f]"#) else {
        return "game".to_string();
    };
    let replaced = pattern.replace_all(name, "_");
    let trimmed = replaced.trim();
    if trimmed.is_empty() {
        "game".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Detects the command used to launch a game via Steam on Linux.
pub fn detect_exec_cmd(home: &Path, appid: &str) -> String {
    let flatpak_dir = home
        .join(".var")
        .join("app")
        .join("com.valvesoftware.Steam");
    if flatpak_dir.exists() {
        return format!("flatpak run com.valvesoftware.Steam steam://rungameid/{appid}");
    }
    let sls = home.join(".local").join("share").join("SLSsteam");
    let sls_so = sls.join("SLSsteam.so");
    let inject_so = sls.join("library-inject.so");
    if sls_so.is_file() && inject_so.is_file() {
        let audit = format!("{}:{}", inject_so.display(), sls_so.display());
        return format!("env LD_AUDIT=\"{audit}\" steam steam://rungameid/{appid}");
    }
    format!("steam steam://rungameid/{appid}")
}

fn encode_png(image: DynamicImage) -> Option<Vec<u8>> {
    let mut cursor = Cursor::new(Vec::new());
    image.write_to(&mut cursor, ImageFormat::Png).ok()?;
    Some(cursor.into_inner())
}

/// Crops the center square of a header image and resizes it to 256x256 PNG.
pub fn process_header_icon(bytes: &[u8]) -> Option<Vec<u8>> {
    let image = image::load_from_memory(bytes).ok()?;
    let (width, height) = image.dimensions();
    let side = width.min(height);
    if side == 0 {
        return None;
    }
    let left = (width - side) / 2;
    let top = (height - side) / 2;
    let cropped = image.crop_imm(left, top, side, side);
    let resized = cropped.resize_exact(256, 256, FilterType::Lanczos3);
    encode_png(resized)
}

/// Decodes an icon image and resizes it to 256x256 PNG.
pub fn process_icon_square(bytes: &[u8]) -> Option<Vec<u8>> {
    let image = image::load_from_memory(bytes).ok()?;
    let resized = image.resize_exact(256, 256, FilterType::Lanczos3);
    encode_png(resized)
}

/// Downloads the Steam CDN header image and turns it into a 256x256 icon.
pub fn fetch_icon_steam_cdn(http: &dyn HttpClient, appid: &str) -> Option<Vec<u8>> {
    let url = STEAM_CDN_HEADER.replace("{appid}", appid);
    let request = HttpRequest::get(url).timeout_ms(15_000);
    let response = http.send(&request).ok()?;
    if response.status != 200 {
        return None;
    }
    process_header_icon(&response.body)
}

/// Fetches a 256x256 icon from the SteamGridDB API.
pub fn fetch_icon_steamgriddb(
    http: &dyn HttpClient,
    appid: &str,
    api_key: &str,
) -> Option<Vec<u8>> {
    let auth = format!("Bearer {api_key}");
    let games_request = HttpRequest::get(format!("{SGDB_API_BASE}/games/steam/{appid}"))
        .header("Authorization", auth.clone())
        .timeout_ms(15_000);
    let games_response = http.send(&games_request).ok()?;
    if games_response.status != 200 {
        return None;
    }
    let games_json = games_response.json()?;
    let game_data = games_json.get("data")?;
    if game_data.is_null() {
        return None;
    }
    let game_id_value = game_data.get("id")?;
    let game_id = match game_id_value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Number(number) => number.to_string(),
        _ => return None,
    };
    if game_id.is_empty() {
        return None;
    }
    let icons_request = HttpRequest::get(format!(
        "{SGDB_API_BASE}/icons/game/{game_id}?types=static&limit=1"
    ))
    .header("Authorization", auth)
    .timeout_ms(15_000);
    let icons_response = http.send(&icons_request).ok()?;
    if icons_response.status != 200 {
        return None;
    }
    let icons_json = icons_response.json()?;
    let icons = icons_json.get("data")?.as_array()?;
    let first = icons.first()?;
    let icon_url = first.get("url")?.as_str()?;
    if icon_url.is_empty() {
        return None;
    }
    let icon_request = HttpRequest::get(icon_url).timeout_ms(15_000);
    let icon_response = http.send(&icon_request).ok()?;
    if icon_response.status != 200 {
        return None;
    }
    process_icon_square(&icon_response.body)
}

/// Saves an icon under the user's hicolor icon directory.
pub fn install_icon(home: &Path, appid: &str, icon_data: &[u8]) -> Option<PathBuf> {
    let icon_dir = home
        .join(".local")
        .join("share")
        .join("icons")
        .join("hicolor")
        .join("256x256")
        .join("apps");
    std::fs::create_dir_all(&icon_dir).ok()?;
    let icon_path = icon_dir.join(format!("steam_icon_{appid}.png"));
    std::fs::write(&icon_path, icon_data).ok()?;
    Some(icon_path)
}

fn set_executable(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(path)?.permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(path, permissions)?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

/// Injectable environment for [`create_shortcut`].
pub struct ShortcutContext<'a> {
    /// Whether the host is Linux.
    pub is_linux: bool,
    /// User home directory.
    pub home: &'a Path,
    /// HTTP client for icon downloads.
    pub http: &'a dyn HttpClient,
    /// Optional SteamGridDB API key.
    pub sgdb_api_key: &'a str,
    /// User-facing output.
    pub print_fn: &'a dyn Fn(&str),
}

/// Creates a `.desktop` shortcut for a Steam game.
pub fn create_shortcut(appid: &str, game_name: &str, ctx: &ShortcutContext<'_>) -> bool {
    if !ctx.is_linux {
        (ctx.print_fn)("Desktop shortcuts are Linux-only.");
        return false;
    }
    let mut icon_data: Option<Vec<u8>> = None;
    if !ctx.sgdb_api_key.is_empty() {
        (ctx.print_fn)("Fetching icon from SteamGridDB...");
        icon_data = fetch_icon_steamgriddb(ctx.http, appid, ctx.sgdb_api_key);
    }
    if icon_data.is_none() {
        (ctx.print_fn)("Fetching icon from Steam CDN...");
        icon_data = fetch_icon_steam_cdn(ctx.http, appid);
    }
    let mut icon_name = "steam".to_string();
    if let Some(data) = &icon_data {
        if let Some(installed) = install_icon(ctx.home, appid, data) {
            icon_name = installed.display().to_string();
            (ctx.print_fn)(&format!("Icon saved: {}", installed.display()));
        }
    } else {
        (ctx.print_fn)("No icon available — shortcut will use default icon.");
    }
    let safe_name = safe_filename(game_name);
    let exec_cmd = detect_exec_cmd(ctx.home, appid);
    let desktop_content = format!(
        "[Desktop Entry]\nName={game_name}\nComment=Play this game on Steam\nExec={exec_cmd}\nIcon={icon_name}\nTerminal=false\nType=Application\nCategories=Game;\n"
    );
    let apps_dir = ctx.home.join(".local").join("share").join("applications");
    if let Err(err) = std::fs::create_dir_all(&apps_dir) {
        (ctx.print_fn)(&format!("Failed to create shortcut: {err}"));
        return false;
    }
    let desktop_file = apps_dir.join(format!("{safe_name}.desktop"));
    if let Err(err) = std::fs::write(&desktop_file, desktop_content) {
        (ctx.print_fn)(&format!("Failed to create shortcut: {err}"));
        return false;
    }
    if let Err(err) = set_executable(&desktop_file) {
        (ctx.print_fn)(&format!("Failed to create shortcut: {err}"));
        return false;
    }
    (ctx.print_fn)(&format!(
        "Desktop shortcut created: {}",
        desktop_file.display()
    ));
    true
}
