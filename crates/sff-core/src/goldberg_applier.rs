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

//! Goldberg DLL applier — replaces Steam API DLLs with Goldberg emulator
//! builds and deploys ColdClient / ColdLoader modes.
//!
//! Port of `sff/game/fix_game/goldberg_applier.py`: Steam API detection, PE
//! machine checks and bitness heuristics, interface-string scanning
//! (`steam_interfaces.txt`), regular and Linux `.so` replacement with backups,
//! ColdClient loader ini deployment, ColdLoader DLL proxy deployment, desktop
//! shortcuts (pure content builders plus optional PowerShell runner) and the
//! full restore routine. Copies use `std::fs::copy` (contents and permissions)
//! instead of `shutil.copy2` timestamps.

use std::io::{self, Read, Seek};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// Interface name prefixes scanned from Steam API DLLs.
pub const INTERFACE_PATTERNS: [&str; 32] = [
    "SteamClient",
    "SteamGameServer",
    "SteamGameServerStats",
    "SteamUser",
    "SteamFriends",
    "SteamUtils",
    "SteamMatchMaking",
    "SteamMatchMakingServers",
    "SteamUserStats",
    "SteamGameServerStats",
    "SteamApps",
    "SteamNetworking",
    "SteamRemoteStorage",
    "SteamScreenshots",
    "SteamHTTP",
    "SteamController",
    "SteamUGC",
    "SteamAppList",
    "SteamMusic",
    "SteamMusicRemote",
    "SteamHTMLSurface",
    "SteamInventory",
    "SteamVideo",
    "SteamParentalSettings",
    "SteamInput",
    "SteamParties",
    "SteamRemotePlay",
    "SteamNetworkingMessages",
    "SteamNetworkingSockets",
    "SteamNetworkingUtils",
    "SteamGameSearch",
    "SteamTimeline",
];

/// Lowercased name fragments excluded from main-exe detection.
pub const EXE_SKIP: [&str; 29] = [
    "unins",
    "setup",
    "install",
    "redist",
    "crash",
    "report",
    "update",
    "patch",
    "vc_",
    "dotnet",
    "directx",
    "dxsetup",
    "steamclient_loader",
    "UnityCrash",
    "launcher",
    "helper",
    "tool",
    "config",
    "benchmark",
    "editor",
    "prerequisite",
    "prereq",
    "physx",
    "vcredist",
    "uplay",
    "easyanticheat",
    "battleye",
    "anticheat",
    "game_shipping",
];

/// Directory names never scanned for a main executable.
pub const EXE_SKIP_DIRS: [&str; 4] = [
    ".steamidra_exe_backups",
    ".steamlocked.bak",
    "saved_lua",
    "manifests",
];

const RETRY_DELAYS: [f64; 4] = [0.1, 0.2, 0.5, 1.0];

fn walk_all_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk_all_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn find_files_named(root: &Path, file_name: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    walk_all_files(root, &mut files);
    files
        .into_iter()
        .filter(|path| path.file_name().and_then(|name| name.to_str()) == Some(file_name))
        .collect()
}

fn find_files_matching(root: &Path, mut predicate: impl FnMut(&str) -> bool) -> Vec<PathBuf> {
    let mut files = Vec::new();
    walk_all_files(root, &mut files);
    files
        .into_iter()
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(&mut predicate)
        })
        .collect()
}

/// Copies `src` to `target`, retrying file-in-use failures with the
/// predecessor's backoff schedule.
pub fn retry_copy(
    src: &Path,
    target: &Path,
    description: &str,
    max_retries: u32,
    log_func: Option<&dyn Fn(&str)>,
) -> io::Result<()> {
    if max_retries == 0 {
        return Ok(());
    }
    for attempt in 0..max_retries {
        match std::fs::copy(src, target) {
            Ok(_) => return Ok(()),
            Err(err) => {
                if attempt == max_retries - 1 {
                    return Err(err);
                }
                let wait = RETRY_DELAYS[(attempt as usize).min(RETRY_DELAYS.len() - 1)];
                if let Some(log) = log_func {
                    let code = err
                        .raw_os_error()
                        .map(|code| code.to_string())
                        .unwrap_or_default();
                    log(&format!(
                        "File locked ({code}), retrying {description} in {wait:.1}s..."
                    ));
                }
                std::thread::sleep(Duration::from_secs_f64(wait));
            }
        }
    }
    Ok(())
}

