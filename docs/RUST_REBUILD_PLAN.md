# Rust Rebuild Plan — Priority Order

Target: replace the Python implementation with a Rust workspace, port by port, each port
starting with tests that capture the Python module's observable behavior. Python keeps
shipping until a crate reaches parity with the module it replaces.

Priority is set by three things, in order: **leverage** (how many modules depend on it),
**testability** (can it be proven with fixtures, no Steam/network/GUI), and **silent
failure risk** (a bug here corrupts user data or downloads the wrong bytes).

Sizes below are the Python line counts being replaced, for scoping only.

## Status

- 0.1 done — workspace, `rust-toolchain.toml`, CI (`rust.yml`), gates green.
- 0.2 done — `crates/sff-core` modules `vdf` (18 tests), `acf` (10 tests),
  `library` (8 tests), `ini_config` (line-preserving edit), `yaml` wrapper (6 tests,
  `serde_yaml_ng` 0.10, YAML 1.2 documented; `named_ids` moved to P1), all against the
  real appmanifest fixture.
- 0.3 done — `secret_store` (15 tests: SecretBox vectors + keyring session/fallback with
  injected backend, `keyring` 4.2 `v1` platform stores), `settings` (17 tests incl. JSON
  export/import and keyring-backed hidden values), `settings_keys` (4 tests, 78-entry
  registry).
- Decisions: `serde_yaml_ng` 0.10 for YAML, `keyring` 4.2 (v1 stores incl. zbus Secret
  Service) for the OS keychain, `proptest` 1.12 for property tests (3 invariants in
  `tests/properties.rs`: YAML round-trip, SecretBox round-trip, archive path safety).
  GUI shell: Tauri v2 chosen for P4.3, deferred until the engine is complete.
- 0.4 done except `disk_utils` — `cache` (9 tests), `archive` (11 tests, ZIP only, no 7z/rar yet; Windows drive-prefix sanitizer hardening caught by proptest), `recent_files` (6 tests), `i18n` (6 tests). `integrity.py` is unused
  in the Python tree (no callers outside itself), so it moves to P2. `disk_utils`
  (Windows drive probing, BitLocker/manage-bde, filesystem type) moves to P3 where the
  Windows OS crates belong.
- 0.5 done — `crates/sff-cli` builds the `SteaMidra` binary skeleton with manual arg
  parsing, usage/exit codes (0 ok, 1 runtime, 2 usage), `--version`, `steam-path`,
  `steam-updates status|block|unblock`, `cloud list-games|list-backups`,
  `queue list|enqueue|pause|resume|cancel|retry|clear|requeue`,
  `cloud backup-steam|restore-steam|scan-rclone|backup-rclone|authorize-drive`,
  `fix-game <app_id> <game_dir> <gbe_saves_root> <cache_dir> <third_party_dir>`, and
  `add-game <steam_path> <app_id> [options]` (local Lua/ZIP or provider fetch ->
  pins -> manifests -> install Lua/keys/ACF/library), `remove-game <steam_path>
  <app_id> [--full] [--remove-keys]` (Lua/ACF/manifest/key cleanup scopes),
  `download depot <app_id> <depot_id> <manifest_gid> <depot_key_hex> <output_dir>`
  (Steam CM credentials enabled by default, `--no-cm` opt-out), and `queue run
  <data_dir> <plans_dir> <output_root>` over the worker pool with persisted plans
  (injectable `CliRuntime`); 8 end-to-end binary tests + 8 runtime-injected
  cloud/fix-game/add-game/remove-game/download/queue-run tests.
- P0 is complete.
- P1.1 done — `crates/sff-core/src/manifest.rs` (9 tests): section parsing, prost
  decode of payload/metadata/signature, AES-256 filename decryption verified against
  OpenSSL-generated vectors, payload CRC checked against Python `zlib.crc32` values,
  ZIP-wrapped manifests, decrypt+save.
- P1.2 done — `filetree.rs` (7 tests, nested tree + predecessor JSON shape) and
  `Manifest::mappings(key)` (4 tests: decrypted rows, chunk descriptors, raw names
  without key, wrong-depot-key probe, feeds the tree).
- P1.3 done except `manifestor.py` (WebEngine automation -> P4) — `resolve` (9 tests incl.
  local-strategy slot), `update_check` (8 tests), `html_import` (7 tests),
  `manifesthub_key` (3 tests: key validity, resolution outcomes, pasted key),
  `collections` (4 tests: Web API POST form + child parsing), `downloader` (11 tests:
  search dirs, exact/latest local lookup, preseed/copy, stale cleanup, raw/zip writes
  with magic check, LuasTools/Hubcap/GitHub/ManifestHub ladder, batch resolve +
  manifest-id loop with pins and local fallback).
