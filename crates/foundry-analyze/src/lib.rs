//! Static analysis for QNX Foundry (Phase 7).
//!
//! Tool 7A (§7.1): QNX image buildfile linter — hand-written
//! parser producing an Abstract Buildfile Tree, a 35-rule lint
//! database across five categories (deprecated components,
//! capability security, required services, structure, best
//! practices), and the §7.1.5 five-section report.
//! Tool 7B (§7.2, slog2 log analyzer) follows in the next pass.

pub mod abt;
pub mod capabilities;
pub mod engine;
pub mod output;
pub mod parser;
pub mod report;
pub mod rules;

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
