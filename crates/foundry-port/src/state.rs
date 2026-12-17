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
    /// Clone with full history instead of depth 1 (§5.4.1).
    pub full_clone: bool,
    /// Fetch submodules after clone (§5.17.2; `--no-submodules` opts out).
    pub submodules: bool,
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
            full_clone: false,
            submodules: true,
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
/// Iteration 0 is the Stage 4 pre-build record (§5.6.6): no
/// diagnostics, only toolchain-carried fixes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IterationRecord {
    /// Iteration number; 0 for the pre-build record (§5.6.6).
    pub number: u32,
    /// Diagnostics seen at the start of this iteration (§5.8).
    pub diagnostics: Vec<crate::diagnostics::PortDiagnostic>,
    /// Rule ids matched against those diagnostics (§5.9).
    pub matched_rules: Vec<u32>,
    /// Human-readable descriptions of the fixes applied (§5.10).
    pub applied_fixes: Vec<String>,
    /// Fixes reverted by the regression handler (§5.11.3).
    #[serde(default)]
    pub reverted_fixes: Vec<String>,
    /// Files the patcher modified in this iteration (report §2).
    #[serde(default)]
    pub files_modified: Vec<String>,
}

/// Whether a rule's fix actually resolved its diagnostics (§5.15.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleEffect {
    /// The addressed errors were gone after the rebuild.
    Fixed,
    /// The addressed errors persisted after the rebuild.
    Persisted,
    /// The fix was reverted by the regression handler (§5.11.3).
    Regressed,
}

/// One rule-effectiveness observation (§5.15.2), recorded per
/// iteration and merged into the cross-run stats store at Stage 12.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleOutcome {
    /// Rule that fired.
    pub rule_id: u32,
    /// Iteration it fired in.
    pub iteration: u32,
    /// What happened to its diagnostics.
    pub effect: RuleEffect,
}

/// How the auto-fix loop exited (§5.11.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopExit {
    /// Exit 1: zero errors after a rebuild — proceed to Stage 10.
    Success,
    /// Exit 2: same errors twice in a row.
    Stall,
    /// Exit 3: configured iteration bound reached (§5.2.3).
    MaxIterations,
    /// Exit 4: errors remain but no rule matches any of them.
    NoMatchingRules,
    /// Exit 5: consecutive regressions — recommend the other strategy.
    RegressionSpiral,
}

impl LoopExit {
    /// Human-readable label for notes and reports.
    pub fn as_str(self) -> &'static str {
        match self {
            LoopExit::Success => "success",
            LoopExit::Stall => "stall",
            LoopExit::MaxIterations => "max iterations",
            LoopExit::NoMatchingRules => "no matching rules",
            LoopExit::RegressionSpiral => "regression spiral",
        }
    }
}

/// Whether a pre-build fix (§5.6.6) is fully handled by the generated
/// toolchain configuration, or still needs a source edit in Stage 8.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrebuildFixStatus {
    /// Encoded in the toolchain/cross/env configuration; no source
    /// edit needed.
    AppliedViaToolchain,
    /// Recorded now, applied by the Stage 8 AST patcher (§5.10).
    PendingStage8,
}

/// One pre-build fix computed in Stage 4 (§5.6.6), before the first
/// compile attempt. Fixes handled via toolchain injection are
/// `AppliedViaToolchain`; the rest wait for Stage 8.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrebuildFix {
    /// What the fix does, in human-readable form.
    pub description: String,
    /// Whether Stage 4 already handles it or Stage 8 must.
    pub status: PrebuildFixStatus,
}

/// Classification of the first build attempt (§5.7.3). Stage 6 (§5.8)
/// consumes the captured output behind `CompileErrors`/`LinkerErrors`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FirstBuildOutcome {
    /// Clean port: the project built with no source changes (§5.7.4).
    Success,
    /// qcc reported compile errors (expected case → Stage 6).
    CompileErrors {
        /// Error lines counted in the streamed output.
        count: usize,
    },
    /// Compilation progressed but linking failed.
    LinkerErrors {
        /// Linker error lines counted in the streamed output.
        count: usize,
    },
    /// The configure step failed before any C file compiled.
    ConfigureFailed {
        /// Tail of the configure output, for the report.
        tail: String,
    },
    /// A required tool (cmake, make, …) was not found.
    ToolNotFound {
        /// Program that could not be spawned.
        tool: String,
    },
    /// The build ran out of disk space.
    OutOfDisk,
}

