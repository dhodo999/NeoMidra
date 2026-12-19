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

//! Goldberg emulator config generator.
//!
//! Port of `sff/game/fix_game/config_generator.py`: renders the
//! `steam_settings/` files (`steam_appid.txt`, `configs.app.ini`,
//! `configs.overlay.ini`, `configs.main.ini`, controller mappings, DLC and
//! cloud-save sections, achievements/stats/languages/depots from the Steam and
//! SteamCMD APIs) and the global `GSE Saves/settings/` identity files. The
//! Steam Store DLC helpers are injected because `steam_store` is not ported
//! yet. Byte-identical templates to the predecessor.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::http::{HttpClient, HttpRequest};

/// SteamCMD mirror API base.
pub const STEAMCMD_API_URL: &str = "https://steamcmd.morrenus.net/api";
/// Steam Web API base.
pub const STEAM_WEB_API_URL: &str = "https://api.steampowered.com";

/// Default language list when the SteamCMD lookup fails.
pub const DEFAULT_LANGUAGES: [&str; 14] = [
    "english",
    "french",
    "italian",
    "german",
    "spanish",
    "arabic",
    "japanese",
    "koreana",
    "polish",
    "brazilian",
    "russian",
    "schinese",
    "latam",
    "tchinese",
];

/// Default controller mappings (same as Solus GoldbergLogic.cs).
pub const DEFAULT_CONTROLLER_MAPPINGS: &str = r#"AxisL=LJOY=joystick_move
AxisR=RJOY=joystick_move
AnalogL=LTRIGGER=trigger
AnalogR=RTRIGGER=trigger
LUp=DUP
LDown=DDOWN
LLeft=DLEFT
LRight=DRIGHT
RUp=Y
RDown=A
RLeft=X
RRight=B
CLeft=BACK
CRight=START
LStickPush=LSTICK
RStickPush=RSTICK
LTrigTop=LBUMPER
RTrigTop=RBUMPER"#;

/// Platform-aware GSE Saves root directory.
pub fn gbe_saves_root_with(
    is_windows: bool,
    home: &Path,
    appdata: Option<&Path>,
    xdg_data_home: Option<&Path>,
) -> PathBuf {
    if is_windows {
        let base = appdata
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"));
        return base.join("GSE Saves");
    }
    match xdg_data_home {
        Some(xdg) => xdg.join("GSE Saves"),
        None => home.join(".local").join("share").join("GSE Saves"),
    }
}

/// Renders `configs.app.ini`.
pub fn render_app_config(
    dlc_list: &BTreeMap<String, String>,
    cloud_save_paths: Option<&BTreeMap<String, Vec<String>>>,
) -> String {
    let mut lines: Vec<String> = vec![
        "# ################################################################################ #".to_string(),
        "# you do not have to specify everything, pick and choose the options you need only #".to_string(),
        "# ################################################################################ #".to_string(),
        String::new(),
        "[app::general]".to_string(),
        "# by default the emu will report a 'non-beta' branch when the game calls `Steam_Apps::GetCurrentBetaName()`".to_string(),
        "# 1=make the game/app think we're playing on a beta branch".to_string(),
        "# default=0".to_string(),
        "is_beta_branch=0".to_string(),
        "# the name of the current branch, this must also exist in 'branches.json'".to_string(),
        "# otherwise will be ignored by the emu and the default 'public' branch will be used".to_string(),
        "# default=public".to_string(),
        "branch_name=public".to_string(),
        String::new(),
        "[app::dlcs]".to_string(),
    ];
    for (dlc_id, dlc_name) in dlc_list {
        lines.push(format!("{dlc_id}={dlc_name}"));
    }
    lines.extend([
        String::new(),
        "# 1=report all DLCs as unlocked".to_string(),
        "# 0=report only the DLCs mentioned".to_string(),
        "# some games check for 'hidden' DLCs, hence this should be set to 1 in that case".to_string(),
        "# but other games detect emus by querying for a fake/bad DLC, hence this should be set to 0 in that case".to_string(),
        "# default=1".to_string(),
        "unlock_all=1".to_string(),
        "# format: ID=name".to_string(),
        "#   1234=DLCNAME".to_string(),
        "#   56789=This is another example DLC name".to_string(),
        String::new(),
        "[app::controller]".to_string(),
        "# 1=Enable SteamInput (auto-enabled when action sets exist in steam_settings/controller/)".to_string(),
        "# default=0".to_string(),
        "steam_input=0".to_string(),
        "# Controller type: XBOX360 (default) | XBOXONE | PS3 | PS4 | PS5 | SWITCH".to_string(),
        "type=XBOX360".to_string(),
        String::new(),
        "[app::cloud_save::general]".to_string(),
        "# should the emu create the default userdata dir on startup".to_string(),
        "# default=0".to_string(),
        "create_default_dir=0".to_string(),
        "# should the emu create the dirs specified below on startup".to_string(),
        "# default=0".to_string(),
        "create_specific_dirs=0".to_string(),
    ]);
    match cloud_save_paths {
        Some(paths) if !paths.is_empty() => {
            for (platform, dirs) in paths {
                lines.push(String::new());
                lines.push(format!("[app::cloud_save::{platform}]"));
                for dir in dirs {
                    lines.push(format!("dir1={dir}"));
                }
            }
        }
        _ => {
            lines.extend([
                String::new(),
                "# Example cloud save paths (edit as needed):".to_string(),
                "# [app::cloud_save::win]".to_string(),
                "# dir1={::WinAppDataRoaming::}/PublisherName/GameName".to_string(),
                "# dir2={::WinMyDocuments::}/PublisherName/GameName/{::Steam3AccountID::}"
                    .to_string(),
                "# [app::cloud_save::linux]".to_string(),
                "# dir1={::LinuxXdgDataHome::}/PublisherName/GameName".to_string(),
            ]);
        }
    }
    lines.join("\n")
}