- P3.1 / P3.4 in progress — `steam_tools` (5 tests: Lua install/overwrite, manifest name
  split, config depotcache sync, Lua + stray removal, ACF/manifest deletion counts),
  `library_scanner` (6 tests: multi-library scan flags, extra-library mode, orphaned
  applist ids, JSON counts, text report sorting/sections, export), `steam_path` (5 tests:
  validation, Linux candidates, Linux probe order, probe chain + errors, manual fallback +
  change detection), `processes` (5 tests: real spawned-process detection/kill, elevation,
  steam.exe resolve, launch paths), `registry` (2 tests: absent keys, real key read on
  Windows), `disk_utils` (4 tests: readable-filesystem set, full classification decision
  table, Steam library discovery in candidate order + dedup, system drive probe),
  `dlc_unlockers` (6 tests: game/write/file validation, disk-space gate via `sysinfo` disk
  free space, app/DLC id bounds, file-in-use probe, Steam API DLL discovery + architecture
  incl. root-backup precedence, depth/path-sorted locations), `uplay_unlockers` (6 tests:
  predecessor JSONC config layout, R1 install/uninstall roundtrip, R1 missing-DLL errors
  incl. backup-before-unlocker-check, R2 backup-only install + stray DLL cleanup, R2
  missing target, `is_installed` requires config + backup). Deps landed: `sysinfo`
  (features `system` + `disk`), `windows-sys` (cfg(windows)). Remaining in P3.1: Linux
  `steam_process.py` (stop/start Steam); in P3.2: LumaCore injection; P3.3 SLS/Linux;
  `dlc_unlockers` remainder: CreamAPI/SmokeAPI installers, resources downloader, manager —
  now landed: `dlc_cream_smoke` (9 tests: CreamAPI INI layout + install/uninstall roundtrip +
  validation/provider errors + nested config detection, SmokeAPI JSON layout + multi-location
  install/uninstall + CreamInstaller name precedence + missing location/DLL errors +
  Koaloader/proxy detection and proxy cleanup before install), `dlc_releases` (5 tests:
  release URLs, 3-depth DLL directory search, cache/local resource precedence + alt DLL
  names + arch miss, local > cache > GitHub release ZIP extraction, missing zip asset /
  unknown type), `unlocker_manager` (3 tests: platform detection + Steam default, platform
  compatibility + enum strings/parse, active-unlocker settings roundtrip + invalid values).
