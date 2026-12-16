//! The twelve-stage pipeline runner (§5.2.1).
//!
//! Stages run in spec order; each either succeeds and passes control
//! onward or fails and stops the run with a typed outcome. Stages
//! 6–9 form the auto-fix loop (§5.8–§5.11) with its four exit
//! conditions, tracked by [`crate::convergence`].
//!
//! Status: only Stage 1 (§5.3, input validation & pre-flight) is
//! implemented. Stages 2–12 are typed stubs ([`stage_repository_clone`]
//! and friends) that return [`StageNotYetImplemented`]; the runner
//! stops after Stage 1 with [`PipelineOutcome::IncompleteAfterStage1`]
//! so an unimplemented stage can never look like a finished port.

use std::fmt;
use std::path::{Path, PathBuf};

use foundry_core::config::Config;
use foundry_core::paths::Paths;
use foundry_core::proc::Runner;

use crate::preflight;
use crate::progress::ProgressReporter;
use crate::state::PortState;
use crate::validate;
use crate::workspace::{self, WorkspaceChoice};

/// The twelve pipeline stages in execution order (§5.2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    /// §5.3 Input Validation & Pre-flight.
    InputValidation,
    /// §5.4 Repository Clone.
    RepositoryClone,
    /// §5.5 Build System Detection.
    BuildSystemDetection,
    /// §5.6 Toolchain Configuration Generation.
    ToolchainConfig,
    /// §5.7 Initial Build Attempt.
    InitialBuild,
    /// §5.8 Error Parsing & Diagnostic Extraction.
    ErrorParsing,
    /// §5.9 Rule Matching.
    RuleMatching,
    /// §5.10 Fix Application (AST Patcher).
    FixApplication,
    /// §5.11 Rebuild & Convergence Check.
    Rebuild,
    /// §5.12 QEMU Deployment.
    QemuDeployment,
    /// §5.13 Smoke Testing.
    SmokeTest,
    /// §5.14 Report & Patch Generation.
    ReportGeneration,
}

impl Stage {
    /// All stages in execution order.
    pub const ALL: [Stage; 12] = [
        Stage::InputValidation,
        Stage::RepositoryClone,
        Stage::BuildSystemDetection,
        Stage::ToolchainConfig,
        Stage::InitialBuild,
        Stage::ErrorParsing,
        Stage::RuleMatching,
        Stage::FixApplication,
        Stage::Rebuild,
        Stage::QemuDeployment,
        Stage::SmokeTest,
        Stage::ReportGeneration,
    ];

    /// One-based position in the pipeline.
    pub fn number(self) -> u8 {
        Self::ALL.iter().position(|s| *s == self).unwrap() as u8 + 1
    }

    /// Label shown by the progress display (§5.3.3).
    pub fn label(self) -> &'static str {
        match self {
            Stage::InputValidation => "Validating Input",
            Stage::RepositoryClone => "Cloning",
            Stage::BuildSystemDetection => "Detecting Build System",
            Stage::ToolchainConfig => "Configuring Toolchain",
            Stage::InitialBuild => "Building",
            Stage::ErrorParsing => "Analyzing Errors",
            Stage::RuleMatching => "Matching Rules",
            Stage::FixApplication => "Applying Fixes",
            Stage::Rebuild => "Rebuilding",
            Stage::QemuDeployment => "Deploying to QEMU",
            Stage::SmokeTest => "Smoke Testing",
            Stage::ReportGeneration => "Generating Report",
        }
    }

    /// Spec section that defines this stage.
    pub fn spec_section(self) -> &'static str {
        match self {
            Stage::InputValidation => "§5.3",
            Stage::RepositoryClone => "§5.4",
            Stage::BuildSystemDetection => "§5.5",
            Stage::ToolchainConfig => "§5.6",
            Stage::InitialBuild => "§5.7",
            Stage::ErrorParsing => "§5.8",
            Stage::RuleMatching => "§5.9",
            Stage::FixApplication => "§5.10",
            Stage::Rebuild => "§5.11",
            Stage::QemuDeployment => "§5.12",
            Stage::SmokeTest => "§5.13",
            Stage::ReportGeneration => "§5.14",
        }
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.label(), self.spec_section())
    }
}

/// Returned by stage stubs until their phase lands them (§5.4–§5.14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageNotYetImplemented {
    /// The stage that is not implemented yet.
    pub stage: Stage,
}

impl fmt::Display for StageNotYetImplemented {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "stage {} ({}) is not implemented yet; it is built per {}",
            self.stage.number(),
            self.stage,
            self.stage.spec_section()
        )
    }
}