/// Renders the legacy per-game `configs.user.ini`.
pub fn render_user_config(steam_id: &str, player_name: &str, language: &str) -> String {
    format!(
        r#"# ##############################################################################
# you do not have to specify everything, pick and choose the options you need only
# ##############################################################################

[user::general]
# user account name displayed in-game
# default=gse orca
account_name={player_name}
# your account ID in Steam64 format
# if invalid, the emu will ignore it and generate a proper one
# default=randomly generated once and saved in global settings
account_steamid={steam_id}
# language reported to the app/game
# must exist in 'supported_languages.txt', otherwise ignored
# see: https://partner.steamgames.com/doc/store/localization/languages
# default=english
language={language}
# report a country IP if the game queries it (ISO 3166-1-alpha-2)
# default=US
ip_country=US

[user::saves]
# force the emu to use this path instead of the default global location
# path is relative to the .dll location (or absolute)
# when set, global settings folder is completely ignored (portable mode)
# default= (empty = use global GSE Saves folder)
# local_save_path=./saves
# name of the base save folder (only used when local_save_path is NOT set)
# default=GSE Saves
saves_folder_name=GSE Saves
"#
    )
}

/// Renders `configs.main.ini`.
pub fn render_main_config() -> String {
    r#"# ##############################################################################

[main::general]
# use new app ticket format (recommended)
# default=1
new_app_ticket=1

# generate GC token
# default=1
gc_token=1

# block unknown/unrecognized clients from connecting
# default=0
block_unknown_clients=0

# report as Steam Deck
# default=0
steam_deck=0

# enable voice chat (experimental)
# default=0
enable_voice_chat=0

[main::stats]
# disable creation of unknown leaderboards
# default=0
disable_leaderboards_create_unknown=0

# allow stats not defined in stats.json to be set/read
# default=0
allow_unknown_stats=1

# track achievement progress (fraction displayed in overlay)
# default=1
stat_achievement_progress_functionality=1

# only save higher value for progress stats
# default=1
save_only_higher_stat_achievement_progress=1

[main::connectivity]
# 1=disable LAN-only networking (allows internet-style connections)
# default=0
disable_lan_only=1

# completely disable all networking
# default=0
disable_networking=0

# UDP listen port for local network features
# default=47584
listen_port=47584

# run in offline mode (no network at all)
# default=0
offline=0

# do not share stats with game servers
# default=0
disable_sharing_stats_with_gameserver=0

# share leaderboard data over local network
# default=0
share_leaderboards_over_network=0

# disable lobby creation
# default=0
disable_lobby_creation=0

[main::misc]
# bypass achievements (mark all as unlocked)
# default=0
achievements_bypass=0

# force SteamHTTP to always return success
# default=0
force_steamhttp_success=0

# allow downloading real HTTP requests via steamHTTP
# default=0
download_steamhttp_requests=0
"#
    .to_string()
}

