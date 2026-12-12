//! Terminal dashboard for QNX Foundry (Phase 10).
//!
//! Phase 0 skeleton. The dashboard is the last priority: terminal
//! and HTML reports carry v1. This crate gains `ratatui` only in
//! Phase 10, after the core loop (doctor, port, qemu) works.

/// Crate name, used in reports.
pub const CRATE_NAME: &str = "foundry-dashboard";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_is_set() {
        assert_eq!(CRATE_NAME, "foundry-dashboard");
    }
}
