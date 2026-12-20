// SteaMidra desktop library + settings view logic.
const invoke = window.__TAURI__ && window.__TAURI__.core
  ? window.__TAURI__.core.invoke
  : null;

const grid = document.getElementById("grid");
const statusEl = document.getElementById("status");
const searchEl = document.getElementById("search");
const refreshBtn = document.getElementById("refresh");
const toastEl = document.getElementById("toast");
const steamPathEl = document.getElementById("steam-path");
const dataDirEl = document.getElementById("data-dir");
const countEl = document.getElementById("count");
const versionEl = document.getElementById("version");
const tabLibrary = document.getElementById("tab-library");
const tabAdd = document.getElementById("tab-add");
const tabFix = document.getElementById("tab-fix");
const tabSettings = document.getElementById("tab-settings");
const viewLibrary = document.getElementById("view-library");
const viewAdd = document.getElementById("view-add");
const viewFix = document.getElementById("view-fix");
const viewSettings = document.getElementById("view-settings");
const settingsList = document.getElementById("settings-list");
const addForm = document.getElementById("add-form");
const addAppId = document.getElementById("add-app-id");
const addName = document.getElementById("add-name");
const addSource = document.getElementById("add-source");
const addLocalField = document.getElementById("add-local-field");
const addLocalPath = document.getElementById("add-local-path");
const addKeyField = document.getElementById("add-key-field");
const addKey = document.getElementById("add-key");
const addPremiumField = document.getElementById("add-ryuu-premium-field");
const addPremium = document.getElementById("add-premium");
const addBuildId = document.getElementById("add-build-id");
const addOutputRoot = document.getElementById("add-output-root");
const addDownloadContent = document.getElementById("add-download-content");
const addUseCm = document.getElementById("add-use-cm");
const addPinManifests = document.getElementById("add-pin-manifests");
const addWriteAcf = document.getElementById("add-write-acf");
const addSubmit = document.getElementById("add-submit");
const addCancel = document.getElementById("add-cancel");
const addClearLog = document.getElementById("add-clear-log");
const addProgressText = document.getElementById("add-progress-text");
const addProgressBar = document.getElementById("add-progress-bar");
const addLog = document.getElementById("add-log");
const fixGameSelect = document.getElementById("fix-game-select");
const fixAppId = document.getElementById("fix-app-id");
const fixGameName = document.getElementById("fix-game-name");
const fixGameDir = document.getElementById("fix-game-dir");
const fixEmuMode = document.getElementById("fix-emu-mode");
const fixPlayerName = document.getElementById("fix-player-name");
const fixLanguage = document.getElementById("fix-language");
const fixSteamId = document.getElementById("fix-steam-id");
const fixGseAuth = document.getElementById("fix-gse-auth");
const fixGseUserField = document.getElementById("fix-gse-user-field");
const fixGseUsername = document.getElementById("fix-gse-username");
const fixGsePassField = document.getElementById("fix-gse-pass-field");
const fixGsePassword = document.getElementById("fix-gse-password");
const fixSkipDrm = document.getElementById("fix-skip-drm");
const fixSkipSteamstub = document.getElementById("fix-skip-steamstub");
const fixSteamlessExp = document.getElementById("fix-steamless-exp");
const fixSkipGoldberg = document.getElementById("fix-skip-goldberg");
const fixLaunchBat = document.getElementById("fix-launch-bat");
const fixSimpleSettings = document.getElementById("fix-simple-settings");
const fixLinuxNative = document.getElementById("fix-linux-native");
const fixSubmit = document.getElementById("fix-submit");
const fixRestore = document.getElementById("fix-restore");
const fixCheckDrm = document.getElementById("fix-check-drm");
const fixCheckDlc = document.getElementById("fix-check-dlc");
const fixMultiplayer = document.getElementById("fix-multiplayer");
const fixCrackGameIndex = document.getElementById("fix-crack-game-index");
const fixCrackFixIndex = document.getElementById("fix-crack-fix-index");
const fixCrackSubmit = document.getElementById("fix-crack-submit");
const fixClearLog = document.getElementById("fix-clear-log");
const fixStatus = document.getElementById("fix-status");
const fixLog = document.getElementById("fix-log");
const fixDlcBox = document.getElementById("fix-dlc-box");
const fixActionButtons = [
  fixSubmit,
  fixRestore,
  fixCheckDrm,
  fixCheckDlc,
  fixMultiplayer,
  fixCrackSubmit,
];