/// Renders `configs.overlay.ini` with the overlay toggle applied.
pub fn render_overlay_config(enable_overlay: bool) -> String {
    let flag = if enable_overlay { "1" } else { "0" };
    format!(
        r#"# ################################################################################ #
#                                                                                  #
#    USE AT YOUR OWN RISK :: This feature might cause crashes or other problems    #
#                                                                                  #
# ################################################################################ #
# you do not have to specify everything, pick and choose the options you need only #
# ################################################################################ #

[overlay::general]
# 1=enable the experimental overlay, might cause crashes
# default=0
enable_experimental_overlay={flag}
# amount of time to wait before attempting to detect and hook the renderer (DirectX, OpenGL, Vulkan, etc...)
# default=0
hook_delay_sec=0
# timeout for the renderer detector
# default=15
renderer_detector_timeout_sec=15
# 1=disable the achievements notifications
# default=0
disable_achievement_notification=0
# 1=disable friends invitations and messages notifications
# default=0
disable_friend_notification=0
# 1=disable showing notifications for achievements progress
# default=0
disable_achievement_progress=0
# 1=disable any warning in the overlay
# default=0
disable_warning_any=0
# 1=disable the bad app ID warning in the overlay
# default=0
disable_warning_bad_appid=0
# 1=disable the local_save warning in the overlay
# default=0
disable_warning_local_save=0
# by default the overlay will attempt to upload the achievements icons to the GPU
# so that they are displayed, in rare cases this might keep failing and cause FPS drop
# 0=prevent the overlay from attempting to upload the icons periodically,
#   in that case achievements icons won't be displayed
# default=1
upload_achievements_icons_to_gpu=1
# amount of frames to accumulate, to eventually calculate the average frametime (in milliseconds)
# lower values would result in instantaneous frametime/fps, but the FPS would be erratic
# higher values would result in a more stable frametime/fps, but will be inaccurate due to averaging over long time
# minimum allowed value=1
# default=10
fps_averaging_window=10
# always show user info in overlay corner (even without pressing shift+tab)
# default=0
overlay_always_show_user_info=0
# always show FPS counter
# default=0
overlay_always_show_fps=0
# always show frametime
# default=0
overlay_always_show_frametime=0
# always show playtime
# default=0
overlay_always_show_playtime=0

[overlay::appearance]
# load custom TrueType font from a path, it could be absolute, or relative
# relative paths will be looked up inside the local folder 'steam_settings/fonts/' first,
# if that wasn't found, it will be looked up inside the global folder 'GSE Saves/settings/fonts/'
# default=
Font_Override=
# global font size
# for built-in font, multiple of 16 is recommended, e.g. 16 32...
# default=16.0
Font_Size=16.0

# achievement icon size
Icon_Size=64.0

# spacing between characters
Font_Glyph_Extra_Spacing_x=1.0
Font_Glyph_Extra_Spacing_y=0.0

# background for all types of notifications
Notification_R=0.12
Notification_G=0.14
Notification_B=0.21
Notification_A=1.0

# notifications corners roundness
Notification_Rounding=10.0
# horizontal (x) and vertical (y) margins for the notifications
Notification_Margin_x=5.0
Notification_Margin_y=5.0

# duration/timing for various notification types (in seconds)
# duration of notification animation in seconds. Set to 0 to disable
Notification_Animation=0.35
# duration of achievement progress indication
Notification_Duration_Progress=6.0
# duration of achievement unlocked
Notification_Duration_Achievement=7.0
# duration of friend invitation
Notification_Duration_Invitation=8.0
# duration of chat message
Notification_Duration_Chat=4.0

# format for the achievement unlock date/time, limited to 79 characters
# if the output formatted string exceeded this limit, the builtin format will be used
# look for the format here: https://en.cppreference.com/w/cpp/chrono/c/strftime
# default=%Y/%m/%d - %H:%M:%S
Achievement_Unlock_Datetime_Format=%Y/%m/%d - %H:%M:%S

# main background when you press shift+tab
Background_R=0.12
Background_G=0.11
Background_B=0.11
Background_A=0.55

Element_R=0.30
Element_G=0.32
Element_B=0.40
Element_A=1.0

ElementHovered_R=0.278
ElementHovered_G=0.393
ElementHovered_B=0.602
ElementHovered_A=1.0

ElementActive_R=-1.0
ElementActive_G=-1.0
ElementActive_B=-1.0
ElementActive_A=-1.0

# ############################# #
# available options:
# top_left
# top_center
# top_right
# bot_left
# bot_center
# bot_right
# position of achievements
PosAchievement=bot_right
# position of invitations
PosInvitation=top_right
# position of chat messages
PosChatMsg=top_center
# ############################# #
# ############################# #
# FPS background color
Stats_Background_R=0.0
Stats_Background_G=0.0
Stats_Background_B=0.0
Stats_Background_A=0.6

# FPS text color
Stats_Text_R=0.8
Stats_Text_G=0.7
Stats_Text_B=0.0
Stats_Text_A=1.0

# FPS position in percentage [0.0, 1.0]
# X=0.0 : left
# X=1.0 : right
Stats_Pos_x=0.0

# Y=0.0 : up
# Y=1.0 : down
Stats_Pos_y=0.0
# ############################# #
"#
    )
}