- P3.6 in progress — `game_overrides` (6 tests: global template render with sorted/dedup
  depot list + empty comment, install/remove/apply + exclusion readback, old-format
  migration triggers, excluded-depot JSON line parsing incl. non-digit filtering and bad
  input, per-game override write/remove incl. legacy path, settings map roundtrip/toggle +
  non-string/bad JSON tolerance), `shortcuts` (5 tests: Start Menu and `.desktop` filename
  sanitizers, Linux exec command flatpak > SLSsteam `LD_AUDIT` > plain steam, `.desktop`
  content + creation with 0755 on Unix, Windows PowerShell shortcut script with/without
  icon, invalid app id rejection). Icon fetching/cropping stays unported (needs an image
  crate). Remaining in P3.6: `crack_fix`, `online_fix`, `game_specific`, `steamauto`,
  `fix_game/*`, `auto_update_defaults` wiring, `game_list_fallback` — landed since:
  `launch_options` (6 tests: active SteamID3 MostRecent/Timestamp precedence + file read,
  localconfig active-account/fallback resolution, case-insensitive read, level creation +
  existing key casing preservation, Steam-running guard + broken-structure refusals,
  `-onlinefix` toggle add/remove/messages + write failure), `auto_update_defaults` (1 test:
  Windows-only setting parsing bool/string/false), `crack_fix` (7 tests: exact then
  substring search case-insensitive + missing names, badge union sort, prompt label with
  build/badge omission, matches + sorted rest split, HTTP fetch success/failure paths).
  Download/extraction halves of `crack_fix` (pixeldrain, password zip, 7-Zip/WinRAR) stay
  pending. `online_fix` landed (10 tests: canonical game URL normalization incl. `/url?q=`
  redirects, query stripping and protocol-relative links, `href` extraction with dedup,
  title normalization + scoring cases matching Python `SequenceMatcher` ratios, `quote`
  URL builders, direct search best-match/threshold/headers/status handling, discovery
  fallback across engines + headers + threshold, once-only notice flag setting, archiver
  detection order on Windows/Linux). Archive extraction with backup and browser opening
  stay unported. `fix_game_cache` landed (7 tests: cache subdir creation, app-info JSON
  roundtrip + indent/field order, unknown-field/partial/bad-file tolerance, Lua DLC-pair
  regex parsing, Goldberg version trim + DLL presence checks incl. Linux native, PICS
  JSON roundtrip + bad file, clear keeps Goldberg files). `strings` landed (2 tests:
  version/repo constants, base64-decoded provider API key). `steamauto` landed (8 tests:
  CLI path lookup bundle-then-root, executable snapshot/restore with missing-backup
  warning + backup dir cleanup, legacy config cleanup preserving order, base-config
  tolerance, API-key injection from hidden setting/default/existing, run-config modes +
  writable fallback dir and seed copy). `serde` derive + `serde_json` `preserve_order`
  added. `steamstub` landed (7 tests: Steamless lookup order Windows/Linux incl. APPDATA
  and nested fallbacks, skip rules for backup dirs/artefacts/names, eligible exe filtering
  with engine markers + tiny-nested rule + size sort, flags and backup/unpacked paths,
  output classification, restore file/directory roundtrip with skip dirs, availability by
  platform/runtime). `gse_tool_updater` landed (6 tests: staging dir platform mapping,
  Windows release asset selection passes + headers + bad responses, Linux asset passes,
  Windows ZIP extraction under exe prefix + version file + failure logs, Linux single
  binary staging + unsupported format, availability/bundled lookup/ensure/needs-update
  flow incl. staged shortcut and Linux extensionless rule). `goldberg_updater` landed
  (7 tests: release asset exact-name then platform-fallback selection + headers + errors,
  files_to_extract mappings/order, extracted-file copy with exact-path preference, name
  fallback and Unix exec bits, bundled Windows/Linux fallback copy + version marker, cached
  ensure short-circuit and offline keep, injected-extractor download + version update +
  needs_update, download/extractor failure fallbacks). 7z/tar.bz2 decoding stays behind the
  injected `Extractor` until archive crates land. `goldberg_applier` landed (9 tests:
  Steam API detection paths + main-exe filtering, PE machine checks incl. ARM64/bad
  headers + bitness signals/default, interface scan + `steam_interfaces.txt`, regular
  apply with backups/interfaces/overwrite + missing-cache/no-DLL messages, Linux `.so`
  apply + errors, Linux main-binary ELF/exec selection with injected exec check, ColdClient
  loader deploy restoring previous backups/deploying DLLs/extra_dlls/ini, ColdLoader DLL
  deploy + coldloader.ini + appid + full restore incl. proxy size rule and SteamStub
  backup skip, retry-copy logging/backoff). Desktop shortcut creation is a helper the
  caller invokes (not auto-run inside deploy). `config_generator` landed (10 tests: main/
  overlay/global template renders, app config with DLC + cloud-save sections and example
  fallback, legacy user config + controller/language constants, SteamCMD DLC/language/
  depot parsers, achievements/stats transforms, HTTP fetches incl. failure fallbacks,
  DLC fetch SteamCMD-first then injected store fallback, GSE Saves root mapping, simple-
  mode generate writing all offline files + default avatar, non-simple generate with
  fetcher/avatar/failure path). Ordering note: cloud-save platforms follow BTreeMap order
  rather than insertion order. `fix_game_service` landed (15 tests: enum strings/parse,
  PICS launch-config OS filtering + order, DRM check states/logs, launch script generation
  from PICS on Windows/Linux-native/Linux-Wine incl. Lutris file, ColdClient loader and
  main-exe fallbacks, Lutris template content, top-level exe closing with injected killer,
  restore reporting incl. nothing-to-revert message, GSE exe lookup + tool staging +
  user-ini fixup, Lua cache helper, full `FixGameService::fix_game_with` pipeline over an
  injectable `FixGameBackend` with DRM abort/force, Goldberg update/fallback, config
  generation/GSE branches, SteamStub hook, emulator apply and launch scripts, plus
  `run_gse_config_with` staging/log/copy/timeout/exit handling; `DefaultFixGameBackend`
  Steamless discovery/unpack wiring + CLI `fix-game` command). `steamstub` now has the
  injected unpack runner (Windows/dotnet/wine command shapes, backup/replace/failure
  logs, directory scan) and `process_runner` has the concrete SteamStub adapter.
  Remaining process-spawn wiring: `game_specific::run_gen_emu` external tool run.
  `game_specific` (9 tests) and `store_metadata` (8 tests, port of
  `sff/game_list_fallback.py`) landed. P3.6 complete except process-spawn
  halves (`run_gen_emu` external tool run, Steamless run) that stay with the
  CLI process layer. Also landed: `lumacore` (5 tests), `linux_tools` (5 tests),
  `backup`+`uri_handler` (4 tests), `cli_utils` (3 tests), `manifest_preserver`
  (4 tests), `lua_manager`+`update_pins`+`named_ids` (5 tests), `updater`+
  `integrity` (4 tests), `steam_store`+`pixeldrain`+`lua_choices` (6 tests),
  `native_downloader` (8 tests: sequential-compatible API, bounded parallel workers with progress/cancellation, local fixture HTTP server end-to-end; concrete `cdn_session` discovery/parser/cache/credentials, 3 tests),
  `steam_client` (5 tests) and high-level `get_ryuu`/`get_hubcap`/`get_depotbox`
  wrappers (4 tests), `lua_provider` helper/contributor pipeline (8 tests),
  `store_browser` Hubcap client (8 tests), `http_utils` (5 tests),
  `linux_steam_process` (5 tests), `yaml_config` (7 tests), `install_guard`
  (4 tests), `ddmod_launcher` + `dotnet_utils` installer orchestration (4 tests),
  `desktop_shortcuts` (4 tests, adds `image` crate), `linux_download` (5 tests),
  `slssteam` (10 tests: paths/update/headcrab/migration + hash-mismatch reset-repatch flow and startup update notification guards), `cloud_saves` local backup/restore helpers (7 tests), `depot_downloader` pure DDMod helpers (8 tests), Linux helpers `permissions`/`slscheevo`/`flat_file_repair`/`steamless` (7 tests), `steam_updates` (3), `progress` (3), `lumacore_setup` (9), `google_drive` DriveClient trait + `backup_save_location_gdrive` (7), concrete `HttpDriveClient` + OAuth token/config/refresh helpers (4), loopback callback server + browser launch + `authorize_drive` flow (5), rclone helpers (4), `ini_config`/`older_version`/`single_instance`/`sls_manager` (4), `analytics`/`image_cache` (6), `app_injector`/`fzf`/`keyboard_shortcuts`/Lua backup (4), Steam userdata backup/restore/list (3), `cloud_save_paths` Ludusavi resolver (4), `worker_pool` queue advance/pool orchestration (3), `process_runner` real child-process runner + DDMod/rclone/Steamless adapters (6), SLS hash-fix/update-notify flow (2), `DownloadManager` runtime (3), Online-Fix apply/extract flow (2), crack-fix apply flow (2), SteamAutoCrack run orchestration (2), YAML wrapper (6), property tests (3), keyring session/settings integration (7), Fix Game pipeline + GSE runner + default backend (6), SLS local ids (1), SteamStub unpack runner (3), SteamStub process adapter (1), CLI `fix-game` command (1), parallel native downloader + fixture server (3), `cdn_session` (3), CLI `download depot` (1), `download_plan` (3), CLI `queue run` worker-pool orchestration over plans (2), `add_game` (5, local/zip/provider/offline/partial flows), CLI `add-game` (2), `remove_game` (5: lua-only/full/full+keys/installed depots/missing/invalid), CLI `remove-game` (2), `Acf::installed_depots` (1), `steam_cm` cache/expiry tests (2) + ignored live anonymous-logon/CDN-token smoke test (passes on Windows), CLI `download depot` CM opt-out; `sff-cli` skeleton + queue/cloud commands (8).
  Next: P3 remainder (linux steam_process, lumacore, SLS,
  cloud saves, backup, uri_handler, quick_tools, manifest_watcher/preserver).
  Remaining in P3.6:
  `game_specific`, `game_list_fallback`, `fix_game/*` service pipeline
  (`service`), `steamauto` process spawn (landed), Steamless process execution (landed in
  `steamstub` + `process_runner` + `DefaultFixGameBackend`).
