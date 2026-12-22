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

//! Start Menu entries and Linux `.desktop` shortcuts.
//!
//! Port of `sff/game/start_menu.py` and the text half of
//! `sff/linux/desktop_shortcuts.py`. Icon fetching (Steam CDN / SteamGridDB
//! plus image cropping) is not ported yet; shortcuts fall back to the stock
//! Steam icon name.

use std::path::{Path, PathBuf};

/// Steam CDN header image template for icons.
pub const STEAM_CDN_HEADER_TEMPLATE: &str =
    "https://cdn.akamai.steamstatic.com/steam/apps/{appid}/header.jpg";
/// SteamGridDB API base URL.
pub const SGDB_API_BASE: &str = "https://www.steamgriddb.com/api/v2";

fn sanitize(name: &str, extra_chars: &[char]) -> String {
    let replaced: String = name
        .chars()
        .map(|ch| {
            if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
                || ch.is_control()
                || extra_chars.contains(&ch)
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = replaced.trim();
    if trimmed.is_empty() {
        "game".to_string()
    } else {
        trimmed.to_string()
    }
}

/// File-name sanitizer used for Start Menu shortcuts.
pub fn safe_start_menu_filename(name: &str) -> String {
    sanitize(name, &['$', '`'])
}

/// File-name sanitizer used for Linux `.desktop` files.
pub fn safe_desktop_filename(name: &str) -> String {
    sanitize(name, &[])
}

/// Command that launches `app_id` through Steam on Linux, preferring a Flatpak
/// install, then SLSsteam-injected stock Steam.
pub fn detect_linux_exec_cmd(appid: &str, home: &Path) -> String {
    let flatpak_dir = home
        .join(".var")
        .join("app")
        .join("com.valvesoftware.Steam");
    if flatpak_dir.exists() {
        return format!("flatpak run com.valvesoftware.Steam steam://rungameid/{appid}");
    }
    let sls = home.join(".local").join("share").join("SLSsteam");
    if sls.join("SLSsteam.so").is_file() && sls.join("library-inject.so").is_file() {
        let audit = format!(
            "{}:{}",
            sls.join("library-inject.so").display(),
            sls.join("SLSsteam.so").display()
        );
        return format!("env LD_AUDIT=\"{audit}\" steam steam://rungameid/{appid}");
    }
    format!("steam steam://rungameid/{appid}")
}

/// Renders the `.desktop` file contents for a Steam game.
pub fn desktop_entry_content(
    _app_id: &str,
    game_name: &str,
    exec_cmd: &str,
    icon_name: &str,
) -> String {
    format!(
        "[Desktop Entry]\nName={game_name}\nComment=Play this game on Steam\nExec={exec_cmd}\nIcon={icon_name}\nTerminal=false\nType=Application\nCategories=Game;\n"
    )
}

/// Writes `<home>/.local/share/applications/<safe name>.desktop` (0755 on
/// Unix).
pub fn create_desktop_shortcut(
    home: &Path,
    app_id: &str,
    game_name: &str,
    icon_name: &str,
) -> Result<PathBuf, String> {
    let exec_cmd = detect_linux_exec_cmd(app_id, home);
    let content = desktop_entry_content(app_id, game_name, &exec_cmd, icon_name);
    let apps_dir = home.join(".local").join("share").join("applications");
    std::fs::create_dir_all(&apps_dir).map_err(|err| err.to_string())?;
    let desktop_file = apps_dir.join(format!("{}.desktop", safe_desktop_filename(game_name)));
    std::fs::write(&desktop_file, content).map_err(|err| err.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&desktop_file, std::fs::Permissions::from_mode(0o755))
            .map_err(|err| err.to_string())?;
    }
    Ok(desktop_file)
}

/// Renders the PowerShell script that creates a `.lnk` starting
/// `steam://rungameid/<app_id>` through `explorer.exe`.
pub fn windows_shortcut_script(lnk: &Path, app_id: &str, game_name: &str, icon: &str) -> String {
    let icon_script = if icon.is_empty() {
        String::new()
    } else {
        format!("$s.IconLocation=\"{icon}\";")
    };
    format!(
        "$s=(New-Object -COM WScript.Shell).CreateShortcut(\"{}\");$s.TargetPath=\"explorer.exe\";$s.Arguments=\"steam://rungameid/{app_id}\";$s.Description=\"Launch {} through Steam\";{icon_script}$s.Save()",
        lnk.display(),
        safe_start_menu_filename(game_name)
    )
}

/// Creates a Start Menu entry (Windows) or `.desktop` entry (Linux).
pub fn create_start_menu_entry(
    app_id: &str,
    game_name: &str,
    steam_path: Option<&Path>,
) -> Result<String, String> {
    if app_id.is_empty() || !app_id.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(format!("Invalid app id: {app_id}"));
    }
    let name = if game_name.is_empty() {
        format!("App {app_id}")
    } else {
        game_name.to_string()
    };
    #[cfg(windows)]
    {
        let appdata = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
            .ok_or_else(|| "Cannot determine APPDATA".to_string())?;
        let start_dir = appdata
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Games");
        std::fs::create_dir_all(&start_dir).map_err(|err| err.to_string())?;
        let lnk = start_dir.join(format!("{}.lnk", safe_start_menu_filename(&name)));
        let icon = steam_path
            .map(|path| path.join("steam.exe"))
            .filter(|exe| exe.is_file())
            .map(|exe| format!("{},0", exe.display()))
            .unwrap_or_default();
        let script = windows_shortcut_script(&lnk, app_id, &name, &icon);
        let mut command = std::process::Command::new("powershell");
        command.args(["-NoProfile", "-Command", &script]);
        crate::process_runner::hide_console_window(&mut command);
        let output = command
            .output()
            .map_err(|err| format!("PowerShell failed: {err}"))?;
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !output.status.success() || !lnk.is_file() {
            let detail = if stderr.is_empty() {
                lnk.display().to_string()
            } else {
                stderr
            };
            return Err(format!("Shortcut creation failed: {detail}"));
        }
        Ok(format!(
            "Added to Start Menu: {}.lnk",
            safe_start_menu_filename(&name)
        ))
    }
    #[cfg(not(windows))]
    {
        let _ = steam_path;
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| "Cannot determine home directory".to_string())?;
        let path = create_desktop_shortcut(&home, app_id, &name, "steam")
            .map_err(|_| "Failed to create the .desktop entry".to_string())?;
        Ok(format!("Added to the app menu ({})", path.display()))
    }
}
