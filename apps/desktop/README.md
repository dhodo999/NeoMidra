# SteaMidra desktop shell

Thin Tauri v2 shell over `crates/sff-gui` and `crates/sff-core`.

## Current slices

### UI shell (Stitch reference)

- Layout and tokens follow `crates/sff-gui/stitch_modern_gui_overhaul`: 232px sidebar
  navigation rail, sticky page header, Material 3 dark/light surfaces, mint accent, and
  responsive collapsed rail on narrow windows.
- Home dashboard shows library/queue/Steam status, a searchable target-game list with
  selection plus Fix/Downgrade handoffs, a LumaCore & Online Setup panel (installed/update
  status, Auto LC Setup with Release/Debug build, LC Online Fix, Multiplayer Fix and
  Deactivate), a compact six-action Quick Start card and a live log preview. The sidebar
  brand mark uses the app icon.
- Home fits one viewport with a two-column card grid (Target Game + LumaCore above Live Log
  + Quick Start); the footer info banner is gone to cut clutter.
- Startup is progressive: the shell paints immediately, cached library games render before
  scanning, and panels show skeleton rows/cards instead of fake zeros or empty states. A
  fast local scan updates the library first, official names refresh in the background
  without overwriting newer scans, Store skeletons appear only when the tab opens, and
  downgrade/recent/update checks wait for Tools or idle time.
- Quick Start acts on the selected target game: Apply Goldberg Emu, Remove SteamStub DRM,
  SteamAutoCrack (safe/full mode picker), DLC Check, Auto Update Games and Crack Files.
  Auto Update Games opens a searchable Let Games Update modal that toggles `setManifestid`
  pins and can install/remove the global `00_LetUpdate_override.lua` helper.
- Windows Tools starts with a compact Steam Client Downgrade panel backed by the cached
  Lightwo downgrade table: chooses an archived Steam build, runs Steam's updater with the
  Wayback package URL, writes `steam.cfg` to block auto-updates, keeps the activity log
  collapsed unless used, and offers Restore updates (removes the block and resets the
  installed manifest version). When `lumacore/status.json` reports an unsupported Steam
  build a warning banner on Home jumps to the downgrade panel.
- Logs collects events from every workspace with ALL/INFO/DEBU/WARN/ERRO filters, copy and
  clear actions.
- The sidebar footer has a Restart Steam button above the Steam connection status line.
- Windows setup gating: without LumaCore, a setup-required banner and inline gates lock
  Add Game, Downgrade, Fix Game and mutation actions while Store/Library/Cloud/Settings stay
  open; Auto LC Setup turns into a disabled "LumaCore Installed" button once current (or an
  optional "Update LumaCore" button when an update exists) with Deactivate always available.
  Linux skips the LumaCore gate.
- Settings is grouped into Theme, Preferences, Paths & Keys, Downloads & Backup and
  Updates & About tabs; Theme offers 12 palettes plus custom background image and accent
  color persisted in `settings.bin`.
- Native file/folder pickers use the Tauri dialog plugin: Add Game, Older Version, Fix
  Game, Cloud Saves, Tools, Settings, custom background and auto-backup path fields have
  Browse buttons (Settings uses Save As for export), with file-type filters and immediate
  persistence for path settings.
- Styles live in `styles.css` (design tokens/common) and `screens.css` (view-specific).

### Library

- Scans Steam libraries for installed games and managed Lua entries, rendering the last
  cached library immediately and refreshing local results before background name enrichment.
- Shows cached/downloaded Steam header covers as data URLs, falling back to the
  resolved Steam Store `header_image` asset URL for hashed/new CDN paths.
- Resolves games with official Steam Store names via batched `GetItems` lookups and
  caches them in `official_store_items.json`, so renamed games match Steam; managed
  entries fall back to cached store metadata or Lua comments instead of `App <id>`.
- Shows the Steam drive's free/total disk space in the header.
- Opens the game folder and removes SteaMidra metadata or deletes a game.

### Store

- Browses and searches the cached SteamTools metadata catalog with sort modes,
  pagination and NSFW filtering; first load and searches show skeleton or keep prior cards
  while running.
- Connects/disconnects a Hubcap API key, refreshes metadata (`games.json`, names and DLC
  names) into the data cache, and falls back to Hubcap library search when the local
  catalog has no match; typed app ids resolve through the public Steam Store API.
