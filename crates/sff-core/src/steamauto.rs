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

//! SteamAutoCrack CLI preparation helpers.
//!
//! Port of the file/config half of `sff/game/steamauto.py`: bundled CLI
//! lookup, executable snapshot/restore safety net, legacy config key cleanup,
//! API-key injection, per-mode run config writing with a writable fallback
//! directory, and the run orchestrator with executable backup/restore and
//! alias-crash detection over an injected CLI process hook.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::settings::SettingsStore;

/// Bundled SteamAutoCrack CLI locations, checked in order.
pub const EXE_PATHS: [&str; 4] = [
    "third_party/SteamAutoCrack/cli/SteamAutoCrack.CLI.exe",
    "third_party/Codes to use/SteamAuto Code/SteamAuto/SteamAutoCrack.CLI/publish_x86/SteamAutoCrack.CLI.exe",
    "third_party/Codes to use/SteamAuto Code/SteamAuto/SteamAutoCrack.CLI/bin/x86/Release/net10.0-windows/win-x86/SteamAutoCrack.CLI.exe",
    "third_party/Codes to use/SteamAuto Code/SteamAuto/SteamAutoCrack.CLI/bin/x86/Release/net9.0-windows/win-x86/SteamAutoCrack.CLI.exe",
];

/// Legacy config keys newer System.CommandLine builds choke on.
pub const BAD_CONFIG_KEYS: [&str; 2] = ["Enable Debug Log.", "Enable Debug Log"];

/// Settings key holding a user-provided Steam Web API key.
pub const STEAM_WEB_API_KEY_SETTING: &str = "steam_web_api_key";

/// Resolves the bundled CLI, checking the frozen bundle directory before the
/// install root.
pub fn get_steamauto_cli_path_with(meipass: Option<&Path>, root: &Path) -> Option<PathBuf> {
    if let Some(bundle) = meipass {
        for subpath in EXE_PATHS {
            let candidate = bundle.join(subpath);
            if candidate.exists() {
                return Some(resolve(&candidate));
            }
        }
    }
    for subpath in EXE_PATHS {
        let candidate = root.join(subpath);
        if candidate.exists() {
            return Some(resolve(&candidate));
        }
    }
    None
}

fn resolve(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn has_exe_extension(path: &Path) -> bool {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some(ext) if cfg!(windows) => ext.eq_ignore_ascii_case("exe"),
        Some(ext) => ext == "exe",
        None => false,
    }
}

/// Copies every top-level `.exe` in `game_path` into
/// `.steamidra_exe_backups/`, returning `{original: backup}`.
pub fn snapshot_executables(game_path: &Path) -> Result<BTreeMap<PathBuf, PathBuf>, String> {
    let backup_dir = game_path.join(".steamidra_exe_backups");
    std::fs::create_dir_all(&backup_dir).map_err(|err| err.to_string())?;
    let entries = std::fs::read_dir(game_path).map_err(|err| err.to_string())?;
    let mut executables: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| has_exe_extension(path))
        .collect();
    executables.sort();
    let mut backups = BTreeMap::new();
    for exe in executables {
        let Some(name) = exe.file_name() else {
            continue;
        };
        let destination = backup_dir.join(name);
        std::fs::copy(&exe, &destination).map_err(|err| err.to_string())?;
        backups.insert(exe, destination);
    }
    Ok(backups)
}

/// Restores executables the CLI deleted without replacing, removing the
/// backup folder afterwards. Returns how many files were restored.
pub fn verify_and_restore(
    backups: &BTreeMap<PathBuf, PathBuf>,
    print_func: &dyn Fn(&str),
) -> usize {
    let mut restored = 0;
    for (original, backup) in backups {
        if original.exists() {
            continue;
        }
        let name = original
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if backup.exists() {
            if std::fs::copy(backup, original).is_ok() {
                print_func(&format!(
                    "[SteaMidra] RESTORED {name} — SteamAutoCrack removed it without producing a patched version."
                ));
                restored += 1;
            }
        } else {
            print_func(&format!(
                "[SteaMidra] WARNING: {name} was removed and backup is also missing. Manual intervention needed."
            ));
        }
    }
    if let Some(backup) = backups.values().next()
        && let Some(directory) = backup.parent()
    {
        let _ = std::fs::remove_dir_all(directory);
    }
    restored
}