/// Renders the minimal global `configs.main.ini`.
pub fn render_global_main_config(has_avatar: bool) -> String {
    let flag = if has_avatar { "1" } else { "0" };
    format!(
        "[main::general]\nenable_account_avatar={flag}\n\n[main::connectivity]\nlisten_port=47584\n"
    )
}

/// Renders the minimal global `configs.user.ini`.
pub fn render_global_user_config(player_name: &str, steam_id: &str, language: &str) -> String {
    format!(
        "[user::general]\n\n# user account name\naccount_name={player_name}\n\n# Steam64 format\naccount_steamid={steam_id}\n\n# the language reported to the game, default is 'english', check 'API language code' in\n# https://partner.steamgames.com/doc/store/localization/languages\nlanguage={language}\n\n# ISO 3166-1-alpha-2 format, use this link to get the 'Alpha-2' country code:\n# https://www.iban.com/country-codes\nip_country=US\n"
    )
}

fn app_entry(data: &Value, app_id: i64) -> Option<&Value> {
    data.get("data")?.get(app_id.to_string())
}

/// DLC ids from a SteamCMD response: `extended.listofdlc` plus
/// `depots[*].dlcappid`.
pub fn parse_steamcmd_dlc_ids(data: &Value, app_id: i64) -> BTreeSet<i64> {
    let mut ids = BTreeSet::new();
    let Some(raw) = app_entry(data, app_id) else {
        return ids;
    };
    if let Some(list) = raw
        .get("extended")
        .and_then(|extended| extended.get("listofdlc"))
        .and_then(Value::as_str)
    {
        for token in list.split(',') {
            let token = token.trim();
            if !token.is_empty()
                && token.chars().all(|ch| ch.is_ascii_digit())
                && let Ok(id) = token.parse::<i64>()
            {
                ids.insert(id);
            }
        }
    }
    if let Some(depots) = raw.get("depots").and_then(Value::as_object) {
        for depot in depots.values() {
            let Some(depot) = depot.as_object() else {
                continue;
            };
            let Some(value) = depot.get("dlcappid") else {
                continue;
            };
            let parsed = match value {
                Value::String(text) => text.trim().parse::<i64>().ok(),
                Value::Number(number) => number.as_i64(),
                _ => None,
            };
            if let Some(id) = parsed {
                ids.insert(id);
            }
        }
    }
    ids
}

/// Base languages from a SteamCMD response, split and trimmed.
pub fn parse_baselanguages(data: &Value, app_id: i64) -> Option<Vec<String>> {
    let raw = app_entry(data, app_id)?;
    let text = raw.get("depots")?.get("baselanguages")?.as_str()?;
    if text.is_empty() {
        return None;
    }
    let languages: Vec<String> = text
        .split(',')
        .map(str::trim)
        .filter(|language| !language.is_empty())
        .map(str::to_string)
        .collect();
    Some(languages)
}

/// Numeric depot keys from a SteamCMD response, in response order.
pub fn parse_depots(data: &Value, app_id: i64) -> Vec<String> {
    let Some(raw) = app_entry(data, app_id) else {
        return Vec::new();
    };
    let Some(depots) = raw.get("depots").and_then(Value::as_object) else {
        return Vec::new();
    };
    depots
        .keys()
        .filter(|key| !key.is_empty() && key.chars().all(|ch| ch.is_ascii_digit()))
        .cloned()
        .collect()
}

fn python_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => {
            if *flag {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::Null => "None".to_string(),
        other => other.to_string(),
    }
}

