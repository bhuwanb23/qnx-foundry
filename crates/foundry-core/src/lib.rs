//! Shared core for QNX Foundry.
//!
//! Phase 0 skeleton. Later phases add: config system, QNX compiler
//! wrapper, QEMU process manager, SSH/SCP executor, git integration,
//! and the report renderer. See `docs/dev-environment.md`.

pub mod config;

/// Crate name, used in `--version` output and reports.
pub const CRATE_NAME: &str = "foundry-core";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_is_set() {
        assert_eq!(CRATE_NAME, "foundry-core");
    }
}