fn append_bak(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".bak");
    PathBuf::from(os)
}

fn strip_bak(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stripped = name.strip_suffix(".bak").unwrap_or(&name).to_string();
    path.with_file_name(stripped)
}

/// Finds all `steam_api.dll` / `steam_api64.dll` pairs in `game_dir`.
pub fn detect_steam_api(game_dir: &Path) -> (bool, bool, Vec<PathBuf>) {
    let paths_32 = find_files_named(game_dir, "steam_api.dll");
    let paths_64 = find_files_named(game_dir, "steam_api64.dll");
    let has_32 = !paths_32.is_empty();
    let has_64 = !paths_64.is_empty();
    let mut paths = paths_32;
    paths.extend(paths_64);
    (has_32, has_64, paths)
}

/// Reads the PE header machine type to tell whether `exe_path` is 64-bit.
pub fn is_exe_64bit(exe_path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(exe_path) else {
        return false;
    };
    let mut reader = io::BufReader::new(file);
    let mut magic = [0u8; 2];
    if reader.read_exact(&mut magic).is_err() || &magic != b"MZ" {
        return false;
    }
    if reader.seek(io::SeekFrom::Start(0x3C)).is_err() {
        return false;
    }
    let mut offset_bytes = [0u8; 4];
    if reader.read_exact(&mut offset_bytes).is_err() {
        return false;
    }
    let pe_offset = u32::from_le_bytes(offset_bytes) as u64;
    if reader.seek(io::SeekFrom::Start(pe_offset)).is_err() {
        return false;
    }
    let mut signature = [0u8; 4];
    if reader.read_exact(&mut signature).is_err() || &signature != b"PE\0\0" {
        return false;
    }
    let mut machine_bytes = [0u8; 2];
    if reader.read_exact(&mut machine_bytes).is_err() {
        return false;
    }
    let machine = u16::from_le_bytes(machine_bytes);
    matches!(machine, 0x8664 | 0xAA64)
}

/// Heuristic bitness detection: API DLL presence first, then PE header of
/// `main_exe` (or the detected main exe), defaulting to 64-bit.
pub fn detect_game_bitness(game_dir: &Path, main_exe: Option<&Path>) -> bool {
    let mut child_dirs: Vec<PathBuf> = std::fs::read_dir(game_dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect()
        })
        .unwrap_or_default();
    child_dirs.sort();
    let has_api64 = game_dir.join("steam_api64.dll").exists()
        || child_dirs
            .iter()
            .any(|dir| dir.join("steam_api64.dll").exists());
    let has_api32 = game_dir.join("steam_api.dll").exists()
        || child_dirs
            .iter()
            .any(|dir| dir.join("steam_api.dll").exists());
    if has_api64 {
        return true;
    }
    if has_api32 {
        return false;
    }
    let exe = main_exe
        .map(Path::to_path_buf)
        .or_else(|| find_main_exe(game_dir));
    if let Some(exe) = exe {
        return is_exe_64bit(&exe);
    }
    true
}

/// Largest executable outside backup folders and helper/installer names.
pub fn find_main_exe(game_dir: &Path) -> Option<PathBuf> {
    let mut best_path: Option<PathBuf> = None;
    let mut best_size: u64 = 0;
    let mut files = Vec::new();
    walk_all_files(game_dir, &mut files);
    for exe in files {
        if exe.components().any(|component| {
            let text = component.as_os_str().to_string_lossy();
            EXE_SKIP_DIRS.contains(&text.as_ref())
        }) {
            continue;
        }
        let Some(name) = exe.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let name_lower = name.to_lowercase();
        if EXE_SKIP.iter().any(|skip| name_lower.contains(skip)) {
            continue;
        }
        if name_lower.ends_with(".unpacked.exe") {
            continue;
        }
        if !name_lower.ends_with(".exe") {
            continue;
        }
        if let Ok(metadata) = std::fs::metadata(&exe) {
            let size = metadata.len();
            if size > best_size {
                best_size = size;
                best_path = Some(exe);
            }
        }
    }
    best_path
}