impl FirstBuildOutcome {
    /// Short label for progress output and the report.
    pub fn as_str(&self) -> String {
        match self {
            FirstBuildOutcome::Success => "success (clean port)".into(),
            FirstBuildOutcome::CompileErrors { count } => {
                format!("compile errors ({count} error lines)")
            }
            FirstBuildOutcome::LinkerErrors { count } => {
                format!("linker errors ({count} error lines)")
            }
            FirstBuildOutcome::ConfigureFailed { .. } => "configure failed".into(),
            FirstBuildOutcome::ToolNotFound { tool } => format!("tool not found: {tool}"),
            FirstBuildOutcome::OutOfDisk => "out of disk space".into(),
        }
    }
}

/// One diagnostic the matcher refused to fix because it sits in a
/// `__linux__`-only preprocessor branch (§12.4 IT-PORT-010).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardSuppression {
    pub diagnostic_id: u64,
    pub file: String,
    pub line: u32,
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
    /// Full SHA cloned in Stage 2, for the report and PR text (§5.4.3).
    pub clone_sha: Option<String>,
    /// Upstream default branch, read from the clone (§5.4.3).
    pub default_branch: Option<String>,
    /// Porting branch created in Stage 2 (§5.4.4).
    pub port_branch: Option<String>,
    /// Build-system detection report (Stage 3, §5.5).
    pub detection: Option<crate::detect::DetectionReport>,
    /// Generated toolchain configuration path (Stage 4, §5.6).
    pub toolchain_config: Option<PathBuf>,
    /// Build directory inside the clone (Stage 4, §5.6).
    pub build_dir: Option<PathBuf>,
    /// Pre-build fixes computed in Stage 4 (§5.6.6).
    pub prebuild_fixes: Vec<PrebuildFix>,
    /// Classification of the first build (Stage 5, §5.7.3).
    pub first_build: Option<FirstBuildOutcome>,
    /// Complete captured output of the first build, for Stage 6.
    pub first_build_output: Option<String>,
    /// One record per completed auto-fix iteration.
    pub iterations: Vec<IterationRecord>,
    /// Errors no rule has matched yet (manual work remaining).
    pub unresolved: Vec<crate::diagnostics::PortDiagnostic>,
    /// How the auto-fix loop exited (§5.11.5), once it has run.
    pub loop_exit: Option<LoopExit>,
    /// Regression-handler findings (§5.11.3), human-readable.
    #[serde(default)]
    pub regressions: Vec<String>,
    /// Diagnostics suppressed by `__linux__` guards (IT-PORT-010),
    /// accumulated across iterations, deduped by (file, line).
    #[serde(default)]
    pub suppressed_by_guard: Vec<GuardSuppression>,
    /// QEMU deployment record (Stage 10, §5.12.4 step 6).
    #[serde(default)]
    pub deployment: Option<crate::deploy::DeploymentReport>,
    /// Smoke test result (Stage 11, §5.13), once it has run.
    #[serde(default)]
    pub smoke: Option<crate::smoke::SmokeResult>,
    /// Directory holding the Stage 12 report artifacts (§5.14).
    #[serde(default)]
    pub report_dir: Option<PathBuf>,
    /// Rule-database version this run used (§5.15.1).
    #[serde(default)]
    pub rule_db_version: String,
    /// Per-iteration rule effectiveness observations (§5.15.2).
    #[serde(default)]
    pub rule_outcomes: Vec<RuleOutcome>,
    /// The project already carries some QNX support (§5.17.3).
    #[serde(default)]
    pub existing_qnx_support: bool,
    /// Rule ids dropped by explicit-conflict resolution (§5.15.4).
    #[serde(default)]
    pub conflicts_dropped: Vec<u32>,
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
            clone_sha: None,
            default_branch: None,
            port_branch: None,
            detection: None,
            toolchain_config: None,
            build_dir: None,
            prebuild_fixes: Vec::new(),
            first_build: None,
            first_build_output: None,
            iterations: Vec::new(),
            unresolved: Vec::new(),
            loop_exit: None,
            regressions: Vec::new(),
            suppressed_by_guard: Vec::new(),
            deployment: None,
            smoke: None,
            report_dir: None,
            rule_db_version: crate::rules::RULE_DB_VERSION.to_string(),
            rule_outcomes: Vec::new(),
            existing_qnx_support: false,
            conflicts_dropped: Vec::new(),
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
