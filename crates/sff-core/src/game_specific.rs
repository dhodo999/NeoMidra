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

//! Game-specific helpers.
//!
//! Port of the non-interactive parts of `sff/game/game_specific.py`:
//! library scanning, game-name resolution, PICS launch/DLC extraction,
//! GSE tool invocation/command post-processing, Goldberg DLL swap and the
//! Steamless validation/result classification. Dialogs and process spawning
//! stay with the CLI layer.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::hashing::md5_hex;
use crate::library::steam_libs;
use crate::vdf::Vdf;

/// A game found in a Steam library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedGame {
    /// Name from the ACF (may be missing or empty).
    pub name: Option<String>,
    /// App ID string from the ACF.
    pub app_id: String,
    /// Install folder path (`steamapps/common/<installdir>`).
    pub path: PathBuf,
}

/// `generate_emu_config` run mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenEmuMode {
    /// Only `steam_settings/`.
    SteamSettings,
    /// Achievement/stat files copied into Steam's `appcache/stats`.
    UserGameStats,
    /// Both settings and stats.
    All,
}

impl GenEmuMode {
    /// Predecessor enum value string.
    pub fn as_str(self) -> &'static str {
        match self {
            GenEmuMode::SteamSettings => "steam_settings",
            GenEmuMode::UserGameStats => "user_game_stats",
            GenEmuMode::All => "all",
        }
    }

    /// Parses a predecessor enum value string.
    pub fn parse(value: &str) -> Option<GenEmuMode> {
        match value {
            "steam_settings" => Some(GenEmuMode::SteamSettings),
            "user_game_stats" => Some(GenEmuMode::UserGameStats),
            "all" => Some(GenEmuMode::All),
            _ => None,
        }
    }

    /// Extra CLI flags passed to `generate_emu_config`.
    pub fn extra_args(self) -> Vec<&'static str> {
        match self {
            GenEmuMode::UserGameStats => vec!["-skip_con", "-skip_inv"],
            _ => Vec::new(),
        }
    }
}

/// Builds the `generate_emu_config` argument vector.
pub fn build_gen_emu_command(config_exe: &Path, mode: GenEmuMode, app_id: &str) -> Vec<String> {
    let mut command = vec![config_exe.display().to_string(), "-clean".to_string()];
    command.extend(mode.extra_args().into_iter().map(str::to_string));
    command.push(app_id.to_string());
    command
}

/// Process runner callback used by [`run_gen_emu_with`].
pub type GenEmuRunner<'a> =
    &'a dyn Fn(&[String], &Path, &[(String, String)]) -> Result<i32, String>;

/// Injectable environment for [`run_gen_emu_with`].
pub struct GenEmuContext<'a> {
    /// Application root containing `third_party/` and `static/`.
    pub root: &'a Path,
    /// Steam root whose `appcache/stats` receives achievement files.
    pub steam_root: &'a Path,
    /// Steam app id (digits).
    pub app_id: &'a str,
    /// Generation mode.
    pub mode: GenEmuMode,
    /// Destination `steam_settings` folder (required for settings/all modes).
    pub dst_steam_settings_folder: Option<&'a Path>,
    /// Steam username for GSE.
    pub username: &'a str,
    /// Steam password for GSE.
    pub password: &'a str,
    /// Steam32 id used in `UserGameStats_<id>_<app>.bin`.
    pub steam32_id: &'a str,
    /// Inherited environment variables.
    pub inherited_env: &'a [(String, String)],
    /// Runs `(argv, cwd, env)` and returns the exit code.
    pub run: GenEmuRunner<'a>,
    /// User-facing output.
    pub log: &'a dyn Fn(&str),
}