fn interface_regex() -> Option<&'static regex::bytes::Regex> {
    static RE: OnceLock<Option<regex::bytes::Regex>> = OnceLock::new();
    RE.get_or_init(|| {
        let pattern = format!("((?:{})\\d{{3}})", INTERFACE_PATTERNS.join("|"));
        regex::bytes::Regex::new(&pattern).ok()
    })
    .as_ref()
}

/// Scans a Steam API DLL for `InterfaceNNN` strings, sorted and unique.
pub fn scan_interfaces(dll_path: &Path) -> Vec<String> {
    let Ok(data) = std::fs::read(dll_path) else {
        return Vec::new();
    };
    let Some(regex) = interface_regex() else {
        return Vec::new();
    };
    let mut matches: Vec<String> = Vec::new();
    for capture in regex.captures_iter(&data) {
        if let Some(group) = capture.get(1) {
            let text = String::from_utf8_lossy(group.as_bytes()).into_owned();
            if !matches.contains(&text) {
                matches.push(text);
            }
        }
    }
    matches.sort();
    matches
}

/// Writes `steam_interfaces.txt` when the DLL contains interface strings.
pub fn generate_interfaces_file(dll_path: &Path, settings_dir: &Path) -> bool {
    let interfaces = scan_interfaces(dll_path);
    if interfaces.is_empty() {
        return false;
    }
    let out_path = settings_dir.join("steam_interfaces.txt");
    if let Some(parent) = out_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&out_path, format!("{}\n", interfaces.join("\n"))).is_ok()
}

/// Native Linux `libsteam_api.so` locations in `game_dir`.
pub fn detect_steam_api_linux(game_dir: &Path) -> Vec<PathBuf> {
    find_files_named(game_dir, "libsteam_api.so")
}

const LINUX_BINARY_SKIP: [&str; 8] = [
    "unins", "setup", "install", "crash", "report", "update", "patch", "helper",
];

/// Testable core of the Linux main binary search with an injected exec check.
pub fn find_main_binary_linux_with(
    game_dir: &Path,
    is_executable: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    const SKIPPED_SUFFIXES: [&str; 8] = ["so", "py", "sh", "txt", "ini", "json", "cfg", "pak"];
    let mut best_path: Option<PathBuf> = None;
    let mut best_size: u64 = 0;
    let mut files = Vec::new();
    walk_all_files(game_dir, &mut files);
    for path in files {
        if !path.is_file() {
            continue;
        }
        if let Some(extension) = path.extension().and_then(|ext| ext.to_str())
            && SKIPPED_SUFFIXES.contains(&extension)
        {
            continue;
        }
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let name_lower = name.to_lowercase();
        if LINUX_BINARY_SKIP
            .iter()
            .chain(std::iter::once(&"tool"))
            .any(|skip| name_lower.contains(skip))
        {
            continue;
        }
        if !is_executable(&path) {
            continue;
        }
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        let size = metadata.len();
        let Ok(mut file) = std::fs::File::open(&path) else {
            continue;
        };
        let mut magic = [0u8; 4];
        if file.read_exact(&mut magic).is_err() || &magic != b"\x7fELF" {
            continue;
        }
        if size > best_size {
            best_size = size;
            best_path = Some(path);
        }
    }
    best_path
}

/// Largest ELF executable in `game_dir` (Unix only; `None` elsewhere because
/// execute bits are not meaningful on Windows).
pub fn find_main_binary_linux(game_dir: &Path) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let check = |path: &Path| {
            std::fs::metadata(path)
                .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        };
        find_main_binary_linux_with(game_dir, &check)
    }
    #[cfg(not(unix))]
    {
        let _ = game_dir;
        None
    }
}

/// Renders `ColdClientLoader.ini`.
pub fn coldclient_loader_ini(exe_rel: &str, app_id: &str) -> String {
    format!(
        "[SteamClient]\n# path to game exe, absolute or relative to the loader\nExe={exe_rel}\n# empty means the folder of the exe\nExeRunDir=\n# any additional args to pass to the game\nExeCommandLine=\n# Steam App ID for this game\nAppId={app_id}\n# path to the steamclient dlls — both must be set\nSteamClientDll=steamclient.dll\nSteamClient64Dll=steamclient64.dll\n\n[Injection]\nForceInjectSteamClient=0\nForceInjectGameOverlayRenderer=0\nDllsToInjectFolder=extra_dlls\nIgnoreInjectionError=1\nIgnoreLoaderArchDifference=0\n\n[Persistence]\nMode=0\n\n[Debug]\nResumeByDebugger=0\n"
    )
}