- P2.2/P2.3 in progress — `download_queue` (13 tests: enqueue/dedup, corrupt-file
  tolerance, started/finished flow, throttled progress, pause marker file, cancel queued vs
  in-flight, pause gates with real threads, pause/resume/retry helpers, clear/requeue,
  snapshot clamp), `acf_pending_queue` (5 tests: enqueue/refresh, apply with callback,
  keep while missing/not installed, stale + invalid drops, attempt counting on read error),
  `download_manager` (5 tests: history persistence, 500-entry trim, malformed-row skipping,
  clear, status/progress/backoff helpers), `writer` additions (6 tests: Linux ACF writer
  with sizes/dlcappids/installdir fallback, downgrade sync, library-wide ACF lookup).
  `worker_pool` (3 tests: claim/advance with concurrency + pause/paused-item gates,
  bounded worker loop with retries/progress/classification, cancel + pause mid-job;
  `download_queue` mutations are now file-locked for concurrent workers). Remaining in P2.4:
  DepotDownloaderMod/.NET launcher orchestration.
- P2.1 in progress — `chunks` (7 tests: VSZTD decode + CRC/size checks, VZ1 decode
  against a Python-`lzma` fixture, ZIP chunk, magic dispatch, SHA-1 hex/match, manifest id
  extraction from raw/ZIP bytes, path normalization/selection, speed-throttle math).
  Deps landed: `zstd`, `lzma-rust2`, `sha1`, `steamkit-rs`/`tokio`. Concrete
  `SteamCdnSession` discovery + `steam_cm` anonymous CM credentials (request codes,
  CDN auth tokens, cached/expiring, live smoke test passing on Windows) and the
  parallel native chunk downloader + CLI `download depot` are landed. Remaining in
  P2.1: CDN chunk resume/probing polish and token reuse across queue jobs.