let games = [];
let settingsFields = [];
let currentView = "library";
let toastTimer = null;
let activeAddAppId = null;

function setStatus(message, isError = false) {
  statusEl.textContent = message;
  statusEl.className = isError ? "error" : "";
  statusEl.style.display = message ? "block" : "none";
}

function showToast(message) {
  toastEl.textContent = message;
  toastEl.classList.add("show");
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(() => toastEl.classList.remove("show"), 4200);
}

function switchView(view) {
  currentView = view;
  viewLibrary.hidden = view !== "library";
  viewAdd.hidden = view !== "add";
  viewFix.hidden = view !== "fix";
  viewSettings.hidden = view !== "settings";
  tabLibrary.classList.toggle("active", view === "library");
  tabAdd.classList.toggle("active", view === "add");
  tabFix.classList.toggle("active", view === "fix");
  tabSettings.classList.toggle("active", view === "settings");
  searchEl.style.display = view === "library" ? "" : "none";
  refreshBtn.style.display = view === "library" ? "" : "none";
  if (view === "settings") loadSettings();
  if (view === "fix") populateFixGames();
}

function visibleGames() {
  const query = searchEl.value.trim().toLowerCase();
  if (!query) return games;
  return games.filter((game) => {
    const name = String(game.name || "").toLowerCase();
    const id = String(game.app_id || "");
    return name.includes(query) || id.includes(query);
  });
}

function makeButton(label, className, onClick) {
  const button = document.createElement("button");
  button.textContent = label;
  if (className) button.className = className;
  button.addEventListener("click", onClick);
  return button;
}

function render() {
  grid.replaceChildren();
  const rows = visibleGames();
  countEl.textContent = `${games.length} game${games.length === 1 ? "" : "s"}`;
  if (!rows.length) {
    const empty = document.createElement("div");
    empty.className = "empty";
    empty.textContent = games.length
      ? "No games match your search."
      : "No games found in your Steam libraries.";
    grid.appendChild(empty);
    return;
  }
  for (const game of rows) {
    const card = document.createElement("article");
    card.className = "card";

    const cover = document.createElement("div");
    cover.className = "cover";
    const placeholder = document.createElement("span");
    placeholder.textContent = "No cover";
    cover.appendChild(placeholder);
    const image = document.createElement("img");
    image.alt = `${game.name} cover`;
    image.style.display = "none";
    image.dataset.appId = String(game.app_id);
    image.addEventListener("load", () => {
      image.style.display = "block";
      placeholder.style.display = "none";
    });
    cover.appendChild(image);

    const badge = document.createElement("span");
    badge.className = "badge";
    if (game.steamidra_managed) {
      badge.classList.add("managed");
      badge.textContent = game.installed ? "Managed" : "Injected";
    } else {
      badge.textContent = game.installed ? "Installed" : "Unknown";
    }
    cover.appendChild(badge);
    card.appendChild(cover);

    const body = document.createElement("div");
    body.className = "body";

    const name = document.createElement("div");
    name.className = "name";
    name.textContent = game.name || `App ${game.app_id}`;
    body.appendChild(name);

    const id = document.createElement("div");
    id.className = "id";
    id.textContent = `App ID ${game.app_id}`;
    body.appendChild(id);

    const path = document.createElement("div");
    path.className = "path";
    path.textContent = game.path || "Not installed on disk";
    body.appendChild(path);

    const actions = document.createElement("div");
    actions.className = "actions";
    if (game.path) {
      actions.appendChild(
        makeButton("Open folder", "", () => openFolder(game))
      );
    }
    actions.appendChild(
      makeButton("Remove", "danger", () => removeGame(game, "lua"))
    );
    if (game.installed) {
      actions.appendChild(
        makeButton("Delete files", "danger", () => removeGame(game, "full"))
      );
    }
    body.appendChild(actions);
    card.appendChild(body);
    grid.appendChild(card);
  }
}