/// Renders `coldloader.ini`.
pub fn coldloader_ini(app_id: &str, steam_client_dll: &str) -> String {
    format!("[ColdLoader]\nAppId={app_id}\nSteamClient={steam_client_dll}\n")
}

fn relative_path(base: &Path, target: &Path) -> String {
    let base_components: Vec<Component> = base.components().collect();
    let target_components: Vec<Component> = target.components().collect();
    let mut common = 0;
    while common < base_components.len()
        && common < target_components.len()
        && base_components[common] == target_components[common]
    {
        common += 1;
    }
    if common == 0 && base.is_absolute() != target.is_absolute() {
        return target.to_string_lossy().into_owned();
    }
    let mut parts: Vec<String> = Vec::new();
    for _ in common..base_components.len() {
        parts.push("..".to_string());
    }
    for component in &target_components[common..] {
        parts.push(component.as_os_str().to_string_lossy().into_owned());
    }
    if parts.is_empty() {
        return ".".to_string();
    }
    parts.join(std::path::MAIN_SEPARATOR_STR)
}

/// Linux `.desktop` shortcut contents for a ColdClient loader.
pub fn linux_desktop_shortcut_content(
    game_name: &str,
    target_exe: &Path,
    working_dir: &Path,
) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={game_name}\nExec={}\nPath={}\nTerminal=false\n",
        target_exe.display(),
        working_dir.display()
    )
}

/// PowerShell script creating a `.lnk` for a ColdClient loader.
pub fn windows_desktop_shortcut_script(
    lnk_path: &Path,
    target_exe: &Path,
    working_dir: &Path,
    icon_loc: &Path,
) -> String {
    format!(
        "$s=(New-Object -COM WScript.Shell).CreateShortcut(\"{}\");$s.TargetPath=\"{}\";$s.WorkingDirectory=\"{}\";$s.IconLocation=\"{},0\";$s.Save()",
        lnk_path.display(),
        target_exe.display(),
        working_dir.display(),
        icon_loc.display()
    )
}

/// Sanitizer used for Linux `.desktop` shortcut file names.
pub fn safe_linux_shortcut_name(game_name: &str) -> String {
    game_name
        .chars()
        .map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, ' ' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

/// Sanitizer used for Windows `.lnk` shortcut file names.
pub fn safe_windows_shortcut_name(game_name: &str) -> String {
    game_name
        .chars()
        .map(|ch| {
            if matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                ch
            }
        })
        .collect()
}

/// Callback that runs a PowerShell script (injected in tests).
pub type PowershellRunner<'a> = &'a dyn Fn(&str) -> Result<(), String>;

/// Creates a desktop shortcut for a ColdClient loader. On Windows the
/// PowerShell script is handed to `run_powershell` when provided, otherwise a
/// real `powershell` process is spawned.
pub fn create_desktop_shortcut_with(
    game_name: &str,
    target_exe: &Path,
    working_dir: &Path,
    icon_source: &Path,
    home_dir: &Path,
    is_windows: bool,
    run_powershell: Option<PowershellRunner<'_>>,
) -> Result<PathBuf, String> {
    if !is_windows {
        let desktop = home_dir.join("Desktop");
        std::fs::create_dir_all(&desktop).map_err(|err| err.to_string())?;
        let desktop_file = desktop.join(format!("{}.desktop", safe_linux_shortcut_name(game_name)));
        let content = linux_desktop_shortcut_content(game_name, target_exe, working_dir);
        std::fs::write(&desktop_file, content).map_err(|err| err.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&desktop_file, std::fs::Permissions::from_mode(0o755));
        }
        return Ok(desktop_file);
    }
    let desktop = if home_dir.join("Desktop").exists() {
        home_dir.join("Desktop")
    } else {
        crate::registry::read_value(
            crate::registry::RegRoot::Hkcu,
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders",
            "Desktop",
        )
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir.join("Desktop"))
    };
    std::fs::create_dir_all(&desktop).map_err(|err| err.to_string())?;
    let lnk_path = desktop.join(format!("{}.lnk", safe_windows_shortcut_name(game_name)));
    let icon_loc = if icon_source.exists() {
        icon_source
    } else {
        target_exe
    };
    let script = windows_desktop_shortcut_script(&lnk_path, target_exe, working_dir, icon_loc);
    match run_powershell {
        Some(runner) => runner(&script)?,
        None => {
            let mut command = std::process::Command::new("powershell");
            command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
            crate::process_runner::hide_console_window(&mut command);
            let output = command.output().map_err(|err| err.to_string())?;
            if !output.status.success() {
                return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
            }
        }
    }
    Ok(lnk_path)
}

