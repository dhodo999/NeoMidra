# Local patch: steamkit-rs 1.0.2

This vendored copy of `steamkit-rs` 1.0.2 (LGPL-2.1-only, see `LICENSE`) carries one
compile fix: the `IMachineInfoProvider` implementation for
`WindowsMachineInfoProvider` is gated behind `#[cfg(target_os = "windows")]`.
Upstream left that impl unconditional while its helper functions
(`query_machine_guid`, `read_physical_mac_addresses`) are Windows-only, which
breaks Linux builds.

It also adds `CREATE_NO_WINDOW` (`0x0800_0000`) to the Windows child processes
used for machine-id and OS detection (`reg`, PowerShell and `cmd /c ver`), so
opening a Steam CM session from the GUI does not flash console windows.

Remove this patch once upstream ships the same fixes.