- P1.5 in progress — `depot_history` pure parts (13 tests: entry display, date parsing,
  CF challenge check, app depot links, tree map, patchnotes RSS + table parsers, depot
  table parser, `group_by_version` dated/GID/archive buckets + empty-manifest resolution
  + fill-forward snapshots, date filter). Remaining in P1.5: mirror tree/date caches,
  GitHub tree fetch and the SteamDB fetch ladder (needs the network/browser stack).
- P1.4 in progress — `lua` (10 tests): `render_grouped_lua` (base app, main/shared depots,
  manifest pins + sizes, DLCs with tokens, comment cleaning), provider validation
  (`validate_provider_data`, `load_provider_file`, `atomic_save_provider`, `get_entry`,
  `get_key`, `is_valid_id`, `is_valid_key`), redist depot parent table (`redist_parent`).
  `writer.py` landed too (10 tests: ACF write/direct write, error-state patch, workshop ACF
  patch, depot manifest patch, config.vdf key add/remove/query).
  `lua_text` (7 tests: `parse_manifest_pins`, `has_depot_keys`, `cached_lua_usable`,
  `lua_missing_pins`, `existing_addappid_ids`, `append_depotless_lines`,
  `missing_depotless_ids`) and `depot_keys` (4 tests: depot-keys JSON filter, mtime
  cache load/save, `file_mtime_secs`) landed — the pure halves of `endpoints.py` and
  `dlc_appid_enricher.py`.
  HTTP stack landed: `http` (6 tests: trait + blocking reqwest/rustls client against a
  local TCP server — headers, status, JSON, PATCH raw body, timeout, connection error) and `endpoints`
  (18 tests with `FakeHttp`: ryuu old/new, steamcmd appinfo, trionine key cache, manifest
  seeding, free-lua chain incl. cache repair / trionine / revobd / MH branches, depotbox
  direct-lua, build details + key resolution).
  `dlc` (8 tests: `ParsedDLC`/`DlcType` from `steam_client.py`, `compute_depotless_set`,
  `append_depotless_dlcs`), `freelua` (4 tests: trionine depot id sort, client-side keyed
  Lua builder with pins + listofdlc expansion) and `build_details` (3 tests: depotbox
  build-details URL validation + pin parsing) landed.
  Remaining in P1.4: hubcap stats/zip fetch, `get_ryuu`/`get_depotbox`/`get_freelua` prompt
  wrappers (CLI layer), `choices.py`/`manager.py` CLI menus, `update_pins.py` install.

---

## P0 — Scaffold + foundation (start here)

Blocking everything else. No product feature until the workspace, gates and CI exist.