/// External services the pipeline needs. Everything the outside
/// world can inject lives here, so tests run the whole Stage 1 flow
/// with fakes and a temporary filesystem.
pub struct PipelineServices<'a> {
    /// Resolved configuration (SDP paths, qcc location, defaults).
    pub config: &'a Config,
    /// Installation paths (workspaces root, QEMU instances).
    pub paths: &'a Paths,
    /// Process runner for `qcc`/`git`/`cmake` probes.
    pub runner: &'a dyn Runner,
    /// Progress display (§5.3.3).
    pub progress: &'a dyn ProgressReporter,
    /// Decides reuse/fresh/abort for an existing workspace (§5.3.2).
    /// `None` means non-interactive without `--yes`: an existing
    /// workspace is then an error, never a guess.
    pub prompter: Option<&'a dyn Fn(&Path) -> WorkspaceChoice>,
    /// Test/embedder seam: skip live probing and classify this
    /// environment instead. The CLI always passes `None`.
    pub preflight_override: Option<preflight::PreflightEnv>,
}

/// Why a stage failed, for exit-code mapping in the CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// Bad URL or conflicting flags (§5.3.1).
    Validation,
    /// Critical pre-flight failure (§5.3.1).
    Preflight,
    /// Workspace could not be prepared (§5.3.2).
    Workspace,
}

/// How a pipeline run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineOutcome {
    /// Stage 1 succeeded; the run stopped at the first unimplemented
    /// stage. Distinct from both success and failure so a stub can
    /// never be mistaken for a completed port.
    IncompleteAfterStage1 {
        /// Workspace created or reused by Stage 1.
        workspace: PathBuf,
    },
    /// A stage failed and the pipeline stopped there.
    Failed {
        /// Stage that failed.
        stage: Stage,
        /// Failure category (CLI exit codes).
        kind: FailureKind,
        /// Human-readable explanation.
        message: String,
    },
}

/// Runs the pipeline against `state`, updating it in place.
pub async fn run_pipeline(state: &mut PortState, svc: &PipelineServices<'_>) -> PipelineOutcome {
    let progress = svc.progress;
    progress.stage_started(Stage::InputValidation);
    progress.set_iteration(0, state.options.max_iterations);
    progress.set_error_count(0);

    // URL + flag validation (§5.3.1).
    let repo = match validate::parse_repo_url(&state.options.url) {
        Ok(repo) => repo,
        Err(err) => {
            progress.stage_finished(Stage::InputValidation, false);
            return PipelineOutcome::Failed {
                stage: Stage::InputValidation,
                kind: FailureKind::Validation,
                message: err.to_string(),
            };
        }
    };
    if let Err(err) = validate::validate_options(&state.options) {
        progress.stage_finished(Stage::InputValidation, false);
        return PipelineOutcome::Failed {
            stage: Stage::InputValidation,
            kind: FailureKind::Validation,
            message: err.to_string(),
        };
    }
    state.repo_name = repo.name.clone();
    progress.note(&format!(
        "Repository {} ({})",
        repo.name,
        repo.host_kind.as_str()
    ));

    // Environment pre-flight (§5.3.1): critical failures stop the
    // run before anything is created on disk.
    let env = match &svc.preflight_override {
        Some(env) => env.clone(),
        None => {
            preflight::probe_system(svc.config, svc.paths, svc.runner).await
        }
    };
    let report = preflight::evaluate(&env, !state.options.no_qemu);
    for warning in &report.warnings {
        progress.note(&format!("Warning: {warning}"));
    }
    if !report.is_ok() {
        for failure in &report.critical_failures {
            progress.note(&format!("Pre-flight failed: {failure}"));
        }
        progress.note("Run `foundry doctor` for the full diagnosis.");
        progress.stage_finished(Stage::InputValidation, false);
        return PipelineOutcome::Failed {
            stage: Stage::InputValidation,
            kind: FailureKind::Preflight,
            message: format!(
                "pre-flight checks failed: {}. Run `foundry doctor` for the full diagnosis.",
                report.critical_failures.join("; ")
            ),
        };
    }

    // Workspace (§5.3.2).
    let root = workspace::workspaces_root(svc.paths);
    let dir_name = workspace::workspace_dir_name(&repo);
    let workspace = match workspace::prepare_workspace(&root, &dir_name, svc.prompter) {
        Ok(dir) => dir,
        Err(err) => {
            progress.stage_finished(Stage::InputValidation, false);
            return PipelineOutcome::Failed {
                stage: Stage::InputValidation,
                kind: FailureKind::Workspace,
                message: err.to_string(),
            };
        }
    };
    state.workspace = Some(workspace.clone());
    progress.note(&format!("Workspace ready: {}", workspace.display()));
    progress.stage_finished(Stage::InputValidation, true);

    // Stages 2–12 are stubs (§5.4–§5.14). Stop at the first one with
    // a precise message — never silently pretend to continue.
    progress.stage_started(Stage::RepositoryClone);
    let stub = stage_repository_clone(state);
    progress.note(&format!("Stopped: {stub}"));
    progress.stage_finished(Stage::RepositoryClone, false);

    PipelineOutcome::IncompleteAfterStage1 { workspace }
}