/// Runs `generate_emu_config`, copies achievement `.bin` files and merges the
/// generated `steam_settings` folder depending on `mode`.
pub fn run_gen_emu_with(ctx: &GenEmuContext<'_>) -> Result<(), String> {
    let tools_folder = ctx
        .root
        .join("third_party")
        .join("gbe_fork_tools")
        .join("generate_emu_config");
    let config_exe = tools_folder.join("generate_emu_config.exe");
    let env = gen_emu_env(ctx.inherited_env, ctx.username, ctx.password);
    let command = build_gen_emu_command(&config_exe, ctx.mode, ctx.app_id);
    (ctx.log)(&format!("Running {}", command.join(" ")));
    let code = (ctx.run)(&command, &tools_folder, &env)?;
    if code != 0 {
        (ctx.log)(&format!(
            "generate_emu_config exited with code {code}; continuing with generated files"
        ));
    }
    let backup_folder = tools_folder.join("backup").join(ctx.app_id);
    let src_steam_settings = tools_folder
        .join("output")
        .join(ctx.app_id)
        .join("steam_settings");
    let steam_stats_folder = ctx.steam_root.join("appcache").join("stats");
    if matches!(ctx.mode, GenEmuMode::UserGameStats | GenEmuMode::All) {
        let copied = copy_stats_bins(&backup_folder, &steam_stats_folder, ctx.log);
        if copied == 0 {
            (ctx.log)("No .bin files found in generated backup; skipping user stats copy.");
        }
        let src_user_stats = ctx
            .root
            .join("static")
            .join("UserGameStats_steamid_appid.bin");
        let dst = user_stats_dst_path(&steam_stats_folder, ctx.steam32_id, ctx.app_id);
        if dst.exists() {
            (ctx.log)(&format!(
                "{} already exists. Skipping this step.",
                dst.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ));
        } else if src_user_stats.exists() {
            copy_user_stats(&src_user_stats, &dst, ctx.log);
        } else {
            (ctx.log)(&format!(
                "UserGameStats template not found: {}",
                src_user_stats.display()
            ));
        }
    }
    if matches!(ctx.mode, GenEmuMode::SteamSettings | GenEmuMode::All) {
        let Some(destination) = ctx.dst_steam_settings_folder else {
            return Err(
                "dst_steam_settings_folder is required for STEAM_SETTINGS or ALL.".to_string(),
            );
        };
        if !src_steam_settings.is_dir() {
            return Err(format!(
                "Generated steam_settings folder not found: {}",
                src_steam_settings.display()
            ));
        }
        copy_steam_settings(&src_steam_settings, destination, ctx.log);
    }
    Ok(())
}

/// Builds the child environment for `generate_emu_config`: drops leaked
/// frozen-Python variables and injects the GSE credentials.
pub fn gen_emu_env(
    inherited: &[(String, String)],
    username: &str,
    password: &str,
) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = inherited
        .iter()
        .filter(|(key, _)| key != "PYTHONHOME" && key != "PYTHONPATH")
        .cloned()
        .collect();
    env.push(("GSE_CFG_USERNAME".to_string(), username.to_string()));
    env.push(("GSE_CFG_PASSWORD".to_string(), password.to_string()));
    env
}

fn parse_acf_game(acf_path: &Path) -> Option<(String, Option<String>, PathBuf)> {
    let text = std::fs::read_to_string(acf_path).ok()?;
    let doc = Vdf::parse(&text).ok()?;
    let state = doc.get_block("AppState")?;
    let app_id = state.get_str("appid")?.to_string();
    let installdir = state.get_str("installdir")?.to_string();
    if app_id.is_empty() || installdir.is_empty() {
        return None;
    }
    let name = state.get_str("name").map(str::to_string);
    Some((app_id, name, PathBuf::from(installdir)))
}

fn acf_files(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("acf"))
        })
        .collect();
    files.sort();
    files
}