/// Applies Goldberg emulator files to game directories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoldbergApplier {
    cache_dir: PathBuf,
    third_party_dir: PathBuf,
}

impl GoldbergApplier {
    /// Uses `cache_dir` for Goldberg files and `third_party_dir` for bundled
    /// tools (coldloader, steamstub, overlay renderer).
    pub fn new(cache_dir: &Path, third_party_dir: &Path) -> GoldbergApplier {
        GoldbergApplier {
            cache_dir: cache_dir.to_path_buf(),
            third_party_dir: third_party_dir.to_path_buf(),
        }
    }

    /// Cache directory.
    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Looks for `filename` in the cache, `cache/coldloader`, the
    /// `third_party` root, `third_party/gbe_fork` and `third_party/coldloader`.
    pub fn find_tool(&self, filename: &str) -> Option<PathBuf> {
        let candidates = [
            self.cache_dir.join(filename),
            self.cache_dir.join("coldloader").join(filename),
            self.third_party_dir.join(filename),
            self.third_party_dir.join("gbe_fork").join(filename),
            self.third_party_dir.join("coldloader").join(filename),
        ];
        candidates.into_iter().find(|path| path.exists())
    }

    /// Regular mode: replaces every Steam API DLL with its cached Goldberg
    /// counterpart, backing up originals and scanning interfaces first.
    pub fn apply(&self, game_dir: &Path, log: &dyn Fn(&str)) -> (bool, String) {
        let (has_32, has_64, dll_paths) = detect_steam_api(game_dir);
        if !has_32 && !has_64 {
            return (
                false,
                "No steam_api DLLs found in game directory".to_string(),
            );
        }
        let mut replaced = 0;
        let settings_dir = game_dir.join("steam_settings");
        let _ = std::fs::create_dir_all(&settings_dir);
        for dll_path in dll_paths {
            let Some(dll_name) = dll_path
                .file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
            else {
                continue;
            };
            let src = match dll_name.as_str() {
                "steam_api.dll" => self.cache_dir.join("steam_api.dll"),
                "steam_api64.dll" => self.cache_dir.join("steam_api64.dll"),
                _ => continue,
            };
            if !src.exists() {
                log(&format!(
                    "Cached {} not found — run Goldberg update first",
                    src.file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default()
                ));
                continue;
            }
            generate_interfaces_file(&dll_path, &settings_dir);
            let backup = append_bak(&dll_path);
            let display_name = dll_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !backup.exists() {
                if let Err(err) = retry_copy(
                    &dll_path,
                    &backup,
                    &format!("backup of {display_name}"),
                    4,
                    Some(log),
                ) {
                    return (false, format!("Failed to back up {display_name}: {err}"));
                }
                log(&format!(
                    "Backed up {display_name} → {}",
                    backup
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default()
                ));
            }
            if let Err(err) = retry_copy(
                &src,
                &dll_path,
                &format!("replacement of {display_name}"),
                4,
                Some(log),
            ) {
                return (false, format!("Failed to replace {display_name}: {err}"));
            }
            replaced += 1;
            log(&format!("✓ Replaced {display_name} with Goldberg"));
        }
        if replaced > 0 {
            (true, format!("Applied Goldberg to {replaced} DLL(s)"))
        } else {
            (false, "No DLLs were replaced".to_string())
        }
    }

