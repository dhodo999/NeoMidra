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
const tabSettings = document.getElementById("tab-settings");
const viewLibrary = document.getElementById("view-library");
const viewAdd = document.getElementById("view-add");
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
  viewSettings.hidden = view !== "settings";
  tabLibrary.classList.toggle("active", view === "library");
  tabAdd.classList.toggle("active", view === "add");
  tabSettings.classList.toggle("active", view === "settings");
  searchEl.style.display = view === "library" ? "" : "none";
  refreshBtn.style.display = view === "library" ? "" : "none";
  if (view === "settings") loadSettings();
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
  tabSettings.addEventListener("click", () => switchView("settings"));
  addSource.addEventListener("change", updateSourceFields);
  addForm.addEventListener("submit", handleAddSubmit);
  addCancel.addEventListener("click", handleAddCancel);
  addClearLog.addEventListener("click", () => {
    addLog.textContent = "";
  });
  updateSourceFields();
  if (!invoke) {
    await loadLibrary();
    return;
  }
  await initAddEvents();
  await refreshInfo();
  if (currentView === "library") await loadLibrary();
}

init();