/// Scans every Steam library for installed games (dedup by app ID, skipping
/// ACFs whose `common/<installdir>` folder does not exist). Falls back to
/// `steamapps_path` alone when `libraryfolders.vdf` cannot be read.
pub fn scan_games(steam_root: &Path, steamapps_path: &Path) -> Vec<ScannedGame> {
    let mut games = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    match steam_libs(steam_root) {
        Ok(libraries) => {
            for library in libraries {
                let steamapps = library.join("steamapps");
                if !steamapps.is_dir() {
                    continue;
                }
                for acf_path in acf_files(&steamapps) {
                    let Some((app_id, name, installdir)) = parse_acf_game(&acf_path) else {
                        continue;
                    };
                    if !seen.insert(app_id.clone()) {
                        continue;
                    }
                    let game_path = steamapps.join("common").join(installdir);
                    if !game_path.exists() {
                        continue;
                    }
                    games.push(ScannedGame {
                        name,
                        app_id,
                        path: game_path,
                    });
                }
            }
        }
        Err(_) => {
            for acf_path in acf_files(steamapps_path) {
                let Some((app_id, name, installdir)) = parse_acf_game(&acf_path) else {
                    continue;
                };
                games.push(ScannedGame {
                    name,
                    app_id,
                    path: steamapps_path.join("common").join(installdir),
                });
            }
        }
    }
    games
}

/// Resolves a display name: explicit name, folder name for app `"0"`, ACF
/// `AppState.name`, then the injected store lookup; `"Unknown"` when nothing
/// matches.
pub fn resolve_game_name(
    explicit_name: &str,
    app_id: &str,
    game_path: &Path,
    store_lookup: &dyn Fn(i64) -> Option<String>,
) -> String {
    let explicit = explicit_name.trim();
    if !explicit.is_empty() {
        return explicit.to_string();
    }
    if app_id.trim().is_empty() || app_id.trim() == "0" {
        return game_path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Unknown".to_string());
    }
    let mut game_name = "Unknown".to_string();
    let Ok(id) = app_id.trim().parse::<i64>() else {
        return game_name;
    };
    if let Some(parent) = game_path.parent().and_then(|common| common.parent()) {
        let acf_path = parent.join(format!("appmanifest_{id}.acf"));
        if acf_path.exists()
            && let Ok(text) = std::fs::read_to_string(&acf_path)
            && let Ok(doc) = Vdf::parse(&text)
            && let Some(name) = doc
                .get_block("AppState")
                .and_then(|state| state.get_str("name"))
        {
            game_name = name.to_string();
        }
    }
    if (game_name.is_empty() || game_name == "Unknown")
        && let Some(found) = store_lookup(id)
    {
        let trimmed = found.trim();
        if !trimmed.is_empty() {
            game_name = trimmed.to_string();
        }
    }
    game_name
}