| # | Target | Python source | Lines | Why first |
|---|--------|---------------|-------|-----------|
| 0.1 | Cargo workspace, `rust-toolchain.toml`, CI job (fmt + clippy `-D warnings` + `test`, Windows + Linux), GPL header template, logging/error conventions | — | — | Every later crate inherits the gates |
| 0.2 | Storage: VDF, ACF, INI, YAML wrapper, named IDs | `sff/core/storage/{vdf,acf,ini_config,yaml,named_ids}.py` | 506 | Pure parse/serialize, real fixtures easy to capture, imported by 21+ modules, silent corruption risk |
| 0.3 | `settings.bin` (msgpack + atomic write + machine-local secrets) | `sff/core/storage/settings.py`, `sff/core/secret_store.py` | 410 | Imported by ~40 files — the single highest-fan-in module in the tree |
| 0.4 | Integrity, zip, cache, disk/path utils | `sff/core/{integrity,cache,processes,structs}.py`, `sff/zip.py`, `sff/disk_utils.py` | 1330 | Deterministic I/O helpers used by downloads and fixes |
| 0.5 | CLI skeleton binary (arg parsing, exit codes, thin wiring only) | `Main.py` shape | — | Proves the crate wiring end to end before features land |

Exit criteria: `cargo test --workspace` green, VDF/ACF/settings round-trip against real
captured samples, no `unwrap` in library crates.

## P1 — Manifest, crypto, Lua (highest value logic)

The core of "add game". All offline-testable from captured manifests/Lua payloads.

| # | Target | Python source | Lines | Why here |
|---|--------|---------------|-------|----------|
| 1.1 | Content-manifest protobuf decoding + manifest decryption (AES + depot key) | `sff/manifest/crypto.py` | 228 | Wrong key/padding = wrong bytes downloaded, and it fails quietly |
| 1.2 | Manifest mapping → file tree, depot/file filtering | `sff/downloads/filetree.py`, mapping parts of `sff/manifest/*` | 118+ | Needed by downloader and the depot picker |
| 1.3 | Manifest resolution chain: id resolver, update check, HTML import, mirror fetch (network behind a trait) | `sff/manifest/{id_resolver,update_check,html_manifest_import,manifesthub_key,downloader}.py` | ~1000 | The LuaTools → GitHub → ManifestHub → Tor fallback ladder; provider verdicts must log |
| 1.4 | Lua: endpoints, generator, provider, writer, choices | `sff/lua/*.py` | 3500 | Generator is deterministic and testable; provider/endpoints HTTP sits behind a trait |
| 1.5 | Depot history chain (cache TTLs, mirror parsing) | `sff/manifest/depot_history.py` | 2101 | Mostly data + mirror logic; port parsing first, network last |

Exit criteria: decrypting/parsing real manifests in Rust matches the Python output
byte-for-byte; Lua generation matches for a table of real app IDs.

## P2 — Download engine

Biggest user-visible payoff of Rust (hashes, zstd chunk decode, no Python GIL stalls).

| # | Target | Python source | Lines | Notes |
|---|--------|---------------|-------|-------|
| 2.1 | Native CDN downloader: chunk fetch, VSZTD/zstd decode, SHA validation, resume | `sff/downloads/native_downloader.py`, `progress.py` | 1079 | Done in `native_downloader` + `cdn_session` + `game_content`; `add-game --download-content` and `queue run` drive it (pre-verified chunk resume, shared CM credentials) |
| 2.2 | Download queue / manager, retries, cancellation | `sff/downloads/download_manager.py`, `sff/game/download_queue.py`, `acf_pending_queue.py` | ~700 | Cancellation + progress channel design |
| 2.3 | ACF writer (Linux) + pending ACF state | `sff/linux/acf_writer.py` | 120 | Depends on 0.2 |
| 2.4 | DepotDownloaderMod launcher (.NET 9 bridge) | `sff/downloads/depot_downloader.py`, `sff/store/ddmod_launcher.py`, `sff/downloads/dotnet_utils.py` | ~1300 | Keep as external process; only the orchestration ports |

Exit criteria: a full depot download from a fixture server produces identical files and
hashes; cancellation leaves no partial ACF.

## P3 — Platform integration

OS-bound. Every module sits behind `cfg` + a trait so the logic side is tested on both OSes.

| # | Target | Python source | Lines |
|---|--------|---------------|-------|
| 3.1 | Steam path resolution (registry / multi-location / Flatpak) + Steam process control | `sff/steam_path.py`, `sff/core/processes.py`, `sff/linux/steam_process.py`, `single_instance.py` | ~450 |
| 3.2 | Windows injection: LumaCore DLL hijack, setup, status banner | `sff/app_injector/lumacore.py`, `sff/lumacore/*` | ~1300 |
| 3.3 | Linux SLS: slssteam, slscheevo, desktop shortcuts, permissions, install guard, flat-file repair | `sff/app_injector/sls.py`, `sff/linux/*` (minus acf_writer/dotnet) | ~1900 |
| 3.4 | Lua install into Steam (`steam_tools_compat`), Steam library scanning | `sff/steam_tools_compat.py`, `sff/library_scanner.py` | ~440 |
| 3.5 | DLC unlockers (CreamAPI/SmokeAPI/Uplay R1/R2, DLL utils, validation) | `sff/dlc_unlockers/*` | 1588 |
| 3.6 | Game fixes / cracks / launch options / start menu / update overrides | `sff/game/*` | ~6800 |
| 3.7 | Cloud saves, backups, uri handler, quick tools | `sff/cloud/*`, `sff/backup.py`, `sff/uri_handler.py`, `sff/quick_tools/*` | ~2700 |

