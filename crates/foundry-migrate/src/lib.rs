//! Migration scanner for QNX Foundry (Phase 6).
//!
//! `foundry migrate <path>` scans a QNX 7.x codebase for SDP 8.0
//! breaking changes: discovery and file classification (§6.1), a
//! dual-engine scanner (§6.2 — regex engine plus a pure-Rust
//! AST-lite engine behind a trait), the ten-category pattern
//! database (§6.3/§6.4), and four-step dedup/ranking (§6.5).
//! Confidence modifiers (§6.6), full renderers (§6.7/§6.10), CI
//! mode (§6.8) and watch mode (§6.9) build on this core.

pub mod dedup;
pub mod discovery;
pub mod engine_a;
pub mod engine_b;
pub mod output;
pub mod patterns;
pub mod regions;
pub mod scan;
pub mod types;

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