/// Executables of Windows launch configs from PICS info (exact `"windows"`
/// oslist match, predecessor behaviour).
pub fn windows_launch_execs(info: &Value, app_id: i64) -> Vec<String> {
    let Some(launch) = info
        .get("apps")
        .and_then(|apps| apps.get(app_id.to_string()))
        .and_then(|app| app.get("config"))
        .and_then(|config| config.get("launch"))
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    launch
        .values()
        .filter(|entry| {
            entry
                .get("config")
                .and_then(|config| config.get("oslist"))
                .and_then(Value::as_str)
                == Some("windows")
        })
        .filter_map(|entry| entry.get("executable").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

/// DLC ids from PICS `extended.listofdlc` (comma separated, digits only).
pub fn pics_dlc_ids(info: &Value, app_id: i64) -> Vec<i64> {
    let Some(raw) = info
        .get("apps")
        .and_then(|apps| apps.get(app_id.to_string()))
        .and_then(|app| app.get("extended"))
        .and_then(|extended| extended.get("listofdlc"))
        .and_then(Value::as_str)
    else {
        return Vec::new();
    };
    raw.split(',')
        .filter_map(|part| {
            let trimmed = part.trim();
            if trimmed.is_empty() || !trimmed.chars().all(|ch| ch.is_ascii_digit()) {
                None
            } else {
                trimmed.parse::<i64>().ok()
            }
        })
        .collect()
}

/// Swaps a `steam_api` DLL with Goldberg: keeps `OG_<name>` as backup, writes
/// `steam_appid.txt` and creates the GSE Saves folder. Returns `false` when
/// the DLL is already cracked or the Goldberg DLL is missing.
pub fn crack_dll_core(
    app_id: &str,
    dll_path: &Path,
    gbe_fork_folder: &Path,
    gse_saves_root: &Path,
    log: &dyn Fn(&str),
) -> bool {
    let Some(dll_name) = dll_path.file_name() else {
        return false;
    };
    let gbe_dll = gbe_fork_folder.join(dll_name);
    if !gbe_dll.exists() {
        log(&format!("Goldberg DLL not found: {}", gbe_dll.display()));
        return false;
    }
    let Ok(target_bytes) = std::fs::read(dll_path) else {
        return false;
    };
    let Ok(source_bytes) = std::fs::read(&gbe_dll) else {
        return false;
    };
    if md5_hex(&source_bytes) == md5_hex(&target_bytes) {
        log("DLL already cracked.");
        return false;
    }
    log("DLL has not been cracked");
    let Some(api_folder) = dll_path.parent() else {
        return false;
    };
    let gse_app_folder = gse_saves_root.join(app_id);
    if !gse_app_folder.exists() {
        let _ = std::fs::create_dir_all(&gse_app_folder);
    }
    log(&format!("Save data: {}", gse_app_folder.display()));
    let backup_name = api_folder.join(format!("OG_{}", dll_name.to_string_lossy()));
    if backup_name.exists() {
        let _ = std::fs::remove_file(&backup_name);
    }
    if std::fs::rename(dll_path, &backup_name).is_err() {
        return false;
    }
    if std::fs::copy(&gbe_dll, dll_path).is_err() {
        return false;
    }
    let _ = std::fs::write(api_folder.join("steam_appid.txt"), app_id);
    true
}

/// Path of the Steamless backup (`<exe>.steamlocked.bak`).
pub fn steamless_backup_path(exe: &Path) -> PathBuf {
    let mut name = exe
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    name.push_str(".steamlocked.bak");
    exe.with_file_name(name)
}

/// Validates that `exe` is a readable `.exe` with an `MZ` header.
pub fn validate_steamless_exe(exe: &Path) -> Result<(), String> {
    let name = exe
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !exe.exists() {
        return Err(format!("Steamless: file not found — {}", exe.display()));
    }
    let is_exe = exe
        .extension()
        .is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("exe"));
    if !is_exe {
        return Err(format!(
            "Steamless: '{name}' is not a .exe file. Pick the game's main executable (the one Steam launches)."
        ));
    }
    let bytes = std::fs::File::open(exe)
        .and_then(|mut file| {
            use std::io::Read;
            let mut header = [0u8; 2];
            file.read_exact(&mut header)?;
            Ok(header)
        })
        .map_err(|err| format!("Steamless: cannot read '{name}': {err}"))?;
    if &bytes != b"MZ" {
        return Err(format!(
            "Steamless: '{name}' is not a Windows PE binary (no MZ header). The file is corrupted or not actually an exe."
        ));
    }
    Ok(())
}

/// Builds the Steamless CLI argument vector.
pub fn steamless_command(prefix: &[String], steamless_path: &Path, exe: &Path) -> Vec<String> {
    let mut command = prefix.to_vec();
    command.push(steamless_path.display().to_string());
    command.extend(
        ["--exp", "--realign", "--recalcchecksum"]
            .into_iter()
            .map(str::to_string),
    );
    command.push(exe.display().to_string());
    command
}

/// Maps a failed Steamless run to the user-facing message.
pub fn classify_steamless_failure(
    stdout: &str,
    stderr: &str,
    exe_name: &str,
    unpacked_name: &str,
) -> String {
    let combined = format!("{stdout}\n{stderr}");
    if combined.contains("Invalid input file given") {
        format!(
            "Steamless rejected '{exe_name}' as an invalid input file. This usually means the exe is not a Steam-DRM-wrapped binary, or it has been packed by something other than SteamStub. Pick the game's main launcher exe and try again."
        )
    } else if combined.contains("All unpackers failed") {
        format!(
            "Steamless found Steam-DRM markers in '{exe_name}' but none of the bundled unpackers can handle this wrapper variant. This typically means the game uses a newer SteamStub release that atom0s hasn't published a plugin for yet. Last-resort options: try SteamAutoCrack from the Library tab, or wait for an updated Steamless build."
        )
    } else {
        format!(
            "Steamless did not produce {unpacked_name}. The exe is either not Steam-DRM-wrapped, or it uses a wrapper variant Steamless cannot unpack yet."
        )
    }
}

/// Finishes a successful Steamless run: backs up the original exe and moves
/// the `.unpacked.exe` into place. On failure returns the classified message
/// (no files touched).
pub fn commit_unpacked(exe: &Path, stdout: &str) -> Result<String, String> {
    let name = exe
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let unpacked = exe.with_file_name(format!("{name}.unpacked.exe"));
    let unpacked_name = unpacked
        .file_name()
        .map(|file| file.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !(unpacked.exists() && stdout.contains("Successfully unpacked file!")) {
        return Err(classify_steamless_failure(
            stdout,
            "",
            &name,
            &unpacked_name,
        ));
    }
    let backup = steamless_backup_path(exe);
    if backup.exists() {
        let _ = std::fs::remove_file(&backup);
    }
    if let Err(err) = std::fs::rename(exe, &backup) {
        return Err(format!(
            "Steamless: unpacked {name} but couldn't back up the original ({err}). Close the game / launcher process, delete the .unpacked.exe leftover, and run Remove DRM again."
        ));
    }
    if let Err(err) = std::fs::rename(&unpacked, exe) {
        let _ = std::fs::rename(&backup, exe);
        return Err(format!(
            "Steamless: backed up {name} but couldn't replace it with the unpacked version ({err}). Restoring the original."
        ));
    }
    let backup_name = backup
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(format!(
        "Steamless: unpacked {name}. Original saved as {backup_name}."
    ))
}

/// Copies every `*.bin` from `backup_folder` into `steam_stats_folder` and
/// returns the number of files copied.
pub fn copy_stats_bins(
    backup_folder: &Path,
    steam_stats_folder: &Path,
    log: &dyn Fn(&str),
) -> usize {
    let Ok(entries) = std::fs::read_dir(backup_folder) else {
        return 0;
    };
    let mut bins: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
        })
        .collect();
    bins.sort();
    let mut count = 0;
    for bin in bins {
        let Some(name) = bin.file_name() else {
            continue;
        };
        if std::fs::create_dir_all(steam_stats_folder).is_ok()
            && std::fs::copy(&bin, steam_stats_folder.join(name)).is_ok()
        {
            count += 1;
            log(&format!(
                "{} copied to {}",
                name.to_string_lossy(),
                steam_stats_folder.display()
            ));
        }
    }
    count
}

