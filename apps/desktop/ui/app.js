// SteaMidra desktop library view logic.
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

let games = [];
let toastTimer = null;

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
  if (!invoke) {
    await loadLibrary();
    return;
  }
  try {
    const info = await invoke("app_info");
    steamPathEl.textContent = info.steam_path || "(not detected)";
    dataDirEl.textContent = info.data_dir || "(unknown)";
    versionEl.textContent = `Rust desktop shell v${info.version}`;
  } catch (err) {
    console.debug("app_info failed", err);
  }
  await loadLibrary();
}

init();