fn int_like(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(flag) => Some(i64::from(*flag)),
        Value::Number(number) => number.as_i64().or_else(|| {
            number
                .as_f64()
                .filter(|n| n.fract() == 0.0)
                .map(|n| n as i64)
        }),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// Converts numeric `hidden` flags to strings for `achievements.json`.
pub fn transform_achievements(achievements: &[Value]) -> Vec<Value> {
    achievements
        .iter()
        .map(|achievement| {
            let mut achievement = achievement.clone();
            if let Value::Object(map) = &mut achievement
                && let Some(hidden) = map.get("hidden")
                && !matches!(hidden, Value::String(_))
                && let Some(number) = int_like(hidden)
            {
                map.insert("hidden".to_string(), Value::String(number.to_string()));
            }
            achievement
        })
        .collect()
}

/// Converts Steam Web API stats to Goldberg `stats.json` entries.
pub fn transform_stats(raw_stats: &[Value]) -> Vec<Value> {
    raw_stats
        .iter()
        .map(|stat| {
            let stat_type = match stat.get("type") {
                Some(Value::Number(number)) => {
                    let mapped = match number.as_i64() {
                        Some(1) => "int",
                        Some(2) => "float",
                        Some(3) => "avgrate",
                        _ => "int",
                    };
                    mapped.to_string()
                }
                Some(Value::String(text)) => text.clone(),
                _ => "int".to_string(),
            };
            let default_value = match stat.get("defaultvalue") {
                Some(value) => python_string(value),
                None => "0".to_string(),
            };
            let mut object = serde_json::Map::new();
            object.insert(
                "name".to_string(),
                Value::String(
                    stat.get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ),
            );
            object.insert("type".to_string(), Value::String(stat_type));
            object.insert("default".to_string(), Value::String(default_value));
            object.insert("global".to_string(), Value::String("0".to_string()));
            Value::Object(object)
        })
        .collect()
}

/// Holds the optional Steam Web API key used for achievement lookups.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigGenerator {
    steam_web_api_key: Option<String>,
}

impl ConfigGenerator {
    /// Creates a generator with an optional Steam Web API key.
    pub fn new(steam_web_api_key: Option<String>) -> ConfigGenerator {
        ConfigGenerator { steam_web_api_key }
    }

    /// The configured API key.
    pub fn steam_web_api_key(&self) -> Option<&str> {
        self.steam_web_api_key.as_deref()
    }

    /// Fetches achievements and stats and writes `achievements.json` /
    /// `stats.json`.
    pub fn fetch_achievements(
        &self,
        http: &dyn HttpClient,
        app_id: i64,
        settings_dir: &Path,
        log: &dyn Fn(&str),
    ) {
        let key = self.steam_web_api_key.as_deref().unwrap_or_default();
        fetch_achievements_with_key(http, key, app_id, settings_dir, log);
    }

    /// Generates `steam_settings/` plus global `GSE Saves/settings/` files.
    ///
    /// `dlc_fetcher` is invoked when `options.dlc_list` is empty/missing and
    /// produces `{dlc_id: name}`; `None` behaves like an empty fetch.
    pub fn generate(
        &self,
        http: &dyn HttpClient,
        options: &GenerateOptions,
        dlc_fetcher: Option<&DlcFetcher<'_>>,
        log: &dyn Fn(&str),
    ) -> bool {
        match generate_inner(self, http, options, dlc_fetcher, log) {
            Ok(()) => true,
            Err(err) => {
                log(&format!("Error: {err}"));
                false
            }
        }
    }
}

/// Callback fetching `{dlc_id: name}` for an app.
pub type DlcFetcher<'a> = dyn Fn(i64, &dyn Fn(&str)) -> BTreeMap<String, String> + 'a;

/// Options for [`ConfigGenerator::generate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerateOptions {
    /// Steam app id.
    pub app_id: i64,
    /// Game directory where `steam_settings/` is created.
    pub target_dir: PathBuf,
    /// Language reported to the game.
    pub language: String,
    /// Steam64 id for the global user config.
    pub steam_id: String,
    /// Player name for the global user config.
    pub player_name: String,
    /// Pre-fetched DLC map; `None` triggers `dlc_fetcher`.
    pub dlc_list: Option<BTreeMap<String, String>>,
    /// Pre-fetched cloud save paths.
    pub cloud_save_paths: Option<BTreeMap<String, Vec<String>>>,
    /// Explicit avatar image (`.png`/`.jpg`/`.jpeg`).
    pub avatar_path: Option<PathBuf>,
    /// Skip API calls (achievements/languages/depots).
    pub simple_mode: bool,
    /// Global `GSE Saves` root directory.
    pub gbe_saves_root: PathBuf,
    /// Bundled default avatar (normally `SFF.png`).
    pub default_avatar_path: Option<PathBuf>,
}