/// Target path for `UserGameStats_<steam32>_<app>.bin`.
pub fn user_stats_dst_path(steam_stats_folder: &Path, steam32_id: &str, app_id: &str) -> PathBuf {
    steam_stats_folder.join(format!("UserGameStats_{steam32_id}_{app_id}.bin"))
}

/// Copies the template stats file unless the destination already exists.
/// Returns `true` when copied.
pub fn copy_user_stats(src: &Path, dst: &Path, log: &dyn Fn(&str)) -> bool {
    let name = dst
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    if dst.exists() {
        log(&format!("{name} already exists. Skipping this step."));
        return false;
    }
    if let Some(parent) = dst.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::copy(src, dst).is_err() {
        return false;
    }
    log(&format!("{} copied to {}", src.display(), dst.display()));
    true
}

fn merge_dir(source: &Path, destination: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let target = destination.join(entry.file_name());
        if entry.path().is_dir() {
            merge_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Merges `source` into `destination` (`dirs_exist_ok=True` semantics).
pub fn copy_steam_settings(source: &Path, destination: &Path, log: &dyn Fn(&str)) {
    if merge_dir(source, destination).is_ok() {
        log(&format!(
            "{} copied to {}",
            source.display(),
            destination.display()
        ));
    }
}

/// Recursively finds `steam_api*.dll` files under `game_path`, sorted by
/// path.
pub fn find_steam_dlls(game_path: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![game_path.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if name.starts_with("steam_api") && name.ends_with(".dll") {
                    found.push(path);
                }
            }
        }
    }
    found.sort();
    found
}