/// Recursively drops legacy key names from objects and matching strings from
/// arrays.
pub fn clean_legacy_cli_config(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut cleaned = Map::new();
            for (key, child) in map {
                if BAD_CONFIG_KEYS.contains(&key.as_str()) {
                    continue;
                }
                cleaned.insert(key.clone(), clean_legacy_cli_config(child));
            }
            Value::Object(cleaned)
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .filter(|item| {
                    !matches!(item, Value::String(text) if BAD_CONFIG_KEYS.contains(&text.as_str()))
                })
                .map(clean_legacy_cli_config)
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Loads and cleans `<cli_dir>/config.json`; missing or malformed files yield
/// an empty map.
pub fn load_base_config(cli_dir: &Path) -> Map<String, Value> {
    let Ok(text) = std::fs::read_to_string(cli_dir.join("config.json")) else {
        return Map::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Map::new();
    };
    let Value::Object(_) = value else {
        return Map::new();
    };
    match clean_legacy_cli_config(&value) {
        Value::Object(cleaned) => cleaned,
        _ => Map::new(),
    }
}

fn resolve_api_key(settings: &SettingsStore, default_key: &str) -> String {
    let custom = settings
        .get_hidden(STEAM_WEB_API_KEY_SETTING)
        .ok()
        .flatten()
        .unwrap_or_default();
    let trimmed = custom.trim();
    if trimmed.is_empty() {
        default_key.trim().to_string()
    } else {
        trimmed.to_string()
    }
}

fn value_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Sets `EMUGameInfoConfigs.SteamWebAPIKey` when it is missing or falsy.
/// Returns whether the config object changed.
pub fn inject_api_key(config: &mut Map<String, Value>, api_key: &str) -> bool {
    if api_key.is_empty() {
        return false;
    }
    let mut emu = match config.get("EMUGameInfoConfigs") {
        Some(Value::Object(map)) => map.clone(),
        _ => Map::new(),
    };
    let existing = emu.get("SteamWebAPIKey").map(value_truthy).unwrap_or(false);
    if existing {
        return false;
    }
    emu.insert(
        "SteamWebAPIKey".to_string(),
        Value::String(api_key.to_string()),
    );
    config.insert("EMUGameInfoConfigs".to_string(), Value::Object(emu));
    true
}

/// Writes the Steam Web API key into `<cli_dir>/config.json` when absent,
/// preferring the user's hidden setting over `default_key`.
pub fn ensure_config_has_api_key(cli_dir: &Path, settings: &SettingsStore, default_key: &str) {
    let api_key = resolve_api_key(settings, default_key);
    if api_key.is_empty() {
        return;
    }
    let path = cli_dir.join("config.json");
    let mut data = match std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    {
        Some(Value::Object(map)) => map,
        _ => Map::new(),
    };
    if inject_api_key(&mut data, &api_key)
        && let Ok(json) = serde_json::to_string_pretty(&Value::Object(data))
    {
        let _ = std::fs::write(&path, json);
    }
}

/// Writes the temporary run config for `mode` (`full` or `steamless_only`)
/// into `cli_dir`, falling back to `<data_dir>/sac_config/` when that fails.
/// Returns `None` for `full` mode without a base config.
pub fn write_run_config(
    cli_dir: &Path,
    mode: &str,
    settings: &SettingsStore,
    default_key: &str,
    fallback_data_dir: Option<&Path>,
) -> Option<PathBuf> {
    let mut base = load_base_config(cli_dir);
    if mode != "steamless_only" && base.is_empty() {
        return None;
    }
    if mode == "steamless_only" {
        let mut process = match base.get("ProcessConfigs") {
            Some(Value::Object(map)) => map.clone(),
            _ => Map::new(),
        };
        process.insert("GenerateEMUGameInfo".to_string(), Value::Bool(false));
        process.insert("GenerateEMUConfig".to_string(), Value::Bool(false));
        process.insert("Unpack".to_string(), Value::Bool(true));
        process.insert("ApplyEMU".to_string(), Value::Bool(false));
        process.insert("GenerateCrackOnly".to_string(), Value::Bool(false));
        process.insert("Restore".to_string(), Value::Bool(false));
        base.insert("ProcessConfigs".to_string(), Value::Object(process));
    }
    let api_key = resolve_api_key(settings, default_key);
    inject_api_key(&mut base, &api_key);
    let json = serde_json::to_string_pretty(&Value::Object(base)).ok()?;
    let out_name = if mode == "steamless_only" {
        "config.steamless_only.json"
    } else {
        "config.steamidra.json"
    };
    let out = cli_dir.join(out_name);
    if std::fs::write(&out, &json).is_ok() {
        return Some(out);
    }
    let data_dir = fallback_data_dir?;
    let writable = data_dir.join("sac_config");
    std::fs::create_dir_all(&writable).ok()?;
    let seed = writable.join("config.json");
    let base_config = cli_dir.join("config.json");
    if !seed.exists() && base_config.exists() {
        let _ = std::fs::copy(&base_config, &seed);
    }
    let out = writable.join(out_name);
    std::fs::write(&out, &json).ok()?;
    Some(out)
}

/// SteamAutoCrack System.CommandLine alias crash marker.
pub const SYSTEM_COMMANDLINE_ALIAS_CRASH: &str = "Names and aliases cannot contain whitespace";

/// Captured output of one SteamAutoCrack CLI invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamautoOutput {
    /// Process exit code.
    pub returncode: i32,
    /// Combined stdout/stderr text.
    pub output: String,
}

