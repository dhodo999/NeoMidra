# SteaMidra

SteaMidra is a native Rust desktop application for setting up Steam games with Lua scripts, manifests, depot keys, emulators and DLC tools. It writes the required files into your Steam folder, manages libraries, downloads game content, applies game fixes and backs up saves. It does not replace or crack Steam itself.

The desktop app is built with Tauri v2 and the Rust `sff-core` engine. It runs on Windows 10/11 and Linux.

> **Educational use only. Use at your own risk.** Some antivirus tools flag bundled emulator/unlocker binaries as generic false positives. The source is open for verification. If needed, add the SteaMidra install folder to your antivirus exclusions.

---

## Install

Download the latest release from the [releases page](../../releases/latest):

- **Windows setup (`SteaMidra_<version>_x64-setup.exe`)** — recommended NSIS installer. Installs per-user to `%LOCALAPPDATA%\SteaMidra`, creates shortcuts, and handles upgrades from older Python or Rust builds by backing up user/game data to `%APPDATA%\SteaMidra_legacy_backup`, removing the old installation, installing the latest build and merging the backup into `%APPDATA%\SteaMidra` without overwriting newer files.
- **Windows MSI (`SteaMidra_<version>_x64_en-US.msi`)** — Windows Installer package for managed deployment or when you prefer MSI. Installs the same app, but the legacy backup/migration flow is only built into the NSIS setup; use the `.exe` when upgrading an old Python-era install.
- **Linux AppImage (`SteaMidra_<version>_amd64.AppImage`)** — portable single-file app for x86_64, no install required (`chmod +x` and run). Recommended for most Linux users and SteamOS/Steam Deck; needs FUSE, or run with `--appimage-extract-and-run`.
- **Linux deb (`SteaMidra_<version>_amd64.deb`)** — Debian/Ubuntu package for x86_64 that installs system-wide and declares the WebKitGTK/runtime dependencies (`sudo apt install ./SteaMidra_<version>_amd64.deb`).

Linux packages need the usual WebKitGTK runtime dependencies; the `.deb` declares them for Debian/Ubuntu. The AppImage is portable.

### Upgrading from the legacy Python build

- The Windows NSIS installer handles the replacement automatically and keeps a copy of the old data.
- The backup folder also appears as a legacy-import source in **Settings → Paths & Keys → Import legacy SteaMidra data**.
- You can also point that panel at any old SteaMidra folder to copy settings (including encrypted keys), saved Lua, manifests, queues/history, caches, provider keys and store metadata.

---

## Features