/// Game-specific menu action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameChoice {
    /// Swap the Steam API DLL with Goldberg.
    CrackGame,
    /// Remove DRM through the Steamless flow.
    RemoveDrm,
    /// List/check DLCs for the game.
    DlcCheck,
    /// Apply a multiplayer fix.
    MultiplayerFix,
    /// Apply a crack fix.
    CrackFix,
    /// Manage DLC unlockers.
    ManageDlcUnlockers,
}

impl GameChoice {
    /// Every menu action in display order.
    pub fn all() -> [GameChoice; 6] {
        [
            GameChoice::CrackGame,
            GameChoice::RemoveDrm,
            GameChoice::DlcCheck,
            GameChoice::MultiplayerFix,
            GameChoice::CrackFix,
            GameChoice::ManageDlcUnlockers,
        ]
    }

    /// Parses menu identifiers and human labels case-insensitively.
    pub fn parse(raw: &str) -> Option<GameChoice> {
        let normalized: String = raw
            .trim()
            .to_lowercase()
            .chars()
            .map(|ch| if matches!(ch, ' ' | '-') { '_' } else { ch })
            .collect();
        match normalized.as_str() {
            "crack_game" | "crack" => Some(GameChoice::CrackGame),
            "remove_drm" | "steamless" => Some(GameChoice::RemoveDrm),
            "dlc_check" | "dlc" => Some(GameChoice::DlcCheck),
            "multiplayer_fix" | "online_fix" => Some(GameChoice::MultiplayerFix),
            "crack_fix" | "fix" => Some(GameChoice::CrackFix),
            "manage_dlc_unlockers" | "dlc_unlockers" | "unlockers" => {
                Some(GameChoice::ManageDlcUnlockers)
            }
            _ => None,
        }
    }

    /// Stable identifier for CLI/menu use.
    pub fn as_str(&self) -> &'static str {
        match self {
            GameChoice::CrackGame => "crack_game",
            GameChoice::RemoveDrm => "remove_drm",
            GameChoice::DlcCheck => "dlc_check",
            GameChoice::MultiplayerFix => "multiplayer_fix",
            GameChoice::CrackFix => "crack_fix",
            GameChoice::ManageDlcUnlockers => "manage_dlc_unlockers",
        }
    }
}

/// Remove-DRM callback returning `(success, message)` or an error string.
pub type RemoveDrmFn<'a> = &'a dyn Fn(&str, &Path) -> Result<(bool, String), String>;

