//! Static analysis for QNX Foundry (Phase 7).
//!
//! Tool 7A (§7.1): QNX image buildfile linter — hand-written
//! parser producing an Abstract Buildfile Tree, a 35-rule lint
//! database across five categories (deprecated components,
//! capability security, required services, structure, best
//! practices), and the §7.1.5 five-section report.
//! Tool 7B (§7.2): slog2 log analyzer — severity histogram,
//! burst detection, HEALTHY/DEGRADED/CRITICAL verdict,
//! per-component analysis, rate trend. Both tools share the
//! §7.3 report envelope (tool_id/verdict/summary).

pub mod abt;
pub mod capabilities;
pub mod engine;
pub mod log_output;
pub mod loganalysis;
pub mod output;
pub mod parser;
pub mod report;
pub mod rules;
pub mod slog2;

/// Crate name, used in reports.
pub const CRATE_NAME: &str = "foundry-analyze";

/// §7.4 library entry for future phases (trace collects logs,
/// analyze analyzes them): load a log input (text file,
/// directory, or `.kev` via traceprinter) and run the full
/// §7.2 analysis without CLI formatting.
pub fn analyze_logs(
    path: &std::path::Path,
    opts: &loganalysis::AnalysisOptions,
    boot_epoch: Option<i64>,
) -> Result<log_output::LogReport, String> {
    let session = slog2::load_session(path, boot_epoch)?;
    Ok(log_output::analyze_session(&session, opts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_is_set() {
        assert_eq!(CRATE_NAME, "foundry-analyze");
    }
}