async function loadCovers() {
  if (!invoke) return;
  for (const game of games) {
    if (!game.app_id) continue;
    const image = grid.querySelector(`img[data-app-id="${game.app_id}"]`);
    if (!image) continue;
    try {
      const dataUrl = await invoke("get_cover", {
        appId: String(game.app_id),
        download: true,
      });
      if (dataUrl) image.src = dataUrl;
    } catch (err) {
      console.debug("cover failed", game.app_id, err);
    }
  }
}

async function loadLibrary() {
  if (!invoke) {
    setStatus("Tauri runtime unavailable - run inside the desktop shell.", true);
    return;
  }
  refreshBtn.disabled = true;
  setStatus("Scanning Steam libraries...");
  try {
    games = await invoke("scan_library");
    populateFixGames();
    render();
    if (games.length) {
      setStatus("");
      loadCovers();
    } else {
      setStatus("No games found in your Steam libraries.");
    }
  } catch (err) {
    setStatus(`Library scan failed: ${err}`, true);
  } finally {
    refreshBtn.disabled = false;
  }
}

async function refreshInfo() {
  if (!invoke) return;
  try {
    const info = await invoke("app_info");
    steamPathEl.textContent = info.steam_path || "(not detected)";
    dataDirEl.textContent = info.data_dir || "(unknown)";
    versionEl.textContent = `Rust desktop shell v${info.version}`;
  } catch (err) {
    console.debug("app_info failed", err);
  }
}

async function loadSettings() {
  if (!invoke) return;
  settingsList.replaceChildren();
  const loading = document.createElement("p");
  loading.className = "muted";
  loading.textContent = "Loading settings...";
  settingsList.appendChild(loading);
  try {
    settingsFields = await invoke("list_settings");
    settingsFields.sort((a, b) => {
      if (a.key === "steam_path") return -1;
      if (b.key === "steam_path") return 1;
      return 0;
    });
    renderSettings();
  } catch (err) {
    settingsList.replaceChildren();
    const error = document.createElement("p");
    error.className = "muted";
    error.textContent = `Failed to load settings: ${err}`;
    settingsList.appendChild(error);
  }
}

function renderSettings() {
  settingsList.replaceChildren();
  for (const field of settingsFields) {
    const row = document.createElement("div");
    row.className = "setting-row";

    const label = document.createElement("div");
    label.className = "setting-label";
    const heading = document.createElement("div");
    heading.className = "setting-heading";
    heading.textContent = field.label || field.key;
    if (field.secret) {
      const tag = document.createElement("span");
      tag.className = "tag";
      tag.textContent = "encrypted";
      heading.appendChild(tag);
    }
    label.appendChild(heading);
    const key = document.createElement("span");
    key.className = "setting-key";
    key.textContent = field.key;
    label.appendChild(key);
    row.appendChild(label);

    const control = document.createElement("div");
    control.className = "setting-control";
    let input;
    if (field.kind === "bool") {
      input = document.createElement("input");
      input.type = "checkbox";
      input.checked = field.value === "True";
    } else {
      input = document.createElement("input");
      input.type = field.secret ? "password" : "text";
      if (field.secret && field.value === "[ENCRYPTED]") {
        input.placeholder = "Saved (encrypted) - type to replace";
        input.value = "";
      } else {
        input.value = field.value || "";
      }
      input.disabled = field.kind === "dict";
      if (field.kind === "dict") input.placeholder = "(map value)";
    }
    control.appendChild(input);
    row.appendChild(control);

    const save = makeButton("Save", "primary", async () => {
      const value = field.kind === "bool"
        ? (input.checked ? "true" : "false")
        : input.value;
      save.disabled = true;
      try {
        await invoke("set_setting", { key: field.key, value });
        field.value = field.kind === "bool"
          ? (input.checked ? "True" : "False")
          : (field.secret ? "[ENCRYPTED]" : value);
        showToast(`Saved ${field.label || field.key}`);
        if (field.key === "steam_path") {
          await refreshInfo();
          await loadLibrary();
        } else if (field.secret) {
          input.value = "";
          input.placeholder = "Saved (encrypted) - type to replace";
        }
      } catch (err) {
        showToast(`Save failed: ${err}`);
      } finally {
        save.disabled = false;
      }
    });
    row.appendChild(save);
    settingsList.appendChild(row);
  }
}

