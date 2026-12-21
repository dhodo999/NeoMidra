## 6.11.0

### Added

* SteaMidra is now a native Rust desktop application: the Tauri v2 shell runs on the Rust engine instead of the Python/PyQt build, with Windows NSIS/MSI and Linux deb/AppImage installers.
* Full desktop workflow: Home target selection (Steam library or game folders outside Steam), Store catalog search and Hubcap fallback, direct library/native downloads with depot and file pickers, Library management, Add Game with recent files and bulk import, Older Version downgrades, Fix Game emulators/DRM/DLC/Online-Fix/Crack Fix tools, persistent download queue and history, Cloud Saves (local, rclone, Google Drive), DLC unlockers and Linux tools, Linux Guide, provider key settings, themes/custom background/avatar, locale translations, Logs, single-instance handling, system tray and notifications.
* Packaging ships bundled locales, third-party tools and license notices (including the steamkit-rs LGPL-2.1 notice). Windows NSIS upgrades detect older Python-era installs, back up user/game data, remove the old version, install the latest build and merge the backup into the new data directory without overwriting newer files.
* Settings includes legacy SteaMidra data import for copying settings, saved Lua, manifests, queues, caches and provider keys from an older folder.