// ---------------------------------------------------------------------
// Stage stubs (§5.4–§5.14). Each returns its typed not-implemented
// outcome today; the real signatures (state in, stage out) are the
// shape later phases fill in. The pipeline currently stops at
// Stage 2, so the remaining stubs are for documentation and for the
// runner loop that will call them in order.

/// Stage 2 (§5.4): clone the repository into the workspace and
/// create the `foundry/qnx-port` branch.
pub fn stage_repository_clone(_state: &PortState) -> StageNotYetImplemented {
    StageNotYetImplemented {
        stage: Stage::RepositoryClone,
    }
}

/// Stage 3 (§5.5): detect the build system with confidence scoring.
pub fn stage_build_system_detection(_state: &PortState) -> StageNotYetImplemented {
    StageNotYetImplemented {
        stage: Stage::BuildSystemDetection,
    }
}

/// Stage 4 (§5.6): generate the QNX toolchain configuration.
pub fn stage_toolchain_config(_state: &PortState) -> StageNotYetImplemented {
    StageNotYetImplemented {
        stage: Stage::ToolchainConfig,
    }
}

/// Stage 5 (§5.7): first `qcc` build attempt.
pub fn stage_initial_build(_state: &PortState) -> StageNotYetImplemented {
    StageNotYetImplemented {
        stage: Stage::InitialBuild,
    }
}

/// Stage 6 (§5.8): parse build output into diagnostics.
pub fn stage_error_parsing(_state: &PortState) -> StageNotYetImplemented {
    StageNotYetImplemented {
        stage: Stage::ErrorParsing,
    }
}

/// Stage 7 (§5.9): match diagnostics against the rule database.
pub fn stage_rule_matching(_state: &PortState) -> StageNotYetImplemented {
    StageNotYetImplemented {
        stage: Stage::RuleMatching,
    }
}

/// Stage 8 (§5.10): apply fixes (AST patcher / shim mode).
pub fn stage_fix_application(_state: &PortState) -> StageNotYetImplemented {
    StageNotYetImplemented {
        stage: Stage::FixApplication,
    }
}

/// Stage 9 (§5.11): rebuild, convergence check, loop back to Stage 6.
pub fn stage_rebuild(_state: &PortState) -> StageNotYetImplemented {
    StageNotYetImplemented {
        stage: Stage::Rebuild,
    }
}

/// Stage 10 (§5.12): deploy binaries to the QNX guest.
pub fn stage_qemu_deployment(_state: &PortState) -> StageNotYetImplemented {
    StageNotYetImplemented {
        stage: Stage::QemuDeployment,
    }
}

/// Stage 11 (§5.13): run smoke tests on the guest.
pub fn stage_smoke_test(_state: &PortState) -> StageNotYetImplemented {
    StageNotYetImplemented {
        stage: Stage::SmokeTest,
    }
}