Do 3.5/3.6 as one module per unlocker/fix (each is mostly file rewriting), not a big-bang.

## P4 — Upper layers (last)

| # | Target | Python source | Lines | Why last |
|---|--------|---------------|-------|----------|
| 4.1 | Network: HTTP utilities, store scraping/browser, Pixeldrain | `sff/network/*` | 1655 | Depends on HTTP stack + Cloudflare bypass reality; pick the crates then |
| 4.2 | i18n + 39 locale files, analytics, updater, recent files, image cache | `sff/i18n.py`, `sff/locales/`, `sff/{analytics,updater,recent_files,image_cache}.py` | ~900 | Mechanical port once core is stable |
| 4.3 | GUI shell + web UI bridge | `Main_gui.py`, `sff/gui/*` (22 files), `sff/webui/*` | 18970 + JS | Largest block; port only after the engine works. Decide GUI shell (Tauri/egui/slint/…) at the start of this tier |
| 4.4 | Legacy Python removal, packaging (Windows installer, Linux AppImage), store_metadata CI, **upgrade migration** (in progress: Tauri bundle config/resources/notices, NSIS legacy backup→replace hooks and release workflow landed; local installer artifacts and clean-install validation pending) | specs, `installer.nsi`, `build_linux_appimage.sh` | — | Only after full parity and a release cycle on the Rust build. Installer upgrade rule: when a legacy SteaMidra install is detected, back up old user/game files first (saved depots/manifests, Lua files, ACFs, settings, queues and caches), install the latest build, then run the legacy uninstaller/cleanup and replace the old install so user data is preserved. |

---

## Sequencing rules

- One crate/tier at a time; do not open P(n+1) while P(n) has a failing gate.
- Each module port = behavior tests first, then implementation, then delete the Python
  module only after its callers are ported and the Rust tests pass.
- Crate choices (error crates, async runtime, HTTP client, zstd, GUI) are recorded in
  `AGENTS.md` the moment they are decided.
- Fixtures (manifests, ACF/VDF, Lua payloads) go into `tests/fixtures/` once and are shared.

---

## Current core CLI status

