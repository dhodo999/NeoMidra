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
  const api = factory();
  if (typeof module === "object" && module.exports) module.exports = api;
  if (root) root.SteaMidraHomeTarget = api;
})(typeof window !== "undefined" ? window : null, function () {
  function nameFromOutsidePath(path) {
    const cleaned = String(path || "").trim().replace(/[\\/]+$/, "");
    if (!cleaned) return "";
    const parts = cleaned.split(/[\\/]+/);
    return (parts[parts.length - 1] || "").trim();
  }

  function buildOutsideTarget(path, name, appId) {
    const folder = String(path || "").trim();
    if (!folder) return null;
    const rawId = String(appId || "").trim();
    const normalizedId = /^\d+$/.test(rawId) ? rawId : "0";
    const label = String(name || "").trim() || nameFromOutsidePath(folder);
    return {
      app_id: normalizedId,
      name: label,
      path: folder,
      installed: true,
      outside: true,
    };
  }

  return { nameFromOutsidePath, buildOutsideTarget };
});