function appendAddLog(line) {
  const text = String(line ?? "");
  const prefix = addLog.textContent && !addLog.textContent.endsWith("\n") ? "\n" : "";
  addLog.textContent += prefix + text + "\n";
  addLog.scrollTop = addLog.scrollHeight;
}

function formatBytes(value) {
  let bytes = Number(value || 0);
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let unit = -1;
  do {
    bytes /= 1024;
    unit += 1;
  } while (bytes >= 1024 && unit < units.length - 1);
  return `${bytes.toFixed(bytes >= 10 ? 1 : 2)} ${units[unit]}`;
}

function updateSourceFields() {
  const kind = addSource.value;
  addLocalField.hidden = kind !== "local";
  addKeyField.hidden = kind === "local" || kind === "freelua";
  addPremiumField.hidden = kind !== "ryuu";
}

function resetAddProgress() {
  addProgressBar.style.width = "0%";
  addProgressText.textContent = "Idle";
}

async function handleAddSubmit(event) {
  event.preventDefault();
  if (!invoke) {
    showToast("Tauri runtime unavailable");
    return;
  }
  const appId = addAppId.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("App ID must be numeric");
    return;
  }
  const kind = addSource.value;
  let source;
  if (kind === "local") {
    const path = addLocalPath.value.trim();
    if (!path) {
      showToast("Enter the local .lua or .zip path");
      return;
    }
    source = { kind: "local", path };
  } else if (kind === "freelua") {
    source = { kind: "freelua" };
  } else if (kind === "ryuu") {
    const key = addKey.value.trim();
    if (!key) {
      showToast("Enter the Ryuu key");
      return;
    }
    source = {
      kind: "ryuu",
      key,
      premium: addPremium.checked,
      branch: null,
      file_type: null,
    };
  } else {
    const key = addKey.value.trim();
    if (!key) {
      showToast(`Enter the ${kind} API key`);
      return;
    }
    source = { kind, key };
  }
  const request = {
    app_id: appId,
    game_name: addName.value.trim() || null,
    source,
    library_path: null,
    build_id: addBuildId.value.trim() || null,
    manifest_overrides: {},
    pin_manifests: addPinManifests.checked,
    write_acf: addWriteAcf.checked,
    use_hubcap: false,
    hubcap_key: kind === "hubcap" ? addKey.value.trim() : null,
    manifesthub_key: null,
    download_content: addDownloadContent.checked,
    use_cm: addUseCm.checked,
    output_root: addOutputRoot.value.trim() || null,
  };
  activeAddAppId = appId;
  addSubmit.disabled = true;
  addCancel.disabled = !request.download_content;
  addLog.textContent = "";
  resetAddProgress();
  addProgressText.textContent = request.download_content
    ? "Starting..."
    : "Adding metadata...";
  appendAddLog(`[desktop] Starting Add Game for ${appId}`);
  try {
    const result = await invoke("add_game", { request });
    appendAddLog(`[desktop] Done: ${result.game_name || result.app_id}`);
    if (result.download) {
      appendAddLog(
        `[desktop] Download finished: ${result.download.completed_depots}/${result.download.total_depots} depot(s), ${result.download.downloaded_bytes} bytes`
      );
      addProgressBar.style.width = "100%";
      addProgressText.textContent = "Download complete";
    } else {
      addProgressText.textContent = "Add complete";
    }
    showToast(`Added ${result.game_name || result.app_id}`);
    await loadLibrary();
  } catch (err) {
    appendAddLog(`[error] ${err}`);
    addProgressText.textContent = "Failed";
    showToast(`Add game failed: ${err}`);
  } finally {
    activeAddAppId = null;
    addSubmit.disabled = false;
    addCancel.disabled = true;
  }
}