/// Stage 12 (§5.14): porting report, PR description, patch set.
pub fn stage_report_generation(_state: &PortState) -> StageNotYetImplemented {
    StageNotYetImplemented {
        stage: Stage::ReportGeneration,
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Result;

    use super::*;
    use crate::progress::PlainProgress;
    use crate::state::PortOptions;

    /// Runner that fails everything; with `preflight_override` set
    /// the pipeline never calls it, but the trait object must exist.
    struct FailRunner;

    #[async_trait::async_trait]
    impl Runner for FailRunner {
        async fn run(
            &self,
            spec: &foundry_core::proc::CommandSpec,
        ) -> Result<foundry_core::proc::ProcessOutput> {
            anyhow::bail!("no processes in tests: {}", spec.program.display())
        }
    }

    fn healthy_env() -> preflight::PreflightEnv {
        preflight::PreflightEnv {
            qcc_version: Some("qcc 8.0".into()),
            git_version: Some("git 2.44".into()),
            cmake_version: Some("cmake 3.29".into()),
            qemu_running: true,
            disk_warning: None,
        }
    }

    fn services<'a>(
        config: &'a Config,
        paths: &'a Paths,
        runner: &'a dyn Runner,
        progress: &'a dyn ProgressReporter,
        env: Option<preflight::PreflightEnv>,
    ) -> PipelineServices<'a> {
        PipelineServices {
            config,
            paths,
            runner,
            progress,
            prompter: None,
            preflight_override: env,
        }
    }

    #[tokio::test]
    async fn bad_url_fails_validation() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(tmp.path());
        let config = Config::default();
        let progress = PlainProgress::new(false);
        let runner = FailRunner;
        let svc = services(&config, &paths, &runner, &progress, None);
        let mut state = PortState::new(PortOptions::new("http://github.com/a/b"));

        let outcome = run_pipeline(&mut state, &svc).await;
        match outcome {
            PipelineOutcome::Failed { kind, message, .. } => {
                assert_eq!(kind, FailureKind::Validation);
                assert!(message.contains("http"), "{message}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert!(progress.lines().iter().any(|l| l == "✗ Validating Input"));
    }

    #[tokio::test]
    async fn flag_conflict_fails_validation() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(tmp.path());
        let config = Config::default();
        let progress = PlainProgress::new(false);
        let runner = FailRunner;
        let svc = services(&config, &paths, &runner, &progress, None);
        let mut opts = PortOptions::new("https://github.com/gabime/spdlog");
        opts.no_qemu = true;
        opts.smoke_test = true;
        let mut state = PortState::new(opts);

        let outcome = run_pipeline(&mut state, &svc).await;
        assert!(matches!(
            outcome,
            PipelineOutcome::Failed { kind: FailureKind::Validation, .. }
        ));
    }

    #[tokio::test]
    async fn critical_preflight_creates_no_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(tmp.path());
        let config = Config::default();
        let progress = PlainProgress::new(false);
        let runner = FailRunner;
        // Empty env: qcc and git both missing → critical.
        let svc = services(
            &config,
            &paths,
            &runner,
            &progress,
            Some(preflight::PreflightEnv::default()),
        );
        let mut state = PortState::new(PortOptions::new("https://github.com/gabime/spdlog"));

        let outcome = run_pipeline(&mut state, &svc).await;
        match outcome {
            PipelineOutcome::Failed { kind, message, .. } => {
                assert_eq!(kind, FailureKind::Preflight);
                assert!(message.contains("qcc"), "{message}");
                assert!(message.contains("foundry doctor"), "{message}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert!(state.workspace.is_none());
        assert!(!paths.workspaces_dir().exists());
    }

    #[tokio::test]
    async fn healthy_env_completes_stage1_then_stops_at_stub() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(tmp.path());
        let config = Config::default();
        let progress = PlainProgress::new(false);
        let runner = FailRunner;
        let svc = services(&config, &paths, &runner, &progress, Some(healthy_env()));
        let mut state = PortState::new(PortOptions::new("https://github.com/gabime/spdlog"));

        let outcome = run_pipeline(&mut state, &svc).await;
        match &outcome {
            PipelineOutcome::IncompleteAfterStage1 { workspace } => {
                assert!(workspace.is_dir(), "{}", workspace.display());
                assert_eq!(state.workspace.as_deref(), Some(workspace.as_path()));
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert_eq!(state.repo_name, "spdlog");
        let lines = progress.lines();
        assert!(lines.iter().any(|l| l == "✓ Validating Input"), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("not implemented yet")), "{lines:?}");
        assert!(lines.iter().any(|l| l == "✗ Cloning"), "{lines:?}");
    }

    #[test]
    fn stage_numbers_and_order() {
        assert_eq!(Stage::InputValidation.number(), 1);
        assert_eq!(Stage::ReportGeneration.number(), 12);
        assert_eq!(Stage::ALL.len(), 12);
    }

    #[test]
    fn every_later_stage_has_a_stub() {
        let state = PortState::new(PortOptions::new("https://github.com/a/b"));
        let stubs: Vec<Stage> = [
            stage_repository_clone(&state).stage,
            stage_build_system_detection(&state).stage,
            stage_toolchain_config(&state).stage,
            stage_initial_build(&state).stage,
            stage_error_parsing(&state).stage,
            stage_rule_matching(&state).stage,
            stage_fix_application(&state).stage,
            stage_rebuild(&state).stage,
            stage_qemu_deployment(&state).stage,
            stage_smoke_test(&state).stage,
            stage_report_generation(&state).stage,
        ]
        .into_iter()
        .collect();
        assert_eq!(stubs, Stage::ALL[1..].to_vec());
    }
}