    /// Linux native mode: replaces every `libsteam_api.so` with the cached
    /// Goldberg library.
    pub fn apply_linux(&self, game_dir: &Path, log: &dyn Fn(&str)) -> (bool, String) {
        let so_paths = detect_steam_api_linux(game_dir);
        if so_paths.is_empty() {
            return (
                false,
                "No libsteam_api.so found in game directory".to_string(),
            );
        }
        let src = self.cache_dir.join("libsteam_api.so");
        if !src.exists() {
            return (
                false,
                "Cached libsteam_api.so not found — run Goldberg update first".to_string(),
            );
        }
        let mut replaced = 0;
        let settings_dir = game_dir.join("steam_settings");
        let _ = std::fs::create_dir_all(&settings_dir);
        for so_path in so_paths {
            generate_interfaces_file(&so_path, &settings_dir);
            let backup = append_bak(&so_path);
            let display_name = so_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !backup.exists() {
                if let Err(err) = retry_copy(
                    &so_path,
                    &backup,
                    &format!("backup of {display_name}"),
                    4,
                    Some(log),
                ) {
                    return (false, format!("Failed to back up {display_name}: {err}"));
                }
                log(&format!(
                    "Backed up {display_name} → {}",
                    backup
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default()
                ));
            }
            if let Err(err) = retry_copy(
                &src,
                &so_path,
                &format!("replacement of {display_name}"),
                4,
                Some(log),
            ) {
                return (false, format!("Failed to replace {display_name}: {err}"));
            }
            replaced += 1;
            log(&format!("✓ Replaced {display_name} with Goldberg"));
        }
        if replaced > 0 {
            (
                true,
                format!("Applied Goldberg (.so) to {replaced} file(s)"),
            )
        } else {
            (false, "No libsteam_api.so files were replaced".to_string())
        }
    }