async function handleAddCancel() {
  if (!invoke || !activeAddAppId) return;
  addCancel.disabled = true;
  appendAddLog("[desktop] Cancellation requested...");
  try {
    const signaled = await invoke("cancel_download", { appId: activeAddAppId });
    appendAddLog(
      signaled ? "[desktop] Cancel signaled" : "[desktop] No active download to cancel"
    );
  } catch (err) {
    appendAddLog(`[error] Cancel failed: ${err}`);
  }
}

async function initAddEvents() {
  if (!window.__TAURI__ || !window.__TAURI__.event) return;
  await window.__TAURI__.event.listen("add-game-log", (event) => {
    appendAddLog(event.payload);
  });
  await window.__TAURI__.event.listen("download-progress", (event) => {
    const data = event.payload || {};
    const percent = Number(data.percent || 0);
    const totalDepots = Number(data.total_depots || 0);
    const completed = Number(data.completed_depots || 0);
    const currentDepot = totalDepots ? Math.min(completed + 1, totalDepots) : 0;
    const bytesTotal = Number(data.bytes_total || 0);
    const bytesText = bytesTotal > 0
      ? ` — ${formatBytes(data.bytes_current)} / ${formatBytes(bytesTotal)}`
      : "";
    addProgressBar.style.width = `${percent}%`;
    addProgressText.textContent = totalDepots
      ? `Depot ${currentDepot}/${totalDepots}${bytesText} (${percent}%)`
      : `${percent}%`;
  });
}

function populateFixGames() {
  const current = fixGameSelect.value;
  fixGameSelect.replaceChildren();
  fixGameSelect.appendChild(new Option("Manual entry", ""));
  for (const game of games) {
    if (!game.installed || !game.path) continue;
    const option = new Option(`${game.name} (${game.app_id})`, String(game.app_id));
    option.dataset.path = game.path;
    option.dataset.name = game.name || `App ${game.app_id}`;
    fixGameSelect.appendChild(option);
  }
  if ([...fixGameSelect.options].some((option) => option.value === current)) {
    fixGameSelect.value = current;
  }
}

function updateFixGseFields() {
  const login = fixGseAuth.value === "login";
  fixGseUserField.hidden = !login;
  fixGsePassField.hidden = !login;
}

function appendFixLog(line) {
  const text = String(line ?? "");
  const prefix = fixLog.textContent && !fixLog.textContent.endsWith("\n") ? "\n" : "";
  fixLog.textContent += prefix + text + "\n";
  fixLog.scrollTop = fixLog.scrollHeight;
}

function clearDlcResults() {
  fixDlcBox.replaceChildren();
  fixDlcBox.hidden = true;
}

function renderDlcRows(rows) {
  clearDlcResults();
  if (!rows.length) return;
  for (const row of rows) {
    const item = document.createElement("div");
    item.className = "dlc-row";
    const name = document.createElement("span");
    name.className = "dlc-name";
    name.textContent = row.name || `DLC ${row.id}`;
    item.appendChild(name);
    const id = document.createElement("span");
    id.className = "dlc-id";
    id.textContent = `ID ${row.id}`;
    item.appendChild(id);
    if (row.in_applist) {
      const local = document.createElement("span");
      local.className = "dlc-local";
      local.textContent = "Local";
      item.appendChild(local);
    }
    const kind = document.createElement("span");
    kind.className = "dlc-kind";
    kind.textContent = String(row.kind || "").replace("_", " ");
    item.appendChild(kind);
    fixDlcBox.appendChild(item);
  }
  fixDlcBox.hidden = false;
}

function fixTarget() {
  const appId = fixAppId.value.trim();
  const gameDir = fixGameDir.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("App ID must be numeric");
    return null;
  }
  if (!gameDir) {
    showToast("Enter the game folder");
    return null;
  }
  return { appId, gameDir };
}

