//! Migration scanner for QNX Foundry (Phase 6).
//!
//! `foundry migrate <path>` scans a QNX 7.x codebase for SDP 8.0
//! breaking changes: discovery and file classification (§6.1), a
//! dual-engine scanner (§6.2 — regex engine plus a pure-Rust
//! AST-lite engine behind a trait), the ten-category pattern
//! database (§6.3/§6.4), four-step dedup/ranking (§6.5), and the
//! §6.6 confidence modifiers applied to the deduplicated set.
//! Full report renderers (§6.7/§6.10), CI mode (§6.8) and watch
//! mode (§6.9) build on this core.
//!
//! Line endings (spec 16.4.5): both engines scan text as read.
//! Rust's regex engine matches `$` at `\n` and `\r\n` alike, so
//! CRLF trees (common in Windows-developed QNX projects) scan
//! correctly with no normalisation. This crate has no tree-sitter
//! engine — the AST-lite engine is line-oriented — so the
//! spec's CRLF→LF normalise-and-remap requirement does not arise;
//! if a tree-sitter engine is ever added it must implement that
//! remapping before its results are trusted for locations.

pub mod dedup;
pub mod discovery;
pub mod engine_a;
pub mod engine_b;
pub mod modifiers;
pub mod output;
pub mod patterns;
pub mod regions;
pub mod scan;
pub mod types;
pub mod watch;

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
