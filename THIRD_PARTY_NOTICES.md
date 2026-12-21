# Third-Party Notices

SteaMidra is licensed under the GNU General Public License v3.0 for its own source code.
Bundled third-party components remain under their own licenses and authorship; full notices
are in `docs/Third-party notices.md`, and license texts are in `third_party_licenses/`.

## steamkit-rs

SteaMidra uses `steamkit-rs` 1.0.2 for its Steam CM session.

- License: GNU Lesser General Public License v2.1 only (LGPL-2.1-only)
- License text: `third_party_licenses/steamkit-rs.LICENSE`
- Source: `vendor/steamkit-rs` (vendored copy)
- Modifications: `third_party_licenses/steamkit-rs.PATCH.md` (build-only fix gating
  `WindowsMachineInfoProvider` behind `target_os = "windows"` so Linux builds compile)
- Upstream attribution and license terms are preserved in the vendored source.