async function runFixAction(label, action) {
  if (!invoke) {
    showToast("Tauri runtime unavailable");
    return;
  }
  for (const button of fixActionButtons) button.disabled = true;
  fixStatus.textContent = label;
  try {
    await action();
  } catch (err) {
    appendFixLog(`[error] ${err}`);
    fixStatus.textContent = "Failed";
    showToast(`${label} failed: ${err}`);
  } finally {
    for (const button of fixActionButtons) button.disabled = false;
  }
}

async function handleFixSubmit() {
  const target = fixTarget();
  if (!target) return;
  const request = {
    app_id: target.appId,
    game_dir: target.gameDir,
    emu_mode: fixEmuMode.value,
    language: fixLanguage.value.trim() || "english",
    player_name: fixPlayerName.value.trim() || "Player",
    steam_id: fixSteamId.value.trim() || "76561198001737783",
    steam_web_api_key: null,
    skip_drm_check: fixSkipDrm.checked,
    skip_steamstub: fixSkipSteamstub.checked,
    steamless_experimental: fixSteamlessExp.checked,
    skip_goldberg_update: fixSkipGoldberg.checked,
    create_launch_bat: fixLaunchBat.checked,
    simple_settings: fixSimpleSettings.checked,
    linux_native: fixLinuxNative.checked,
    gse_auth_mode: fixGseAuth.value,
    gse_username: fixGseUsername.value.trim(),
    gse_password: fixGsePassword.value,
    avatar_path: null,
  };
  await runFixAction("Running Fix Game...", async () => {
    fixLog.textContent = "";
    clearDlcResults();
    appendFixLog(`[desktop] Fix Game for app ${target.appId}`);
    const result = await invoke("fix_game", { request });
    appendFixLog(`[desktop] ${result.message}`);
    fixStatus.textContent = result.ok ? "Complete" : "Failed";
    showToast(result.message);
    if (result.ok) await loadLibrary();
  });
}

async function handleRestore() {
  const target = fixTarget();
  if (!target) return;
  if (!window.confirm(`Restore backups and remove launch scripts in ${target.gameDir}?`)) return;
  await runFixAction("Restoring...", async () => {
    fixLog.textContent = "";
    clearDlcResults();
    appendFixLog("[desktop] Restoring game folder...");
    const result = await invoke("restore_fix", { gameDir: target.gameDir });
    appendFixLog(`[desktop] ${result.message}`);
    fixStatus.textContent = result.restored ? "Restored" : "Nothing to restore";
    showToast(result.message);
  });
}

async function handleCheckDrm() {
  const appId = fixAppId.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("App ID must be numeric");
    return;
  }
  await runFixAction("Checking DRM...", async () => {
    appendFixLog(`[desktop] Checking store DRM for app ${appId}`);
    const report = await invoke("check_drm", { appId });
    appendFixLog(`[desktop] DRM: ${report.result.toUpperCase()} — ${report.message}`);
    fixStatus.textContent = `DRM: ${report.result}`;
    showToast(report.message);
  });
}

async function handleCheckDlc() {
  const appId = fixAppId.value.trim();
  if (!/^\d+$/.test(appId)) {
    showToast("App ID must be numeric");
    return;
  }
  await runFixAction("Checking DLCs...", async () => {
    clearDlcResults();
    appendFixLog(`[desktop] Checking DLCs for app ${appId}`);
    const rows = await invoke("check_dlc", { appId, useCm: true });
    renderDlcRows(rows);
    appendFixLog(`[desktop] DLC check found ${rows.length} row(s)`);
    fixStatus.textContent = `DLCs: ${rows.length}`;
    showToast(`Found ${rows.length} DLC(s)`);
  });
}

