//! The pipeline state object (§5.2.2).
//!
//! One [`PortState`] is threaded through every stage and accumulated
//! as the pipeline progresses: the repository location, the detected
//! build system, the generated toolchain configuration, the full
//! iteration history, the currently unresolved errors, the fix
//! strategy, the stage flags, and the final verdict. Stage 12 (§5.14)
//! generates the porting report from this object, so everything here
//! is `serde`-serializable from day one.

use std::path::PathBuf;

use foundry_core::config::{Arch, Strategy};
use serde::{Deserialize, Serialize};

/// How fixes are applied (§5.2.2). The shared config enum: one type,
/// so the CLI flag, the `[port]` config section, and the pipeline
/// state can never disagree about spelling.
pub type FixStrategy = Strategy;

/// Final pipeline verdict (§5.2.2). `None` in [`PortState`] until the
/// pipeline reaches an exit condition (§5.2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Verdict {
    /// The build produces a binary with zero errors.
    FullyPorted,
    /// Progress was made but manual work remains.
    PartiallyPorted,
    /// The pipeline never got a working build.
    Failed,
}

impl Verdict {
    /// Human-readable label for reports and progress output.
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::FullyPorted => "FULLY PORTED",
            Verdict::PartiallyPorted => "PARTIALLY PORTED",
            Verdict::Failed => "FAILED",
        }
    }
}

/// Validated pipeline input: CLI flag + config merge result (§5.3.1).
///
/// Construction is plain data; the rules (iteration bounds, flag
/// conflicts) live in [`crate::validate::validate_options`], which the
/// pipeline runs as its first step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortOptions {
    /// Repository URL exactly as the user gave it.
    pub url: String,
    /// Patch the sources, or satisfy missing APIs via libqnxcompat.
    pub strategy: FixStrategy,
    /// Auto-fix loop bound (§5.2.3). Spec default 10; the `[port]`
    /// config section may override it before this struct is built.
    pub max_iterations: u32,
    /// Target architecture; porting runs one arch at a time (§5.3.1).
    pub arch: Arch,
    /// Skip the QEMU deployment stage (§5.12).
    pub no_qemu: bool,
    /// Run the smoke test stage (§5.13). Conflicts with `no_qemu`.
    pub smoke_test: bool,
    /// Generate the report stage (§5.14).
    pub report: bool,
    /// Answer "fresh workspace" without prompting (§5.3.2).
    pub yes: bool,
}

impl PortOptions {
    /// Options with spec defaults, for callers that only have a URL.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            strategy: Strategy::Patch,
            max_iterations: 10,
            arch: Arch::X86_64,
            no_qemu: false,
            smoke_test: false,
            report: true,
            yes: false,
        }
    }
}

/// One compiler diagnostic, reduced to its fingerprint inputs (§5.2.3).
///
/// The full diagnostic type arrives with Stage 6 (§5.8); convergence
/// tracking needs exactly these three fields — file, line, message —
/// and deliberately excludes the column, which reformatting can shift.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DiagnosticFingerprint {
    /// Source file the diagnostic points at.
    pub file: String,
    /// One-based line number.
    pub line: u32,
    /// Diagnostic message text.
    pub message: String,
}

/// Everything one auto-fix iteration (§5.2.1, stages 6–9) did.
///
/// Populated by later stages; Stage 1 creates the empty history.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IterationRecord {
    /// Iteration number, starting at 1.
    pub number: u32,
    /// Diagnostics seen at the start of this iteration.
    pub diagnostics: Vec<DiagnosticFingerprint>,
    /// Rule ids matched against those diagnostics (§5.9).
    pub matched_rules: Vec<String>,
    /// Human-readable descriptions of the fixes applied (§5.10).
    pub applied_fixes: Vec<String>,
}

/// The central pipeline state (§5.2.2), accumulated across all stages
/// and serialized into the final report by Stage 12 (§5.14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortState {
    /// The validated input this run was started with.
    pub options: PortOptions,
    /// Short repository name extracted from the URL (§5.3.1).
    pub repo_name: String,
    /// Persistent workspace directory for this repository (§5.3.2).
    pub workspace: Option<PathBuf>,
    /// Repository clone inside the workspace (Stage 2, §5.4).
    pub repo_path: Option<PathBuf>,
    /// Detected build system and its confidence (Stage 3, §5.5).
    pub build_system: Option<String>,
    /// Generated toolchain configuration path (Stage 4, §5.6).
    pub toolchain_config: Option<PathBuf>,
    /// One record per completed auto-fix iteration.
    pub iterations: Vec<IterationRecord>,
    /// Errors no rule has matched yet (manual work remaining).
    pub unresolved: Vec<DiagnosticFingerprint>,
    /// Set when the pipeline reaches an exit condition (§5.2.1).
    pub verdict: Option<Verdict>,
}

impl PortState {
    /// A fresh state for `options`, before Stage 1 fills in the
    /// repository name and workspace.
    pub fn new(options: PortOptions) -> Self {
        Self {
            options,
            repo_name: String::new(),
            workspace: None,
            repo_path: None,
            build_system: None,
            toolchain_config: None,
            iterations: Vec::new(),
            unresolved: Vec::new(),
            verdict: None,
        }
    }

    /// Errors remaining, as shown by the progress display (§5.3.3).
    pub fn error_count(&self) -> usize {
        self.unresolved.len()
    }

    /// `(current, max)` iteration counters for the progress display.
    pub fn iteration_counters(&self) -> (u32, u32) {
        (self.iterations.len() as u32, self.options.max_iterations)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_spec() {
        let opts = PortOptions::new("https://github.com/gabime/spdlog");
        assert_eq!(opts.strategy, Strategy::Patch);
        assert_eq!(opts.max_iterations, 10);
        assert_eq!(opts.arch, Arch::X86_64);
        assert!(opts.report);
        assert!(!opts.no_qemu && !opts.smoke_test && !opts.yes);
    }

    #[test]
    fn fresh_state_is_empty_and_undecided() {
        let state = PortState::new(PortOptions::new("https://github.com/gabime/spdlog"));
        assert!(state.workspace.is_none());
        assert!(state.iterations.is_empty());
        assert!(state.unresolved.is_empty());
        assert_eq!(state.verdict, None);
        assert_eq!(state.error_count(), 0);
        assert_eq!(state.iteration_counters(), (0, 10));
    }

    #[test]
    fn verdict_labels_match_spec() {
        assert_eq!(Verdict::FullyPorted.as_str(), "FULLY PORTED");
        assert_eq!(Verdict::PartiallyPorted.as_str(), "PARTIALLY PORTED");
        assert_eq!(Verdict::Failed.as_str(), "FAILED");
    }
}