impl GenerateOptions {
    /// Options with the predecessor defaults for language, steam id and name.
    pub fn new(app_id: i64, target_dir: PathBuf, gbe_saves_root: PathBuf) -> GenerateOptions {
        GenerateOptions {
            app_id,
            target_dir,
            language: "english".to_string(),
            steam_id: "76561198001737783".to_string(),
            player_name: "Player".to_string(),
            dlc_list: None,
            cloud_save_paths: None,
            avatar_path: None,
            simple_mode: false,
            gbe_saves_root,
            default_avatar_path: None,
        }
    }
}

fn generate_inner(
    generator: &ConfigGenerator,
    http: &dyn HttpClient,
    options: &GenerateOptions,
    dlc_fetcher: Option<&DlcFetcher<'_>>,
    log: &dyn Fn(&str),
) -> Result<(), String> {
    let settings_dir = options.target_dir.join("steam_settings");
    std::fs::create_dir_all(&settings_dir).map_err(|err| err.to_string())?;

    std::fs::write(
        options.target_dir.join("steam_appid.txt"),
        options.app_id.to_string(),
    )
    .map_err(|err| err.to_string())?;
    log("✓ Created steam_appid.txt");

    let explicit_dlcs = options
        .dlc_list
        .as_ref()
        .filter(|dlcs| !dlcs.is_empty())
        .cloned();
    let dlc_lines: BTreeMap<String, String> = match explicit_dlcs {
        Some(dlcs) => {
            log(&format!("✓ Added {} DLCs to config", dlcs.len()));
            dlcs
        }
        None => {
            let fetched = match dlc_fetcher {
                Some(fetcher) => fetcher(options.app_id, log),
                None => BTreeMap::new(),
            };
            if fetched.is_empty() {
                log("No DLCs found (game may have none, or all APIs failed)");
            } else {
                log(&format!("✓ Fetched {} DLCs from API", fetched.len()));
            }
            fetched
        }
    };
    std::fs::write(
        settings_dir.join("configs.app.ini"),
        render_app_config(&dlc_lines, options.cloud_save_paths.as_ref()),
    )
    .map_err(|err| err.to_string())?;
    if options
        .cloud_save_paths
        .as_ref()
        .is_some_and(|paths| !paths.is_empty())
    {
        log("✓ Added cloud save paths");
    }
    log("✓ Created configs.app.ini");

    std::fs::write(
        settings_dir.join("configs.overlay.ini"),
        render_overlay_config(false),
    )
    .map_err(|err| err.to_string())?;
    log("✓ Created configs.overlay.ini");

    std::fs::write(settings_dir.join("configs.main.ini"), render_main_config())
        .map_err(|err| err.to_string())?;
    log("✓ Created configs.main.ini");

    if !options.simple_mode {
        if generator.steam_web_api_key.is_some() {
            generator.fetch_achievements(http, options.app_id, &settings_dir, log);
        } else {
            log("No Steam Web API key - skipping achievements");
        }
        fetch_languages(http, options.app_id, &settings_dir, log);
        fetch_depots(http, options.app_id, &settings_dir, log);
    } else {
        log("Simple mode: skipping API calls (achievements/languages/depots)");
    }

    let controller_dir = settings_dir.join("controller");
    std::fs::create_dir_all(&controller_dir).map_err(|err| err.to_string())?;
    std::fs::write(
        controller_dir.join("controls.txt"),
        DEFAULT_CONTROLLER_MAPPINGS,
    )
    .map_err(|err| err.to_string())?;
    log("✓ Created controller/controls.txt");

    let global_dir = options.gbe_saves_root.join("settings");
    write_global_settings(
        &global_dir,
        &options.player_name,
        &options.steam_id,
        &options.language,
        options.avatar_path.as_deref(),
        options.default_avatar_path.as_deref(),
        log,
    )?;
    log("Config generation complete");
    Ok(())
}

