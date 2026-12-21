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

import assert from "node:assert/strict";
import test from "node:test";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const pickers = require("../ui/pickers.js");

test("path field registry covers every desktop path input", () => {
  const expected = [
    "add-local-path",
    "add-output-root",
    "batch-folder",
    "older-library-path",
    "older-html-path",
    "fix-game-dir",
    "fix-avatar",
    "home-outside-path",
    "legacy-import-path",
    "cloud-backup-root",
    "cloud-rclone-exe",
    "cloud-custom-path",
    "tools-game-dir",
    "tools-vdf-path",
    "theme-background-input",
    "settings-avatar-path",
    "settings-export-path",
    "settings-import-path",
    "autobackup-dest",
    "store-download-local-path",
    "store-download-manifest-folder",
    "store-download-destination",
  ];
  for (const id of expected) {
    assert.ok(pickers.PICKER_SPECS[id], `missing picker spec for ${id}`);
  }
  assert.equal(pickers.PICKER_SPECS["add-local-path"].directory, false);
  assert.deepEqual(pickers.PICKER_SPECS["add-local-path"].filters[0].extensions, [
    "lua",
    "zip",
    "rar",
    "7z",
  ]);
  assert.equal(pickers.PICKER_SPECS["fix-game-dir"].directory, true);
  assert.equal(pickers.PICKER_SPECS["home-outside-path"].directory, true);
  assert.equal(pickers.PICKER_SPECS["legacy-import-path"].directory, true);
  assert.equal(pickers.PICKER_SPECS["cloud-rclone-exe"].directory, false);
  assert.deepEqual(pickers.PICKER_SPECS["fix-avatar"].filters[0].extensions, [
    "png",
    "jpg",
    "jpeg",
  ]);
  assert.deepEqual(pickers.PICKER_SPECS["theme-background-input"].filters[0].extensions, [
    "png",
    "jpg",
    "jpeg",
    "webp",
  ]);
  assert.deepEqual(pickers.PICKER_SPECS["settings-avatar-path"].filters[0].extensions, [
    "png",
    "jpg",
    "jpeg",
  ]);
  assert.equal(pickers.PICKER_SPECS["store-download-local-path"].directory, false);
  assert.equal(pickers.PICKER_SPECS["store-download-manifest-folder"].directory, true);
  assert.equal(pickers.PICKER_SPECS["store-download-destination"].directory, true);
  assert.equal(pickers.PICKER_SPECS["settings-export-path"].save, true);
  assert.equal(pickers.PICKER_SPECS["settings-export-path"].defaultPath, "settings_export.json");
});

test("settings registry offers pickers for path-like keys", () => {
  for (const key of [
    "steam_path",
    "sls_config_loc",
    "cloud_rclone_exe",
    "cloud_local_backup_dest",
    "dlc_unlocker_cache",
    "custom_background_image",
  ]) {
    assert.ok(pickers.SETTING_PICKERS[key], `missing settings picker for ${key}`);
  }
  assert.equal(pickers.SETTING_PICKERS.steam_path.directory, true);
  assert.equal(pickers.SETTING_PICKERS.cloud_rclone_exe.directory, false);
});

test("normalizePathResult handles single, array, null and blank values", () => {
  assert.equal(pickers.normalizePathResult(null), "");
  assert.equal(pickers.normalizePathResult(undefined), "");
  assert.equal(pickers.normalizePathResult(""), "");
  assert.equal(pickers.normalizePathResult("  C:\\Game  "), "C:\\Game");
  assert.equal(pickers.normalizePathResult(["C:\\one.lua", "C:\\two.lua"]), "C:\\one.lua");
  assert.equal(pickers.normalizePathResult([]), "");
});

test("pickPath opens a filtered file dialog and returns the selection", async () => {
  const calls = [];
  const dialog = {
    async open(options) {
      calls.push(options);
      return "C:\\games\\game.lua";
    },
  };
  const path = await pickers.pickPath(
    pickers.PICKER_SPECS["add-local-path"],
    { current: "C:\\games\\old.lua", dialog },
  );
  assert.equal(path, "C:\\games\\game.lua");
  assert.equal(calls.length, 1);
  assert.equal(calls[0].title, "Select Lua File");
  assert.equal(calls[0].directory, false);
  assert.equal(calls[0].multiple, false);
  assert.equal(calls[0].defaultPath, "C:\\games\\old.lua");
  assert.deepEqual(calls[0].filters[0].extensions, ["lua", "zip", "rar", "7z"]);
});

test("pickPath opens a folder dialog for directory fields", async () => {
  const calls = [];
  const dialog = {
    async open(options) {
      calls.push(options);
      return ["C:\\Program Files (x86)\\Steam"];
    },
  };
  const path = await pickers.pickPath(
    pickers.SETTING_PICKERS.steam_path,
    { current: "", dialog },
  );
  assert.equal(path, "C:\\Program Files (x86)\\Steam");
  assert.equal(calls[0].directory, true);
  assert.equal(calls[0].multiple, false);
  assert.equal(calls[0].filters, undefined);
});

test("pickPath uses the save dialog for export paths", async () => {
  const calls = [];
  const dialog = {
    async open() {
      throw new Error("open should not be called");
    },
    async save(options) {
      calls.push(options);
      return "C:\\exports\\settings.json";
    },
  };
  const path = await pickers.pickPath(
    pickers.PICKER_SPECS["settings-export-path"],
    { current: "", dialog },
  );
  assert.equal(path, "C:\\exports\\settings.json");
  assert.equal(calls.length, 1);
  assert.equal(calls[0].title, "Export Settings");
  assert.equal(calls[0].defaultPath, "settings_export.json");
  assert.deepEqual(calls[0].filters[0].extensions, ["json"]);
});

test("pickPath returns empty string on cancel and throws without dialog API", async () => {
  const cancelDialog = {
    async open() {
      return null;
    },
  };
  assert.equal(
    await pickers.pickPath(pickers.PICKER_SPECS["batch-folder"], {
      dialog: cancelDialog,
    }),
    "",
  );
  await assert.rejects(
    () => pickers.pickPath(pickers.PICKER_SPECS["batch-folder"], { dialog: null }),
    /unavailable/i,
  );
});