- Cards show header cover, tags/DRM/NSFW and source badge, with a Download modal (Add to
  Library through Steam or Native Download with target OS, custom depots/files,
  destination and CM toggle) and "Use in Add Game" to prefill the Add Game form.
  Grid/list views, hide-images and NSFW toggles persist in settings; select mode queues
  multiple games with a chosen source. The depot picker loads appinfo depots and reads
  depot manifests into an expandable file tree for per-file filtering. Streams
  `store-log`, `store-download-log` and `store-download-progress` events. Browse/search
  resolves official Steam Store names/images in batches and merges official
  `storesearch` results, so renamed games are searchable by their current Steam name.

### Add Game

- Local Lua/ZIP or MidraEveryDay/Ryuu/Hubcap/DepotBox source, optional build ID/output root.
- MidraEveryDay loads the local provider key database (`provider_cache/fallback_depotkeys.json`
  or `fallback_depotkeys.json`), merges trionine keys, and refreshes the provider cache
  from the KoriaPolis mirrors once when depots are still missing keys before falling back
  to revobd/ManifestHub branches.
- Shows a download-manager-style task card with game name/app id, state badge, progress
  text/bar and depot/byte details; `Cancel download` only appears while content is
  downloading and logs collapse under Activity log. Streams `add-game-state`,
  `add-game-log` and `download-progress` events.
- Optionally downloads content with the native CDN downloader and Steam CM
  credentials (degrades to no-CM on connection failure). If manifest mirrors lack
  the game's manifest, Lua/key/ACF setup still succeeds and the task card reports
  the game as added to the Steam library with an install-through-Steam note.

### Older Version

- Pins a specific build id for a library game or manual entry: fetches Lua when
  missing, removes depots absent from the build (with `.bak`), stages/pins manifests,
  writes keys and optionally downloads the older build content.
- Options for content download, Steam CM credentials and ACF writing (Windows queues
  ACF updates instead of rewriting the manifest); streams `older-version-log` and
  summarizes pinned depots, removed lines, manifests, ACF and content status.
- Manual manifest overrides (`depot=manifest` lines, or import a saved SteamDB depot
  HTML file) bypass build-pin lookup.
- Opens the app's SteamDB depots page to find build ids.

### Fix Game

- Picks an installed game (or manual app id/folder) and runs the core Fix Game pipeline.
  Emulator mode is a radio-card chooser matching Python (Regular, ColdClient Simple,
  ColdClient Advanced GSE Fork, ColdLoader DLL), with GSE auth/credentials shown only for
  ColdClient Advanced, optional avatar path, and parity pipeline defaults.
- Restore/Undo, DRM check, DLC check (rendered rows with local/depot/unreleased tags),
  Online-Fix Multiplayer Fix and Crack Fix actions, plus Library Fix ACF and Check update
  actions that patch/refresh build, depot manifests and Lua pins from Steam CM/appinfo.
- Advanced tools: SteamStub-only DRM removal through Steamless and SteamAutoCrack runs
  in Steamless-only or full mode using the bundled CLI.
- Streams `fix-log` events while running. Third-party tools (GSE, Steamless) are discovered
  under `SFF_ROOT`, the current/repo root, or the executable parent; set `SFF_DATA_DIR` to
  override the data/cache location.

### Downloads / Queue

- Splits the view into Active Downloads (downloading rows), Download Queue (queued/paused
  and failed rows with retry/remove) and Download History (done queue rows plus persisted
  `download_history.json` entries from the queue, Store direct downloads and Add Game
  native downloads), each with a live count.
- Start the queue (native CDN downloader through persisted Add Game plans), pause/resume the
  queue or a single row, cancel, retry, remove, clear finished and requeue interrupted rows.
  Starting a queue prepares missing plans from each row's source (MidraEveryDay, Hubcap,
  Ryuu, DepotBox or the saved Lua for local rows); finished runs append completed/failed
  history entries.
- Clear history removes done queue rows and persisted history; persisted entries show
  source, timestamp, size, destination with Open folder, and error details.
- Manual and multi-select Store enqueue (`queue_enqueue_many`) and an Add Game option to
  queue a download instead of running it inline; streams `queue-log`, `queue-progress`
  and `queue-state` events.

### Store downloads

- Each game card opens the download modal with source selection (MidraEveryDay,
  Hubcap, Ryuu, DepotBox, Local file), target OS/custom depot and file filters,
  destination/CM toggles, and Add to Library or Native Download actions.
- Choosing Ryuu loads Steam branches from appinfo, with Refresh branches and
  Request branch controls and the selected branch passed to the Ryuu source.
- The Target OS picker is filtered to the game's actual Steam platforms (Windows/
  Linux/All/Custom), keeping the current OS when supported. The Store view also
  shows the provider depot-key cache status (ready/unavailable, size, last
  attempt/success and last error) and refreshes after Tools cache actions.
