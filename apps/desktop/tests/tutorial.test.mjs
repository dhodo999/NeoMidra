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
const tutorial = require("../ui/tutorial.js");

test("tutorial steps cover the desktop core workflow", () => {
  const steps = tutorial.steps("windows");
  assert.ok(steps.length >= 6);
  assert.deepEqual(
    steps.map((step) => step.view),
    ["home", "store", "queue", "fix", "tools", "settings"]
  );
  for (const step of steps) {
    assert.ok(step.selector && step.title && step.body);
  }
  assert.ok(steps.every((step) => !/Linux Guide/.test(step.title)));
});

test("Linux tutorial swaps the tools stop for the Linux Guide", () => {
  const steps = tutorial.steps("linux");
  assert.ok(steps.some((step) => step.view === "linux-guide"));
  assert.ok(!steps.some((step) => step.view === "tools"));
});