    /// ColdClient loader mode: reverts a previous regular DLL swap, deploys
    /// steamclient DLLs, the arch loader, `extra_dlls` and
    /// `ColdClientLoader.ini`. Desktop shortcut creation is handled by the
    /// caller via [`create_desktop_shortcut_with`].
    pub fn deploy_coldclient_loader(
        &self,
        game_dir: &Path,
        app_id: &str,
        log: &dyn Fn(&str),
    ) -> (bool, String) {
        let backups = find_files_matching(game_dir, |name| {
            name.starts_with("steam_api") && name.ends_with(".dll.bak")
        });
        if !backups.is_empty() {
            log("Detected previous regular GBE install — restoring originals before ColdClient...");
            for bak in backups {
                let original = strip_bak(&bak);
                let display = original
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                match retry_copy(&bak, &original, &format!("restore of {display}"), 4, None) {
                    Ok(()) => {
                        let _ = std::fs::remove_file(&bak);
                        log(&format!("✓ Restored {display} from backup"));
                    }
                    Err(err) => log(&format!("Warning: could not restore {display}: {err}")),
                }
            }
        }
        for dll_name in ["steam_api64.dll", "steam_api.dll"] {
            let dll_path = game_dir.join(dll_name);
            if dll_path.exists() {
                let settings_dir = game_dir.join("steam_settings");
                let _ = std::fs::create_dir_all(&settings_dir);
                generate_interfaces_file(&dll_path, &settings_dir);
                log(&format!("✓ Scanned interfaces from {dll_name}"));
                break;
            }
        }
        let Some(main_exe) = find_main_exe(game_dir) else {
            return (false, "Could not find main game executable".to_string());
        };
        let is_64 = detect_game_bitness(game_dir, Some(&main_exe));
        let main_name = main_exe
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        log(&format!(
            "Main exe: {main_name} ({})",
            if is_64 { "64-bit" } else { "32-bit" }
        ));
        for sc_name in ["steamclient.dll", "steamclient64.dll"] {
            let sc_src = self.cache_dir.join(sc_name);
            if sc_src.exists() {
                let _ = retry_copy(&sc_src, &game_dir.join(sc_name), sc_name, 4, None);
                log(&format!("✓ Deployed {sc_name}"));
            } else {
                log(&format!("Warning: {sc_name} not found in cache"));
            }
        }
        let loader_name = if is_64 {
            "steamclient_loader_x64.exe"
        } else {
            "steamclient_loader_x86.exe"
        };
        let loader_src = self.cache_dir.join(loader_name);
        if loader_src.exists() {
            let _ = retry_copy(
                &loader_src,
                &game_dir.join(loader_name),
                loader_name,
                4,
                None,
            );
            log(&format!("✓ Deployed {loader_name}"));
        } else {
            return (false, format!("{loader_name} not found in cache"));
        }
        let extra_dir = game_dir.join("extra_dlls");
        let _ = std::fs::create_dir_all(&extra_dir);
        let extra_name = if is_64 {
            "steamclient_extra_x64.dll"
        } else {
            "steamclient_extra_x86.dll"
        };
        let extra_src = self.cache_dir.join(extra_name);
        if extra_src.exists() {
            let _ = retry_copy(&extra_src, &extra_dir.join(extra_name), extra_name, 4, None);
            log(&format!("✓ Deployed {extra_name} → extra_dlls/"));
        } else {
            log(&format!("Warning: {extra_name} not found in cache"));
        }
        let stub_name = if is_64 {
            "steamstub_x64.dll"
        } else {
            "steamstub_x32.dll"
        };
        if let Some(stub_src) = self.find_tool(stub_name) {
            let _ = retry_copy(&stub_src, &extra_dir.join(stub_name), stub_name, 4, None);
            log(&format!(
                "✓ Deployed {stub_name} → extra_dlls/ (SteamStub bypass)"
            ));
        }
        let unpacked_path = main_exe
            .parent()
            .map(|parent| parent.join(format!("{main_name}.unpacked.exe")));
        let exe_rel = match unpacked_path {
            Some(path) if path.exists() => {
                let unpacked_name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                log(&format!("✓ Using unpacked exe: {unpacked_name}"));
                relative_path(game_dir, &path)
            }
            _ => relative_path(game_dir, &main_exe),
        };
        let _ = std::fs::write(
            game_dir.join("ColdClientLoader.ini"),
            coldclient_loader_ini(&exe_rel, app_id),
        );
        log("✓ Generated ColdClientLoader.ini");
        let gor_name = if is_64 {
            "GameOverlayRenderer64.dll"
        } else {
            "GameOverlayRenderer.dll"
        };
        if let Some(gor_src) = self.find_tool(gor_name) {
            let _ = retry_copy(&gor_src, &game_dir.join(gor_name), gor_name, 4, None);
            log(&format!("✓ Deployed {gor_name} (overlay support)"));
        }
        (
            true,
            format!("ColdClient loader deployed — run {loader_name} to start the game"),
        )
    }

    /// ColdLoader DLL mode: deploys `coldloader.dll`, the arch DLL proxy,
    /// the steamclient DLL, `coldloader.ini` and `steam_appid.txt`.
    pub fn apply_coldloader_dll(
        &self,
        game_dir: &Path,
        app_id: &str,
        log: &dyn Fn(&str),
    ) -> (bool, String) {
        let main_exe = find_main_exe(game_dir);
        let is_64 = detect_game_bitness(game_dir, main_exe.as_deref());
        let arch_bits = if is_64 { "64-bit" } else { "32-bit" };
        if let Some(exe) = &main_exe {
            let name = exe
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            log(&format!("Main exe: {name} ({arch_bits})"));
        } else {
            log(&format!(
                "No main exe found — bitness detected from steam_api DLLs: {arch_bits}"
            ));
        }
        let arch = if is_64 { "x64" } else { "x86" };
        let coldloader_dll = self
            .find_tool(&format!("coldloader_{arch}.dll"))
            .or_else(|| self.find_tool("coldloader.dll"));
        let proxy_dll = self
            .find_tool(&format!("version_{arch}.dll"))
            .or_else(|| self.find_tool("version.dll"))
            .or_else(|| self.find_tool("winmm.dll"));
        let Some(coldloader_dll) = coldloader_dll else {
            return (
                false,
                "coldloader.dll not found in third_party/coldloader/".to_string(),
            );
        };
        let _ = retry_copy(
            &coldloader_dll,
            &game_dir.join("coldloader.dll"),
            "coldloader.dll",
            4,
            None,
        );
        log("✓ Deployed coldloader.dll");
        if let Some(proxy_dll) = proxy_dll {
            let raw_name = proxy_dll
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let proxy_name = raw_name.replace("_x64", "").replace("_x86", "");
            let _ = retry_copy(
                &proxy_dll,
                &game_dir.join(&proxy_name),
                &proxy_name,
                4,
                None,
            );
            log(&format!("✓ Deployed {proxy_name} (DLL proxy)"));
        }
        let sc_name = if is_64 {
            "steamclient64.dll"
        } else {
            "steamclient.dll"
        };
        let sc_src = self.cache_dir.join(sc_name);
        if sc_src.exists() {
            let _ = retry_copy(&sc_src, &game_dir.join(sc_name), sc_name, 4, None);
            log(&format!("✓ Deployed {sc_name}"));
        }
        let _ = std::fs::write(
            game_dir.join("coldloader.ini"),
            coldloader_ini(app_id, sc_name),
        );
        log("✓ Generated coldloader.ini");
        let settings_dir = game_dir.join("steam_settings");
        let _ = std::fs::create_dir_all(&settings_dir);
        let _ = std::fs::write(settings_dir.join("steam_appid.txt"), app_id);
        (
            true,
            "ColdLoader DLL deployed — game loads Goldberg automatically via DLL proxy".to_string(),
        )
    }