/// Writes/updates the global `GSE Saves/settings` identity files.
pub fn write_global_settings(
    global_dir: &Path,
    player_name: &str,
    steam_id: &str,
    language: &str,
    avatar_path: Option<&Path>,
    default_avatar_path: Option<&Path>,
    log: &dyn Fn(&str),
) -> Result<(), String> {
    std::fs::create_dir_all(global_dir).map_err(|err| err.to_string())?;
    if let Some(avatar) = avatar_path
        && avatar.exists()
        && let Some(ext) = avatar
            .extension()
            .map(|ext| format!(".{}", ext.to_string_lossy().to_lowercase()))
        && matches!(ext.as_str(), ".png" | ".jpg" | ".jpeg")
    {
        std::fs::copy(avatar, global_dir.join(format!("account_avatar{ext}")))
            .map_err(|err| err.to_string())?;
        log("✓ Deployed custom avatar → global settings");
    } else if avatar_path.is_none() {
        let has_avatar = has_global_avatar(global_dir);
        if !has_avatar
            && let Some(default) = default_avatar_path
            && default.exists()
        {
            std::fs::copy(default, global_dir.join("account_avatar.png"))
                .map_err(|err| err.to_string())?;
            log("✓ Deployed default avatar (SFF.png) → global settings");
        }
    }
    let has_avatar = has_global_avatar(global_dir);
    std::fs::write(
        global_dir.join("configs.main.ini"),
        render_global_main_config(has_avatar),
    )
    .map_err(|err| err.to_string())?;
    log("✓ Updated global configs.main.ini");
    std::fs::write(
        global_dir.join("configs.user.ini"),
        render_global_user_config(player_name, steam_id, language),
    )
    .map_err(|err| err.to_string())?;
    log("✓ Updated global configs.user.ini");
    Ok(())
}

fn has_global_avatar(global_dir: &Path) -> bool {
    [".png", ".jpg", ".jpeg"]
        .iter()
        .any(|ext| global_dir.join(format!("account_avatar{ext}")).exists())
}