/// Injectable action callbacks for [`dispatch_game_choice`].
#[derive(Clone, Copy)]
pub struct GameDispatchContext<'a> {
    /// Finds `steam_api*.dll` files under the game folder.
    pub find_dll: &'a dyn Fn(&Path) -> Vec<PathBuf>,
    /// Picks one DLL when multiple candidates exist.
    pub choose_dll: &'a dyn Fn(&[PathBuf]) -> Option<PathBuf>,
    /// Applies the Goldberg DLL swap to `(app_id, dll_path)`.
    pub crack_game: &'a dyn Fn(&str, &Path) -> bool,
    /// Runs the Steamless/remove-DRM flow.
    pub remove_drm: RemoveDrmFn<'a>,
    /// Runs a DLC check for the app id.
    pub dlc_check: &'a dyn Fn(&str) -> bool,
    /// Applies the multiplayer fix for `(app_id, game_path)`.
    pub multiplayer_fix: &'a dyn Fn(&str, &Path) -> bool,
    /// Applies a crack fix for `(app_id, game_path)`.
    pub crack_fix: &'a dyn Fn(&str, &Path) -> (bool, String),
    /// Manages DLC unlockers for `(app_id, game_path)`.
    pub manage_dlc_unlockers: &'a dyn Fn(&str, &Path) -> bool,
    /// User-facing log sink.
    pub log: &'a dyn Fn(&str),
}

/// Result of one game-specific menu action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameDispatchOutcome {
    /// Action that was executed.
    pub choice: GameChoice,
    /// Whether the action succeeded.
    pub success: bool,
    /// Human-readable message when the action produced one.
    pub message: Option<String>,
}

/// Dispatches one game-specific menu choice through the injected callbacks.
pub fn dispatch_game_choice(
    app_id: &str,
    game_path: &Path,
    choice: GameChoice,
    ctx: &GameDispatchContext<'_>,
) -> GameDispatchOutcome {
    let log = ctx.log;
    let app_id = app_id.trim();
    if app_id.is_empty() || app_id == "0" {
        let message = "Error: Game has no App ID. The ACF file may be corrupted.";
        log(message);
        return GameDispatchOutcome {
            choice,
            success: false,
            message: Some(message.to_string()),
        };
    }
    match choice {
        GameChoice::CrackGame => {
            let dlls = (ctx.find_dll)(game_path);
            if dlls.is_empty() {
                let message =
                    "Could not find steam_api DLL. Maybe you haven't downloaded the game yet...";
                log(message);
                return GameDispatchOutcome {
                    choice,
                    success: false,
                    message: Some(message.to_string()),
                };
            }
            let selected = if dlls.len() == 1 {
                Some(dlls[0].clone())
            } else {
                (ctx.choose_dll)(&dlls)
            };
            let Some(dll) = selected else {
                let message = "No DLL selected.";
                log(message);
                return GameDispatchOutcome {
                    choice,
                    success: false,
                    message: Some(message.to_string()),
                };
            };
            let success = (ctx.crack_game)(app_id, &dll);
            GameDispatchOutcome {
                choice,
                success,
                message: None,
            }
        }
        GameChoice::RemoveDrm => match (ctx.remove_drm)(app_id, game_path) {
            Ok((success, message)) => {
                log(&message);
                GameDispatchOutcome {
                    choice,
                    success,
                    message: Some(message),
                }
            }
            Err(err) => {
                log(&err);
                GameDispatchOutcome {
                    choice,
                    success: false,
                    message: Some(err),
                }
            }
        },
        GameChoice::DlcCheck => {
            let success = (ctx.dlc_check)(app_id);
            GameDispatchOutcome {
                choice,
                success,
                message: None,
            }
        }
        GameChoice::MultiplayerFix => {
            let success = (ctx.multiplayer_fix)(app_id, game_path);
            let message = if success {
                Some("Multiplayer fix applied.".to_string())
            } else {
                None
            };
            GameDispatchOutcome {
                choice,
                success,
                message,
            }
        }
        GameChoice::CrackFix => {
            let (success, message) = (ctx.crack_fix)(app_id, game_path);
            log(&message);
            GameDispatchOutcome {
                choice,
                success,
                message: Some(message),
            }
        }
        GameChoice::ManageDlcUnlockers => {
            let success = (ctx.manage_dlc_unlockers)(app_id, game_path);
            let message = if success {
                Some("DLC unlockers updated.".to_string())
            } else {
                None
            };
            GameDispatchOutcome {
                choice,
                success,
                message,
            }
        }
    }
}
