# Local patch: steamkit-rs 1.0.2

This vendored copy of `steamkit-rs` 1.0.2 (LGPL-2.1-only, see `LICENSE`) carries one
compile fix: the `IMachineInfoProvider` implementation for
`WindowsMachineInfoProvider` is gated behind `#[cfg(target_os = "windows")]`.
Upstream left that impl unconditional while its helper functions
(`query_machine_guid`, `read_physical_mac_addresses`) are Windows-only, which
breaks Linux builds. Windows behavior is unchanged.

Remove this patch once upstream ships the same fix.
