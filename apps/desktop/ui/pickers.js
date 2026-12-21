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

(function (root, factory) {
  const api = factory(root);
  if (typeof module === "object" && module.exports) module.exports = api;
  if (root) root.SteaMidraPickers = api;
})(typeof window !== "undefined" ? window : null, function (root) {
  const IMAGE_FILTER = {
    name: "Images",
    extensions: ["png", "jpg", "jpeg", "webp"],
  };
  const AVATAR_FILTER = {
    name: "Avatar image",
    extensions: ["png", "jpg", "jpeg"],
  };
  const LUA_FILTER = {
    name: "Lua / archive files",
    extensions: ["lua", "zip", "rar", "7z"],
  };
  const HTML_FILTER = {
    name: "HTML files",
    extensions: ["html", "htm"],
  };
  const JSON_FILTER = {
    name: "JSON files",
    extensions: ["json"],
  };
  const VDF_FILTER = {
    name: "VDF config",
    extensions: ["vdf"],
  };
  const YAML_FILTER = {
    name: "YAML config",
    extensions: ["yaml", "yml"],
  };
  const EXE_FILTER = {
    name: "Executables",
    extensions: ["exe"],
  };
  const ALL_FILES_FILTER = {
    name: "All files",
    extensions: ["*"],
  };

  const PICKER_SPECS = {
    "add-local-path": {
      title: "Select Lua File",
      directory: false,
      filters: [LUA_FILTER, ALL_FILES_FILTER],
    },
    "add-output-root": {
      title: "Select Content Output Folder",
      directory: true,
    },
    "batch-folder": {
      title: "Select Bulk Import Folder",
      directory: true,
    },
    "older-library-path": {
      title: "Select Steam Library Folder",
      directory: true,
    },
    "older-html-path": {
      title: "Select SteamDB Depot HTML",
      directory: false,
      filters: [HTML_FILTER, ALL_FILES_FILTER],
    },
    "fix-game-dir": {
      title: "Select Game Folder",
      directory: true,
    },
    "fix-avatar": {
      title: "Select Avatar Image",
      directory: false,
      filters: [AVATAR_FILTER],
    },
    "home-outside-path": {
      title: "Select Game Folder",
      directory: true,
    },
    "cloud-backup-root": {
      title: "Select Backup Folder",
      directory: true,
    },
    "cloud-rclone-exe": {
      title: "Select rclone Executable",
      directory: false,
      filters: [EXE_FILTER, ALL_FILES_FILTER],
    },
    "cloud-custom-path": {
      title: "Select Save Folder",
      directory: true,
    },
    "tools-game-dir": {
      title: "Select Game Folder",
      directory: true,
    },
    "tools-vdf-path": {
      title: "Select config.vdf",
      directory: false,
      filters: [VDF_FILTER, ALL_FILES_FILTER],
    },
    "legacy-import-path": {
      title: "Select Legacy SteaMidra Folder",
      directory: true,
    },
    "theme-background-input": {
      title: "Select Background Image",
      directory: false,
      filters: [IMAGE_FILTER],
    },
    "settings-avatar-path": {
      title: "Select Avatar Image",
      directory: false,
      filters: [AVATAR_FILTER],
    },
    "settings-export-path": {
      title: "Export Settings",
      save: true,
      defaultPath: "settings_export.json",
      buttonLabel: "Save As...",
      filters: [JSON_FILTER],
    },
    "settings-import-path": {
      title: "Select Settings Export",
      directory: false,
      filters: [JSON_FILTER, ALL_FILES_FILTER],
    },
    "autobackup-dest": {
      title: "Select Auto Backup Folder",
      directory: true,
    },
    "store-download-local-path": {
      title: "Select Lua File",
      directory: false,
      filters: [LUA_FILTER, ALL_FILES_FILTER],
    },
    "store-download-manifest-folder": {
      title: "Select Manifest Folder",
      directory: true,
    },
    "store-download-destination": {
      title: "Select Download Destination",
      directory: true,
    },
  };

  const SETTING_PICKERS = {
    steam_path: {
      title: "Select Steam Installation Folder",
      directory: true,
    },
    sls_config_loc: {
      title: "Select SLSsteam Config File",
      directory: false,
      filters: [YAML_FILTER, ALL_FILES_FILTER],
    },
    cloud_rclone_exe: {
      title: "Select rclone Executable",
      directory: false,
      filters: [EXE_FILTER, ALL_FILES_FILTER],
    },
    cloud_local_backup_dest: {
      title: "Select Local Cloud-Save Backup Folder",
      directory: true,
    },
    dlc_unlocker_cache: {
      title: "Select DLC Unlocker Cache Folder",
      directory: true,
    },
    custom_background_image: {
      title: "Select Background Image",
      directory: false,
      filters: [IMAGE_FILTER],
    },
  };

  function defaultDialog() {
    if (!root || !root.__TAURI__) return null;
    return root.__TAURI__.dialog || null;
  }

  function normalizePathResult(value) {
    if (Array.isArray(value)) {
      for (const item of value) {
        const normalized = normalizePathResult(item);
        if (normalized) return normalized;
      }
      return "";
    }
    if (value === null || value === undefined) return "";
    return String(value).trim();
  }

  async function pickPath(spec, options = {}) {
    const dialog = Object.prototype.hasOwnProperty.call(options, "dialog")
      ? options.dialog
      : defaultDialog();
    if (!dialog) throw new Error("Native file picker unavailable");
    if (!spec) throw new Error("Unknown file picker");
    const current = normalizePathResult(options.current);
    if (spec.save) {
      if (typeof dialog.save !== "function") {
        throw new Error("Native save dialog unavailable");
      }
      const result = await dialog.save({
        title: spec.title,
        defaultPath: current || spec.defaultPath || "",
        filters: spec.filters,
      });
      return normalizePathResult(result);
    }
    if (typeof dialog.open !== "function") {
      throw new Error("Native open dialog unavailable");
    }
    const dialogOptions = {
      title: spec.title,
      directory: Boolean(spec.directory),
      multiple: false,
      defaultPath: current,
    };
    if (Array.isArray(spec.filters) && spec.filters.length) {
      dialogOptions.filters = spec.filters;
    }
    const result = await dialog.open(dialogOptions);
    return normalizePathResult(result);
  }

  function attachPickerButton(input, spec, options = {}) {
    if (!input || !spec || !input.parentNode) return null;
    const selector = input.id ? `[data-picker-for="${input.id}"]` : "";
    const parent = input.parentElement;
    if (selector && parent) {
      const existing = parent.querySelector(selector);
      if (existing) return existing;
    }
    let group = parent && parent.classList.contains("path-input-group")
      ? parent
      : null;
    if (!group) {
      group = input.ownerDocument.createElement("span");
      group.className = "path-input-group";
      input.parentNode.insertBefore(group, input);
      group.appendChild(input);
    }
    const button = input.ownerDocument.createElement("button");
    button.type = "button";
    button.className = "browse-btn";
    button.textContent = spec.buttonLabel || "Browse";
    if (input.id) button.dataset.pickerFor = input.id;
    const aria = options.ariaLabel || spec.title || input.id || "path";
    button.setAttribute("aria-label", `${spec.buttonLabel || "Browse"} ${aria}`);
    button.addEventListener("click", async (event) => {
      event.preventDefault();
      button.disabled = true;
      try {
        const path = await pickPath(spec, { current: input.value || "" });
        if (!path) return;
        input.value = path;
        input.dispatchEvent(new Event("input", { bubbles: true }));
        input.dispatchEvent(new Event("change", { bubbles: true }));
        if (typeof options.onPicked === "function") {
          await options.onPicked(path, input);
        }
      } catch (err) {
        if (typeof options.onError === "function") {
          options.onError(err);
        } else if (root && typeof root.showToast === "function") {
          root.showToast(`Picker failed: ${err}`);
        }
      } finally {
        button.disabled = false;
      }
    });
    group.appendChild(button);
    return button;
  }

  return {
    PICKER_SPECS,
    SETTING_PICKERS,
    filters: {
      images: IMAGE_FILTER,
      avatar: AVATAR_FILTER,
      lua: LUA_FILTER,
      html: HTML_FILTER,
      json: JSON_FILTER,
      vdf: VDF_FILTER,
      yaml: YAML_FILTER,
      exe: EXE_FILTER,
      allFiles: ALL_FILES_FILTER,
    },
    normalizePathResult,
    pickPath,
    attachPickerButton,
  };
});