    /// Undoes all Goldberg changes: restores `.bak` files (except SteamStub
    /// backups), deletes `steam_settings`, ColdClient files, `extra_dlls` and
    /// small loader proxies.
    pub fn restore(&self, game_dir: &Path, log: &dyn Fn(&str)) -> (bool, String) {
        let mut restored = 0;
        let backups = find_files_matching(game_dir, |name| {
            name.ends_with(".bak") && !name.ends_with(".steamstub.bak")
        });
        for bak in backups {
            let original = strip_bak(&bak);
            let display = original
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            match retry_copy(&bak, &original, &format!("restore of {display}"), 4, None) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&bak);
                    restored += 1;
                    log(&format!("Restored {display}"));
                }
                Err(err) => log(&format!("Failed to restore {display}: {err}")),
            }
        }
        let settings_dir = game_dir.join("steam_settings");
        if settings_dir.exists() {
            let _ = std::fs::remove_dir_all(&settings_dir);
            log("Deleted steam_settings/");
        }
        let appid_file = game_dir.join("steam_appid.txt");
        if appid_file.exists() {
            let _ = std::fs::remove_file(&appid_file);
            log("Deleted steam_appid.txt");
        }
        const COLDCLIENT_FILES: [&str; 14] = [
            "ColdClientLoader.ini",
            "coldloader.ini",
            "coldloader.dll",
            "steamclient.dll",
            "steamclient64.dll",
            "steamclient_loader_x32.exe",
            "steamclient_loader_x86.exe",
            "steamclient_loader_x64.exe",
            "steamclient_extra_x32.dll",
            "steamclient_extra_x86.dll",
            "steamclient_extra_x64.dll",
            "steam_interfaces.txt",
            "GameOverlayRenderer.dll",
            "GameOverlayRenderer64.dll",
        ];
        for name in COLDCLIENT_FILES {
            let path = game_dir.join(name);
            if path.is_file() {
                let _ = std::fs::remove_file(&path);
                log(&format!("Deleted {name}"));
            }
        }
        let extra_dir = game_dir.join("extra_dlls");
        if extra_dir.is_dir() {
            let _ = std::fs::remove_dir_all(&extra_dir);
            log("Deleted extra_dlls/");
        }
        for proxy in ["version.dll", "winmm.dll"] {
            let path = game_dir.join(proxy);
            if path.is_file() {
                let small = std::fs::metadata(&path)
                    .map(|metadata| metadata.len() < 500_000)
                    .unwrap_or(false);
                if small {
                    let _ = std::fs::remove_file(&path);
                    log(&format!("Deleted {proxy} (coldloader proxy)"));
                }
            }
        }
        let message = if restored > 0 {
            format!("Restored {restored} file(s)")
        } else {
            "No backups to restore".to_string()
        };
        log(&message);
        (true, message)
    }
}
