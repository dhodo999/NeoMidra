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
  if (root) root.SteaMidraTutorial = api;
})(typeof window !== "undefined" ? window : null, function () {
  function steps(platform) {
    const linux = String(platform || "windows") !== "windows";
    const list = [
      {
        view: "home",
        selector: "#view-home .home-layout",
        title: "Add your first game",
        body: "SteaMidra starts from your target game. Pick an installed Steam game or a folder outside Steam on Home.",
      },
      {
        view: "store",
        selector: "#view-store .store-toolbar",
        title: "Find games in Store",
        body: "Search by name or App ID, choose a source, then open Download on a game card to add it through Steam or download it natively.",
      },
      {
        view: "queue",
        selector: "#view-queue .downloads-section",
        title: "Track downloads",
        body: "Active Downloads, the Download Queue and Download History stay separated here so you can pause, retry, clear finished rows or reopen a destination.",
      },
      {
        view: "fix",
        selector: "#view-fix .add-form",
        title: "Fix and emulate games",
        body: "Fix Game covers Goldberg setup, SteamStub removal, DLC checks, multiplayer fixes and SteamAutoCrack from one place.",
      },
      linux
        ? {
            view: "linux-guide",
            selector: "#view-linux-guide .guide-grid",
            title: "Linux Guide",
            body: "The Linux Guide covers SLSsteam setup, SteamOS Gaming Mode, Deck SafeMode and troubleshooting steps.",
          }
        : {
            view: "tools",
            selector: "#view-tools",
            title: "Tools and maintenance",
            body: "Tools holds DLC unlockers, AppList management, update blocking, provider cache actions and the Steam client downgrade.",
          },
      {
        view: "settings",
        selector: "#settings-tabs",
        title: "Tune preferences",
        body: "Settings covers themes, provider keys, cloud backup, updates and this tutorial. Replay it any time from Updates & About.",
      },
    ];
    return list;
  }

  return { steps };
});