/// Copies an avatar image to `<settings_dir>/account_avatar.<ext>`.
pub fn deploy_avatar(avatar_path: &Path, settings_dir: &Path, log: &dyn Fn(&str)) -> bool {
    if !avatar_path.exists() {
        log(&format!(
            "Warning: avatar file not found: {}",
            avatar_path.display()
        ));
        return false;
    }
    let ext = avatar_path
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    if !matches!(ext.as_str(), ".png" | ".jpg" | ".jpeg") {
        log(&format!(
            "Warning: unsupported avatar format '{ext}' — skipping (use .png/.jpg/.jpeg)"
        ));
        return false;
    }
    let destination = settings_dir.join(format!("account_avatar{ext}"));
    if std::fs::copy(avatar_path, &destination).is_err() {
        return false;
    }
    log(&format!(
        "✓ Deployed avatar → {}",
        destination
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    true
}

fn fetch_json_with_timeout(
    http: &dyn HttpClient,
    url: &str,
    timeout_ms: u64,
) -> Result<Value, String> {
    let request = HttpRequest::get(url).timeout_ms(timeout_ms);
    let response = http.send(&request).map_err(|err| err.to_string())?;
    if !response.is_success() {
        return Err(format!("HTTP status {}", response.status));
    }
    response
        .json()
        .ok_or_else(|| "invalid JSON response".to_string())
}

/// Fetches achievements/stats with an explicit API key and writes the JSON
/// files next to `settings_dir`.
pub fn fetch_achievements_with_key(
    http: &dyn HttpClient,
    api_key: &str,
    app_id: i64,
    settings_dir: &Path,
    log: &dyn Fn(&str),
) {
    let url = format!(
        "{STEAM_WEB_API_URL}/ISteamUserStats/GetSchemaForGame/v2/?key={api_key}&appid={app_id}&l=english"
    );
    match fetch_json_with_timeout(http, &url, 30_000) {
        Ok(data) => {
            let stats_root = data
                .get("game")
                .and_then(|game| game.get("availableGameStats"));
            let achievements = stats_root
                .and_then(|stats| stats.get("achievements"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if !achievements.is_empty() {
                let transformed = transform_achievements(&achievements);
                if let Ok(json) = serde_json::to_string_pretty(&transformed) {
                    let _ = std::fs::write(settings_dir.join("achievements.json"), json);
                }
                log(&format!("✓ Saved {} achievements", transformed.len()));
            } else {
                log("No achievements found for this game");
            }
            let raw_stats = stats_root
                .and_then(|stats| stats.get("stats"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if !raw_stats.is_empty() {
                let gbe_stats = transform_stats(&raw_stats);
                if let Ok(json) = serde_json::to_string_pretty(&gbe_stats) {
                    let _ = std::fs::write(settings_dir.join("stats.json"), json);
                }
                log(&format!("✓ Saved {} stats", gbe_stats.len()));
            }
        }
        Err(err) => log(&format!("Could not fetch achievements: {err}")),
    }
}

/// Fetches achievements using `generator`'s API key.
pub fn fetch_achievements(
    generator: &ConfigGenerator,
    http: &dyn HttpClient,
    app_id: i64,
    settings_dir: &Path,
    log: &dyn Fn(&str),
) {
    let key = generator.steam_web_api_key.as_deref().unwrap_or_default();
    fetch_achievements_with_key(http, key, app_id, settings_dir, log);
}

/// Fetches supported languages from SteamCMD, falling back to defaults.
pub fn fetch_languages(
    http: &dyn HttpClient,
    app_id: i64,
    settings_dir: &Path,
    log: &dyn Fn(&str),
) {
    let url = format!("{STEAMCMD_API_URL}/{app_id}");
    match fetch_json_with_timeout(http, &url, 15_000) {
        Ok(data) => {
            if let Some(languages) = parse_baselanguages(&data, app_id)
                && !languages.is_empty()
            {
                let _ = std::fs::write(
                    settings_dir.join("supported_languages.txt"),
                    languages.join("\n"),
                );
                log(&format!("✓ Fetched {} languages", languages.len()));
                return;
            }
        }
        Err(err) => log(&format!("Could not fetch languages: {err}")),
    }
    let _ = std::fs::write(
        settings_dir.join("supported_languages.txt"),
        DEFAULT_LANGUAGES.join("\n"),
    );
    log("✓ Created languages file with defaults");
}

/// Fetches depot ids from SteamCMD and writes `depots.txt`.
pub fn fetch_depots(http: &dyn HttpClient, app_id: i64, settings_dir: &Path, log: &dyn Fn(&str)) {
    let url = format!("{STEAMCMD_API_URL}/{app_id}");
    match fetch_json_with_timeout(http, &url, 15_000) {
        Ok(data) => {
            let depots = parse_depots(&data, app_id);
            if !depots.is_empty() {
                let _ = std::fs::write(settings_dir.join("depots.txt"), depots.join("\n"));
                log(&format!("✓ Fetched {} depots", depots.len()));
            }
        }
        Err(err) => log(&format!("Could not fetch depots: {err}")),
    }
}

/// Fetches the DLC map: SteamCMD API first (`listofdlc` + `dlcappid`), then
/// the injected Steam Store fallbacks.
pub fn fetch_dlcs(
    http: &dyn HttpClient,
    app_id: i64,
    store_dlc_ids: &dyn Fn(i64) -> Option<Vec<i64>>,
    dlc_names: &dyn Fn(&[i64]) -> BTreeMap<i64, String>,
    log: &dyn Fn(&str),
) -> BTreeMap<String, String> {
    log(&format!("  DLC: trying SteamCMD API for {app_id}..."));
    let url = format!("{STEAMCMD_API_URL}/{app_id}");
    match fetch_json_with_timeout(http, &url, 15_000) {
        Ok(data) => {
            let ids = parse_steamcmd_dlc_ids(&data, app_id);
            if !ids.is_empty() {
                log(&format!(
                    "  DLC: SteamCMD found {} IDs (listofdlc+depots) — fetching names...",
                    ids.len()
                ));
                let id_list: Vec<i64> = ids.into_iter().collect();
                return dlc_names(&id_list)
                    .into_iter()
                    .map(|(id, name)| (id.to_string(), name))
                    .collect();
            }
            log(&format!(
                "  DLC: SteamCMD API returned no DLC IDs for {app_id}"
            ));
        }
        Err(err) => log(&format!("  DLC: SteamCMD API failed ({err})")),
    }
    log(&format!("  DLC: trying Steam Store API for {app_id}..."));
    match store_dlc_ids(app_id) {
        Some(ids) if !ids.is_empty() => {
            log(&format!(
                "  DLC: Steam Store found {} IDs — fetching names...",
                ids.len()
            ));
            dlc_names(&ids)
                .into_iter()
                .map(|(id, name)| (id.to_string(), name))
                .collect()
        }
        Some(_) => {
            log(&format!(
                "  DLC: Steam Store returned empty DLC list for {app_id}"
            ));
            BTreeMap::new()
        }
        None => {
            log(&format!("  DLC: Steam Store returned no data for {app_id}"));
            BTreeMap::new()
        }
    }
}