- Opening the modal checks CrakFiles for the game and shows a crack banner; when the
  crack build differs from the latest cached build it offers Download Older Version
  (pre-filling App ID, Build ID and name in the Older Version view) plus a Crack
  instructions link when the catalogue lists one.

### Cloud Saves

- Scans Steam accounts/userdata games and save folders from Steam userdata, the
  Ludusavi manifest, emulator folders and per-app custom save paths.
- Shows per-entry backup progress (`cloud-backup-progress`), remembers the backup
  root separately for local folders and rclone remotes, and the rclone panel offers an
  executable picker/setting, provider preset chips and config save.
- Backs up selected locations and restores scanned backups locally, through the
  Google Drive API (Connect/Disconnect uses the loopback OAuth flow), or through an
  rclone remote (bundled/PATH rclone, with List remotes, Test remote and Open config);
  saved backups are browsed per location/game with restore safety copies.
- Auto Backup panel saves the watcher interval and provider (local/rclone/Drive),
  runs a manual backup now, and the background watcher backs up the active account
  on the saved interval.
- Custom save path editor per app id and `cloud-log` event streaming.

### Home & Older Version

- Library removal matches the predecessor: Lua-only removes the Lua file and saved
  Lua entry, while Full removal also cleans saved-Lua depot manifests from staging
  and both depotcache folders plus SLSsteam `AdditionalApps`/`ManifestIds` entries
  (keeping saved Lua so the game can be reinstalled); ACF/manifests/keys/folder are
  removed as before.
- Startup checks `Steam/config/lua` for legacy SteamTools/OST Lua files and offers a
  one-time move into `config/stplug-in`, remembering moved/dismissed names in
  `lua_folder_migration_known`. Fix Game pre-fills the player name and Steam ID from
  the global `GSE Saves/settings/configs.user.ini` when fields are still at defaults.
- Home target game can switch from Steam library to a folder outside Steam (folder
  picker, editable name, optional numeric App ID); non-numeric targets hide/disable
  numeric-ID actions and Fix Game accepts app id 0 for outside games.
- Older Version offers Unlock Updates for the entered App ID, preserving existing
  LetUpdate selections while unpinning the target.

### Tools & Linux Setup

- DLC unlockers: picks a library game or manual app/folder, checks platform and
  installed CreamAPI/SmokeAPI/Uplay R1/R2 state, installs (resolving/downloading
  release DLLs) and uninstalls with active-unlocker settings persistence.
- Linux tools: SLSsteam status, headcrab setup, SLSsteam hash repair, Steam update
  block/unblock, executable permission fix, flat-file repair, SteamOS Gaming Mode
  patching and Deck SafeMode toggle; streams `tools-log`.
- Utility actions: LumaCore AppList id management (including per-id chip removal),
  Steam update blocking, per-game LetUpdate overrides, config.vdf depot-key
  extraction, Steam restart, Start Menu and Explorer context-menu registration,
  recent files, and provider cache update/submit/reset, plus Update all manifests
  with a per-game exclusion picker for installed AppList games; streams `utility-log`.
- Linux Guide page covers SLSsteam overview, prerequisites, SteamOS/Deck notes,
  Gaming Mode setup, troubleshooting and external guides (nav entry hidden off Linux).
- Add Game has Recent Files and Bulk Import panels: folder scan plus batch import of
  `.lua`, `.zip`, `.rar`, `.7z` and `.manifest` files with streamed `batch-log`.

### Shell integration & updates

- Single-instance guard: the first desktop process listens on loopback port `47821`;
  later launches (plain, `-f/--file <path>` or `midra://download|install|download/install/{appId}`)
  forward SHOW/FILE/URI messages to it and exit. Deep links and files open pre-filled in
  Add Game.
- `midra://` protocol registration on Windows via `HKCU\Software\Classes\midra`
  (status/register/unregister from Settings -> About & Updates).
- GitHub release update check with latest/current versions, release page link and an
  optional startup check driven by the `auto_update_check` setting.
- The Settings tab has an About & Updates section plus protocol status controls.

### Tray & notifications

- System tray icon with Show SteaMidra, a Recent Games submenu (up to five recent
  files that reopen in Add Game) and Quit SteaMidra; left-click restores the main window.
- `close_to_tray` (on by default when unset; its checkbox reflects that default) hides
  the window when the close button is pressed and shows a one-time tray hint notification
  when notifications are enabled; Quit SteaMidra exits explicitly.
- `enable_notifications` gates desktop notifications (Tauri notification plugin with
  `notification:default`) for Add Game metadata/native downloads, Store native
  downloads, queue run completion or failure, and the tray hint.

### Languages

- The `language` setting is a dropdown covering all supported locales plus `Auto`.
- Translations load from the shipped `locales/webui_*.json` files through
  `sff-core::i18n` and `sff-gui::LocaleService`, with English per-key fallback.