/// Callback running the SteamAutoCrack CLI with `(argv, cwd)`.
pub type SteamautoCliRunner<'a> = dyn Fn(&[String], &Path) -> Result<SteamautoOutput, String> + 'a;

/// Injectable environment for [`run_steamauto_with`].
pub struct SteamautoRunContext<'a> {
    /// Game folder to crack.
    pub game_path: &'a Path,
    /// Steam app id, empty becomes `"0"`.
    pub app_id: &'a str,
    /// Run mode: `"full"` or `"steamless_only"`.
    pub mode: &'a str,
    /// Resolved SteamAutoCrack CLI executable path.
    pub cli: &'a Path,
    /// Settings store for the Steam Web API key.
    pub settings: &'a SettingsStore,
    /// Fallback Steam Web API key.
    pub default_api_key: &'a str,
    /// Data directory used for config fallback and AppImage runtime copies.
    pub fallback_data_dir: Option<&'a Path>,
    /// User-facing output.
    pub print_func: &'a dyn Fn(&str),
    /// Runs the CLI with `(argv, cwd)`.
    pub run_cli: &'a SteamautoCliRunner<'a>,
}

/// Runs SteamAutoCrack with config preparation and executable backup safety.
pub fn run_steamauto_with(ctx: &SteamautoRunContext<'_>) -> Result<i32, String> {
    if !ctx.cli.exists() {
        return Err(format!(
            "SteamAutoCrack CLI not found: {}",
            ctx.cli.display()
        ));
    }
    let game_path = ctx
        .game_path
        .canonicalize()
        .unwrap_or_else(|_| ctx.game_path.to_path_buf());
    let cli_dir = ctx
        .cli
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    ensure_config_has_api_key(&cli_dir, ctx.settings, ctx.default_api_key);
    let temp_cfg = match write_run_config(
        &cli_dir,
        ctx.mode,
        ctx.settings,
        ctx.default_api_key,
        ctx.fallback_data_dir,
    ) {
        Some(path) => Some(path),
        None => {
            if ctx.mode == "steamless_only" {
                (ctx.print_func)("[SteaMidra] Could not write SteamAutoCrack config.");
                return Ok(96);
            }
            None
        }
    };
    let mut config_arg = Vec::new();
    if let Some(path) = &temp_cfg {
        config_arg.push("--config".to_string());
        config_arg.push(path.display().to_string());
    }
    if ctx.mode == "steamless_only" {
        (ctx.print_func)("[SteaMidra] SteamAutoCrack: STEAMLESS-ONLY mode (no Goldberg / no EMU).");
    }
    (ctx.print_func)("[SteaMidra] Backing up game executables before cracking...");
    let backups = snapshot_executables(&game_path)?;
    if backups.is_empty() {
        (ctx.print_func)("[SteaMidra] No executables found in game directory.");
    } else {
        (ctx.print_func)(&format!(
            "[SteaMidra] Backed up {} executable(s).",
            backups.len()
        ));
    }
    #[cfg(unix)]
    let cli_path = {
        let mut cli_path = ctx.cli.to_path_buf();
        if cli_path.to_string_lossy().starts_with("/tmp/.mount_")
            && let Some(data_dir) = ctx.fallback_data_dir
        {
            let runtime = data_dir.join("sac_runtime");
            if std::fs::create_dir_all(&runtime).is_ok()
                && let Some(name) = cli_path.file_name()
            {
                let dest = runtime.join(name);
                let needs_copy = match (std::fs::metadata(&dest), std::fs::metadata(&cli_path)) {
                    (Ok(existing), Ok(source)) => existing.len() != source.len(),
                    _ => true,
                };
                if needs_copy && std::fs::copy(&cli_path, &dest).is_ok() {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
                    cli_path = dest;
                }
            }
        }
        cli_path
    };
    #[cfg(not(unix))]
    let cli_path = ctx.cli.to_path_buf();
    let app_id = if ctx.app_id.is_empty() {
        "0"
    } else {
        ctx.app_id
    };
    let mut argv = vec![
        cli_path.display().to_string(),
        "crack".to_string(),
        game_path.display().to_string(),
        "--appid".to_string(),
        app_id.to_string(),
    ];
    argv.extend(config_arg);
    (ctx.print_func)(&format!("Running: {}\n", argv.join(" ")));
    let cwd = cli_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let output = match (ctx.run_cli)(&argv, &cwd) {
        Ok(output) => output,
        Err(err) => {
            if let Some(path) = &temp_cfg {
                let _ = std::fs::remove_file(path);
            }
            return Err(err);
        }
    };
    let mut crash_detected = false;
    for line in output.output.lines() {
        let trimmed = line.trim_end();
        if trimmed.contains(SYSTEM_COMMANDLINE_ALIAS_CRASH) {
            crash_detected = true;
        }
        (ctx.print_func)(trimmed);
    }
    let restored = verify_and_restore(&backups, ctx.print_func);
    if restored > 0 {
        (ctx.print_func)(&format!(
            "\n[SteaMidra] WARNING: {restored} executable(s) were restored because SteamAutoCrack removed them without creating patched versions. The game files are back to their original state. The cracking process may not have completed successfully \u{2014} try again or use a different method."
        ));
    }
    if let Some(path) = &temp_cfg {
        let _ = std::fs::remove_file(path);
    }
    if crash_detected {
        (ctx.print_func)(
            "\n[SteaMidra] SteamAutoCrack CLI crashed because its bundled System.CommandLine setup contains an invalid alias. Update the bundled SteamAutoCrack CLI; this run was not applied successfully.",
        );
        return Ok(if output.returncode != 0 {
            output.returncode
        } else {
            97
        });
    }
    Ok(output.returncode)
}