The Rust CLI already exposes the engine paths that `Main.py` drives most often: `add-game` (Lua/ZIP/provider, manifest resolution, keys/ACF/library, download plan, optional `--download-content`), `remove-game`, `fix-game`, `steamauto`, `unpack`, `online-fix`, `crack-fix`, `download depot`, `queue run/list/enqueue/...`, `cloud` (local/rclone/Drive auth, restore-entry/restore-rclone/restore-drive, list/backup Drive), `settings`, `recent`, `library scan`, `acf`, `lua`, `pins`, `dlc` (`status|install|uninstall|check`), `manifest check|preserve`, `gen-emu`, `older-version`, `export-ids`, `linux achievements|shortcut|steam kill|status|start`, `update check|notes`, and `steam-updates`. CM PICS appinfo fallback, password-protected ZIP extraction, and the depot-history cache/network layer (RSS build ids, mirror tree, commit dates, per-app depot cache) are wired. P4.3 desktop shell started: `crates/sff-gui` (test-covered `LibraryService`, `SettingsService`, `AddGameService`, `FixService`, `QueueService`, `StoreService`, `OlderVersionService`, `CloudSavesService`, `ToolsService`, `ShellService`, `LocaleService`, `LumaCoreService`, `UtilityService`) and `apps/desktop` (thin Tauri v2 shell with Library (scan, covers, managed-only filter, play/install/start-menu/Fix ACF/Check update actions, open folder, remove/delete), Store (cached metadata browse/search, Hubcap key connect/disconnect and fallback search, metadata refresh, Steam Store app-id resolution, Add Game handoff), Add Game (Lua/provider metadata, optional content download or queued download, recent files and bulk folder/archive import, streamed logs, byte-level progress + mid-depot cancel), Older Version (build-id downgrade with library/manual entry, content/CM/ACF options, manual manifest overrides with SteamDB HTML import, streamed `older-version-log`, pin summary and SteamDB shortcut), Fix Game (pipeline, restore, DRM/DLC checks, Online-Fix/Crack Fix, SteamStub-only Steamless removal and SteamAutoCrack runs, streamed `fix-log`), Downloads/Queue (persistent queue actions, worker-pool runs over native plans, streamed logs/progress), Cloud Saves (account scan, save-location scan across userdata/Ludusavi/emulator/custom paths, local, Google Drive or rclone backup/scan/restore with remote list/test/config, auto-backup settings/watcher/manual run, custom save path edits, Drive OAuth connect/disconnect, streamed `cloud-log`), Tools (CreamAPI/SmokeAPI/Uplay unlocker install/status/uninstall plus Linux setup/hash fix/update block/permissions/flat repair/Gaming Mode patch/Deck SafeMode, AppList/Steam-updates/LetUpdate/VDF-key/provider/context-menu/manifest-refresh utilities, streamed `tools-log`/`utility-log`), shell integration (single-instance loopback IPC forwarding SHOW/FILE/URI launches, `midra://` protocol registration/status, GitHub update check, About & Updates panel), i18n (prefixed webui locale loading, merged fallback maps, RTL direction, live language dropdown and DOM translation), Stitch-reference UI overhaul (sidebar rail/topbar shell, Home dashboard with LumaCore & Online Setup panel and target-game selection, Logs viewer with filters/copy/clear, theme palettes + custom background/accent, restyled Home/Store/Library/Add/Downgrade/Fix/Downloads/Cloud/Tools/Settings views) and Settings (settings.bin preferences, secret masking, JSON export/import, Ryuu key tests, live Steam path switch) slices plus a Steam client downgrade slice (`steam_downgrade` core table/parser/cache/update-block/manifest helpers, `SteamDowngradeService`, Tauri status/apply/restore commands, Tools Steam Client Downgrade panel, LumaCore unsupported-build banner, balanced Home cleanup and app-icon brand mark) a compact Home Quick Start card + Fix Game emulator-mode radio cards, a Let Games Update modal backed by UtilityService pinned-Lua discovery/selection/helper commands, progressive cache-first/skeleton startup with a fast local library scan, native file/folder pickers via the Tauri dialog plugin across all path fields, Store direct library/native downloads with target-OS/custom depot and file filters, a depot/file picker and multi-select queueing, a Downloads Active/Queue/History split with persistent history recording, system tray and desktop notifications, and Windows/Linux Desktop CI, followed by a parity batch (Home outside-Steam source with folder target helper, Older Version Unlock Updates, Fix Game app-id-0 support, Cloud backup progress events + rclone executable/remote config/presets/provider root switching, Tools AppList removal + manifest exclusion modal + Linux Guide page, Settings managed custom background + global GBE avatar + dedicated provider key controls + replayable tutorial) with service tests (SettingsService custom background, FixService global avatar, CloudSavesService rclone override/progress, UtilityService add-one LetUpdate and AppList removal, AddGameService AppList games) and Node tests for the new UI helpers, then parity follow-ups (full remove-game saved-Lua/SLSsteam/staging cleanup keeping saved Lua, Fix Game GSE identity autofill, one-time config/lua migration prompt, Ryuu branch selector/refresh/request in Store downloads, Store download crack availability banner with Older Version prefill/instructions link, Store platform-aware Target OS filtering, provider depot-key cache status display, and legacy SteaMidra data folder detect/import in Settings) with core/GUI tests (893 Rust tests + 1 ignored). Core engine status: complete for the headless CLI/library scope. Older-build downgrade, batch processing, Linux setup/Steam process commands, CDN latency probing, archive helper dispatch (tar.bz2/7z/rar via external tools), analytics and image-cache CLI output, game-specific dispatch, progress tracking, the single-instance server loop, loopback TCP transport and `midra://` registry registration/URI forwarding are wired. Packaging/installer config, resource/notice bundling and the NSIS legacy-upgrade hook have landed; v6.11.1 desktop installers are published for Windows/Linux from the Rust-only repository after removing the legacy Python `sff/` tree and Python build/release scripts, with runtime resources relocated to `locales/`, `data/manifest.yaml` and `resources/dlc_unlockers/`. Ryuu free-account Discord login captures the site session cookie in an in-app login window and uses it for downloads and branch requests; store metadata caches stream compact records to lower memory use; Windows helper processes spawn hidden with `CREATE_NO_WINDOW`. Remaining work is clean-install/manual Linux window verification and ongoing maintenance.
