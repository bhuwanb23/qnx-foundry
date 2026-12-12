//! Migration scanner for QNX Foundry (Phase 6).
//!
//! Phase 0 skeleton. Later phases add: QNX 7 to 8.0 breaking-change
//! scan (io-pkt to io-sock, interrupt APIs, QNET, slogger, ABI
//! changes) with severity-grouped reports.

/// Crate name, used in reports.
pub const CRATE_NAME: &str = "foundry-migrate";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_is_set() {
        assert_eq!(CRATE_NAME, "foundry-migrate");
    }
}