- **Home** — pick an installed Steam game or a game folder outside Steam, run LumaCore/Online Setup, quick actions and a live activity log.
- **Store** — browse/search the local catalog or Hubcap, refresh metadata, inspect platforms/target OS, choose depots/files, add games through Steam or download natively, and see crack availability with direct Older Version prefill.
- **Library** — scan Steam libraries and managed Lua entries, show official names/covers/disk usage, launch/install through Steam, create Start Menu shortcuts, Fix ACF, check updates, open folders, remove metadata or delete files.
- **Add Game** — local `.lua`/ZIP/archive import, MidraEveryDay/Hubcap/Ryuu/DepotBox providers (Ryuu works with API/reseller keys or a saved Discord login), optional content download or queueing, recent files and bulk folder/archive import.
- **Older Version** — pin a Steam build ID, manage manifest overrides (including saved SteamDB HTML import), download manifests/content, and unlock updates.
- **Fix Game** — emulator modes (Regular, ColdClient Simple/Advanced GSE Fork, ColdLoader DLL), Goldberg setup, SteamStub/Steamless removal, SteamAutoCrack, DRM/DLC checks, Online-Fix search/open, Crack Fix catalogue and restore/undo.
- **Downloads** — Active Downloads, Download Queue and Download History with pause/resume/cancel/retry/requeue/clear controls and persistent history.
- **Cloud Saves** — Steam userdata, Ludusavi and emulator/custom save scanning with grouped locations, local/rclone/Google Drive backup, restore safety copies, progress events and auto-backup watcher.
- **Tools** — CreamAPI/SmokeAPI/Uplay DLC unlockers, Linux setup/hash-fix/update-block/permissions/flat-file repair/Gaming Mode/Deck SafeMode, AppList management, LetUpdate overrides, VDF key extraction, provider cache actions, Steam client downgrade and utilities.
- **Linux Guide** — SLSsteam overview, prerequisites, SteamOS/Deck notes, Gaming Mode setup and troubleshooting links.
- **Settings** — themes/custom background, global GBE avatar, dedicated encrypted provider key fields (including Ryuu free-account Discord login, which is unofficial and subject to Ryuu's rules and daily limits), legacy data import, settings export/import, auto-backup, locale translations, updates/about and replayable tutorial.
- **Shell integration** — single-instance loopback forwarding, `midra://` protocol registration, launch arguments/deep links, system tray (Show/Recent Games/Quit), close-to-tray and desktop notifications.

On Windows, LumaCore handles ownership injection. On Linux, SteaMidra uses SLSsteam plus SLScheevo instead.

---

## Build from source

Requirements:

- Rust toolchain pinned in `rust-toolchain.toml` (`1.100.1`; `rustup` installs it automatically)
- Node.js (only for UI tests and Tauri packaging CLI)
- Linux desktop build dependencies: `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `libssl-dev`, `libxdo-dev`, `patchelf`

```bash
# Desktop app (dev)
cargo run --manifest-path apps/desktop/Cargo.toml

# Desktop build + unit tests
cargo build --manifest-path apps/desktop/Cargo.toml
cargo test --manifest-path apps/desktop/Cargo.toml

# Workspace engine/CLI checks
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --jobs 2

# Desktop UI helper tests
node --test apps/desktop/tests/*.test.mjs
```

### Installers

```bash
cd apps/desktop

# Windows
npx --yes @tauri-apps/cli@2.13.1 build --bundles nsis,msi

# Linux
npx --yes @tauri-apps/cli@2.13.1 build --bundles deb,appimage
```

Artifacts are written under `apps/desktop/target/release/bundle/`. The `Desktop Release Artifacts` GitHub workflow builds both platforms on `v*` tags (and manual dispatch) and attaches the installers to the GitHub Release.

### CLI

```bash
cargo build -p sff-cli --release
./target/release/SteaMidra --help
```

The `SteaMidra` CLI exposes the same engine: `add-game`, `remove-game`, `fix-game`, `download depot`, `queue run`, `cloud`, `settings`, `library scan`, `acf`, `lua`, `pins`, `dlc`, `manifest`, `steamauto`, `online-fix`, `unpack`, `crack-fix`, `gen-emu`, `older-version`, `linux`, `update`, `steam-updates` and related subcommands.

### Data locations

- Windows data directory: `%APPDATA%\SteaMidra` (override with `SFF_DATA_DIR`)
- Linux data directory: `~/.local/share/SteaMidra`
- Resource root override: `SFF_ROOT`; locale override: `SFF_LOCALES_DIR`

---

## Project layout

| Path | Purpose |
|---|---|
| `crates/sff-core` | Pure engine: VDF/ACF, settings/secrets, manifest protobuf/decryption/chunks, provider fetch ladders, native CDN downloader, Lua handling, fix-game pipeline, DLC tools, cloud saves, Linux helpers and more |
| `crates/sff-gui` | Tauri-facing service layer with injectable/offline seams and tests |
| `crates/sff-cli` | `SteaMidra` headless CLI |
| `apps/desktop` | Tauri v2 desktop shell, plain HTML/CSS/JS UI, NSIS hooks/template and packaging config |
| `third_party` | Bundled external tools/binaries |
| `locales` | UI translation bundles |
| `data/manifest.yaml` | Bundled Ludusavi save-path manifest |
| `resources/dlc_unlockers` | Bundled DLC unlocker DLLs |
| `third_party_licenses` | Third-party license texts (including `steamkit-rs` LGPL-2.1) |
| `docs` | User/developer documentation and rebuild plan |

---

## Documentation

- [Documentation index](docs/README.md)
- [Setup Guide](docs/SETUP_GUIDE.md)
- [User Guide](docs/USER_GUIDE.md)
- [Linux Setup](docs/LINUX_SETUP.md)
- [Troubleshooting](docs/TROUBLESHOOTING.md)
- [Third-party notices](THIRD_PARTY_NOTICES.md)
- [Full third-party details](docs/Third-party%20notices.md)
- [Changelog](CHANGELOG.md)
- [Rust rebuild plan](docs/RUST_REBUILD_PLAN.md)

---

## Credits and license

Made by Midrag and his brother. SteaMidra integrates with or bundles third-party tools and services owned by their respective authors; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and [docs/Third-party notices.md](docs/Third-party%20notices.md). `steamkit-rs` is used under LGPL-2.1-only; its license and local patch notice are in `third_party_licenses/steamkit-rs.*`.

SteaMidra's own source code is licensed under the GNU General Public License v3.0 (`GPL-3.0-or-later`). Third-party components keep their original licenses and are not relicensed as SteaMidra code.