async function handleMultiplayerFix() {
  const gameName = fixGameName.value.trim();
  if (!gameName) {
    showToast("Enter the game name");
    return;
  }
  await runFixAction("Searching Online-Fix...", async () => {
    fixLog.textContent = "";
    clearDlcResults();
    appendFixLog(`[desktop] Searching Online-Fix for ${gameName}`);
    const ok = await invoke("multiplayer_fix", { request: { game_name: gameName } });
    appendFixLog(ok ? "[desktop] Multiplayer Fix finished" : "[desktop] Multiplayer Fix failed");
    fixStatus.textContent = ok ? "Done" : "Failed";
  });
}

async function handleCrackFix() {
  const target = fixTarget();
  if (!target) return;
  const gameName = fixGameName.value.trim();
  if (!gameName) {
    showToast("Enter the game name");
    return;
  }
  if (!window.confirm(`Apply a Crack Fix to ${target.gameDir}?`)) return;
  const request = {
    game_name: gameName,
    game_folder: target.gameDir,
    game_index: Math.max(0, Number(fixCrackGameIndex.value || 0)),
    fix_index: Math.max(0, Number(fixCrackFixIndex.value || 0)),
  };
  await runFixAction("Applying Crack Fix...", async () => {
    clearDlcResults();
    appendFixLog(`[desktop] Applying Crack Fix for ${gameName}`);
    const result = await invoke("apply_crack_fix", { request });
    appendFixLog(`[desktop] ${result.message}`);
    fixStatus.textContent = result.ok ? "Crack Fix applied" : "Crack Fix failed";
    showToast(result.message);
  });
}

async function initFixEvents() {
  if (!window.__TAURI__ || !window.__TAURI__.event) return;
  await window.__TAURI__.event.listen("fix-log", (event) => {
    appendFixLog(event.payload);
  });
}

async function openFolder(game) {
  try {
    await invoke("open_folder", { path: game.path });
  } catch (err) {
    showToast(`Could not open folder: ${err}`);
  }
}

async function removeGame(game, mode) {
  const prompt =
    mode === "full"
      ? `Delete ${game.name} from disk and remove its SteaMidra metadata?`
      : `Remove ${game.name} from SteaMidra's library metadata?`;
  if (!window.confirm(prompt)) return;
  try {
    const result = await invoke("remove_game", {
      appId: String(game.app_id),
      gamePath: game.path || "",
      mode,
    });
    showToast(result.message || "Done");
    await loadLibrary();
  } catch (err) {
    showToast(`Remove failed: ${err}`);
  }
}

async function init() {
  searchEl.addEventListener("input", render);
  refreshBtn.addEventListener("click", loadLibrary);
  tabLibrary.addEventListener("click", () => switchView("library"));
  tabAdd.addEventListener("click", () => switchView("add"));
  tabFix.addEventListener("click", () => switchView("fix"));
  tabSettings.addEventListener("click", () => switchView("settings"));
  addSource.addEventListener("change", updateSourceFields);
  addForm.addEventListener("submit", handleAddSubmit);
  addCancel.addEventListener("click", handleAddCancel);
  addClearLog.addEventListener("click", () => {
    addLog.textContent = "";
  });
  fixGameSelect.addEventListener("change", () => {
    const option = fixGameSelect.selectedOptions[0];
    if (!option || !option.value) return;
    fixAppId.value = option.value;
    fixGameName.value = option.dataset.name || "";
    fixGameDir.value = option.dataset.path || "";
  });
  fixGseAuth.addEventListener("change", updateFixGseFields);
  fixSubmit.addEventListener("click", handleFixSubmit);
  fixRestore.addEventListener("click", handleRestore);
  fixCheckDrm.addEventListener("click", handleCheckDrm);
  fixCheckDlc.addEventListener("click", handleCheckDlc);
  fixMultiplayer.addEventListener("click", handleMultiplayerFix);
  fixCrackSubmit.addEventListener("click", handleCrackFix);
  fixClearLog.addEventListener("click", () => {
    fixLog.textContent = "";
  });
  updateSourceFields();
  updateFixGseFields();
  if (!invoke) {
    await loadLibrary();
    return;
  }
  await initAddEvents();
  await initFixEvents();
  await refreshInfo();
  if (currentView === "library") await loadLibrary();
}

init();