- Switching language applies live (no restart): static and newly created UI text and
  placeholder/title attributes are translated, and right-to-left locales switch the
  document direction. Override the locale folder with `SFF_LOCALES_DIR`.

### Settings

- Lists `settings.bin` preferences through `sff-gui::SettingsService`.
- Masks encrypted secrets in the list, decrypts on demand, validates booleans.
- Paths & Keys includes dedicated provider key fields with Save/Test Ryuu buttons, a Ryuu free-account Discord login window (with an explicit non-affiliation/usage disclaimer), session status and Logout
  and a global GBE avatar preview/apply flow (`GSE Saves/settings/account_avatar.*`).
- Custom background images are copied into the data folder (`webui_custom/`) with
  size/format validation, and Updates & About offers Replay tutorial backed by
  `tutorial.js` with step highlighting across views.
- Paths & Keys includes Import legacy SteaMidra data: detects a legacy data folder
  (`%LOCALAPPDATA%/SteaMidra`, folder beside the executable, `STEAMIDRA_LEGACY_DIR`
  or manual picker), reports file/saved-Lua/manifest counts, and copies known data
  (settings + encryption key, recent files, queues/history, caches, provider keys,
  saved Lua, manifests, store metadata, custom appearance) with an optional overwrite
  toggle and per-file skip/error reporting.
- Export/import versioned settings JSON (secrets excluded from exports by default)
  and test saved Ryuu reseller/API keys against the probe endpoint.
- Saving a valid Steam path updates the live library service. Data directory is
  shown read-only (override with `SFF_DATA_DIR`).

## Build / run

```bash
cargo build --manifest-path apps/desktop/Cargo.toml
cargo test --manifest-path apps/desktop/Cargo.toml
cargo run --manifest-path apps/desktop/Cargo.toml
```

### Packaging / installers

Tauri bundling is enabled in `tauri.conf.json`:

- Windows: NSIS (`installer-hooks.nsh`) and MSI.
- Linux: deb and AppImage.
- Resources bundled into the install: `locales`, `data/manifest.yaml`,
  `resources/dlc_unlockers`, `third_party`, `third_party_licenses`, `LICENSE`,
  `SFF.png` and `THIRD_PARTY_NOTICES.md` (including the
  `steamkit-rs` LGPL-2.1 notice and local-patch note in
  `third_party_licenses/steamkit-rs.*`).
- `resolve_app_root` in `src/main.rs` finds resources from a packaged layout
  (Windows exe folder, Linux `../lib/<binary>` / AppDir `usr/lib` paths) as well as
  source/dev checkouts.

Build installers locally (requires Node/npx for the Tauri CLI):

```bash
# Windows
cd apps/desktop
npx --yes @tauri-apps/cli@2.13.1 build --bundles nsis,msi

# Linux
cd apps/desktop
npx --yes @tauri-apps/cli@2.13.1 build --bundles deb,appimage
```

Artifacts land under `apps/desktop/target/release/bundle/` (`nsis`, `msi`, `deb`,
`appimage`). `.github/workflows/desktop-release.yml` runs the same builds on `v*`
tags and manual dispatch and uploads them as artifacts.

**Legacy installer upgrade rule:** `installer.nsi` is the Tauri CLI 2.13.1
template with a pre-page hook so backup runs before Tauri's reinstall page can
invoke an old uninstaller. The hooks detect an older Python-era SteaMidra install
(registry/InstallDir or `%LOCALAPPDATA%\SteaMidra` with `SteaMidra_GUI.exe`), copy
known user/game data (`settings.bin`, encryption key, saved Lua, manifests, caches,
queues/history, store metadata, etc.) to `%APPDATA%\SteaMidra_legacy_backup`, let
the old uninstaller/in-place cleanup remove the old folder, install the latest
build, then merge the backup into `%APPDATA%\SteaMidra` without overwriting
existing newer files. The backup folder also appears as a legacy-import candidate
in Settings. Keep `@tauri-apps/cli` pinned to 2.13.1 while using this template.

Set `SFF_DATA_DIR` to override the data directory (`%APPDATA%/SteaMidra` on Windows,
`~/.local/share/SteaMidra` otherwise). The shell lives outside the root cargo
workspace so headless CI stays free of WebKit/Tauri system dependencies.

### Installer upgrade requirement

When packaging detects an existing legacy SteaMidra installation, the installer must
back up the old files first — saved depots/manifests, Lua files, ACFs, settings,
download queue/history and caches — then install the latest version, and finally
uninstall/remove the old version so the latest build replaces it without losing user
or game data.
