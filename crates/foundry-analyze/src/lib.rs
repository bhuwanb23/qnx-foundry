//! Static analysis for QNX Foundry (Phase 7).
//!
//! Phase 0 skeleton. Later phases add: QNX image buildfile linting
//! and slog2 log analysis with severity histogram and health verdict.

/// Crate name, used in reports.
pub const CRATE_NAME: &str = "foundry-analyze";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_is_set() {
        assert_eq!(CRATE_NAME, "foundry-analyze");
    }
}
