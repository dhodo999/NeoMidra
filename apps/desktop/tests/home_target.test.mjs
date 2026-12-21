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
const homeTarget = require("../ui/home_target.js");

test("nameFromOutsidePath derives the folder name", () => {
  assert.equal(homeTarget.nameFromOutsidePath("C:\\Games\\My Game\\"), "My Game");
  assert.equal(homeTarget.nameFromOutsidePath("/home/deck/Games/Another"), "Another");
  assert.equal(homeTarget.nameFromOutsidePath("  "), "");
});

test("buildOutsideTarget normalizes name and optional numeric app id", () => {
  assert.equal(homeTarget.buildOutsideTarget("", "", ""), null);
  assert.deepEqual(homeTarget.buildOutsideTarget("C:\\Games\\My Game", "", ""), {
    app_id: "0",
    name: "My Game",
    path: "C:\\Games\\My Game",
    installed: true,
    outside: true,
  });
  assert.deepEqual(homeTarget.buildOutsideTarget("C:\\Games\\My Game", "Custom", "730"), {
    app_id: "730",
    name: "Custom",
    path: "C:\\Games\\My Game",
    installed: true,
    outside: true,
  });
  assert.equal(homeTarget.buildOutsideTarget("C:\\Games\\My Game", "", "abc").app_id, "0");
});
