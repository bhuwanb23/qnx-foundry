//! The twelve-stage pipeline runner (§5.2.1).
//!
//! Stages run in spec order; each either succeeds and passes control
//! onward or fails and stops the run with a typed outcome. Stages
//! 6–9 form the auto-fix loop (§5.8–§5.11) with its four exit
//! conditions, tracked by [`crate::convergence`].
//!
//! Status: Stages 1–5 are implemented (validation/pre-flight §5.3,
//! clone §5.4, detection §5.5, toolchain §5.6, initial build §5.7).
//! Stages 6–12 are typed stubs ([`stage_error_parsing`] and friends)
//! that return [`StageNotYetImplemented`]; the runner stops after
//! Stage 5 with [`PipelineOutcome::Stopped`] so an unimplemented
//! stage can never look like a finished port. A successful first
//! build (§5.7.4) will skip stages 6–9 and resume at Stage 10 once
//! it lands.

use std::fmt;
use std::path::{Path, PathBuf};

use foundry_core::compiler::Toolchain;
use foundry_core::config::Config;
use foundry_core::paths::Paths;
use foundry_core::proc::Runner;

use crate::build::{self, BuildError};
use crate::clone;
use crate::detect;
use crate::preflight;
use crate::progress::ProgressReporter;
use crate::state::{IterationRecord, PortState, PrebuildFixStatus};
use crate::toolchain;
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

/// Returned by stage stubs until their phase lands them (§5.8–§5.14).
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
/// world can inject lives here, so tests run the whole flow with
/// fakes and a temporary filesystem.
pub struct PipelineServices<'a> {
    /// Resolved configuration (SDP paths, qcc location, defaults).
    pub config: &'a Config,
    /// Installation paths (workspaces root, QEMU instances).
    pub paths: &'a Paths,
    /// Process runner for `git`/`qcc`/`cmake` probes and builds.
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
    /// Test/embedder seam: use this toolchain instead of locating
    /// `qcc` from config. The CLI always passes `None`.
    pub toolchain_override: Option<Toolchain>,
    /// Test/embedder seam: clone from this source (usually a local
    /// fixture path) instead of the validated URL — Stage 1 rightly
    /// rejects local paths, so tests need the side door. The CLI
    /// always passes `None`.
    pub clone_source_override: Option<String>,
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
    /// Clone or post-clone verification failed (§5.4).
    Clone,
    /// Detection found nothing usable (§5.5). Reserved: detection
    /// currently always produces a primary (Direct fallback).
    Detection,
    /// Toolchain resolution/generation failed (§5.6).
    Toolchain,
    /// The build could not run at all (§5.7).
    Build,
}

/// How a pipeline run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineOutcome {
    /// Everything implemented so far succeeded; the run stopped at
    /// the first unimplemented stage. Distinct from both success
    /// and failure so a stub can never be mistaken for a port.
    Stopped {
        /// Last stage that completed.
        last_completed: Stage,
        /// Workspace created or reused by Stage 1.
        workspace: PathBuf,
        /// Why the run stopped here.
        note: String,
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

    // ---------------- Stage 1: validation & pre-flight (§5.3) ----------------
    progress.stage_started(Stage::InputValidation);
    progress.set_iteration(state.iterations.len() as u32, state.options.max_iterations);
    progress.set_error_count(0);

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

    // ---------------- Stage 2: clone (§5.4) ----------------
    progress.stage_started(Stage::RepositoryClone);
    let source = svc
        .clone_source_override
        .as_deref()
        .unwrap_or(state.options.url.as_str());
    let clone_outcome = match clone::clone_repository(
        &workspace,
        source,
        state.options.full_clone,
        svc.runner,
        progress,
    )
    .await
    {
        Ok(outcome) => outcome,
        Err(err) => {
            progress.stage_finished(Stage::RepositoryClone, false);
            return PipelineOutcome::Failed {
                stage: Stage::RepositoryClone,
                kind: FailureKind::Clone,
                message: err.to_string(),
            };
        }
    };
    state.repo_path = Some(clone_outcome.repo_path.clone());
    state.clone_sha = Some(clone_outcome.sha.clone());
    state.default_branch = Some(clone_outcome.default_branch.clone());
    state.port_branch = Some(clone_outcome.branch.clone());
    progress.note(&format!(
        "Cloned {} at {} (default branch {}, porting branch {})",
        clone_outcome.repo_path.display(),
        &clone_outcome.sha[..8.min(clone_outcome.sha.len())],
        clone_outcome.default_branch,
        clone_outcome.branch
    ));
    progress.stage_finished(Stage::RepositoryClone, true);
    let repo_path = clone_outcome.repo_path.clone();

    // ---------------- Stage 3: detection (§5.5) ----------------
    progress.stage_started(Stage::BuildSystemDetection);
    let detection = detect::detect_build_systems(&repo_path);
    progress.note(&detection.render());
    state.detection = Some(detection.clone());
    progress.stage_finished(Stage::BuildSystemDetection, true);

    // ---------------- Stage 4: toolchain (§5.6) ----------------
    progress.stage_started(Stage::ToolchainConfig);
    let toolchain = match &svc.toolchain_override {
        Some(tc) => tc.clone(),
        None => match Toolchain::from_config(svc.config) {
            Ok(tc) => tc,
            Err(err) => {
                progress.stage_finished(Stage::ToolchainConfig, false);
                return PipelineOutcome::Failed {
                    stage: Stage::ToolchainConfig,
                    kind: FailureKind::Toolchain,
                    message: format!(
                        "could not locate qcc: {err}. Run `foundry doctor` for the full diagnosis."
                    ),
                };
            }
        },
    };
    let tool_outcome = match toolchain::configure_toolchain(
        &repo_path,
        &detection,
        &toolchain,
        svc.config,
        svc.runner,
    )
    .await
    {
        Ok(outcome) => outcome,
        Err(err) => {
            progress.stage_finished(Stage::ToolchainConfig, false);
            let message = format!("{err:#}");
            return PipelineOutcome::Failed {
                stage: Stage::ToolchainConfig,
                kind: FailureKind::Toolchain,
                message,
            };
        }
    };
    state.build_dir = Some(tool_outcome.build_dir.clone());
    state.toolchain_config = tool_outcome.config_file.clone();
    for note in &tool_outcome.environment.notes {
        progress.note(note);
    }
    // §5.6.6: record pre-build fixes; toolchain-carried ones become
    // the iteration-0 record, source edits wait for Stage 8.
    let fixes = toolchain::plan_prebuild_fixes(&detection, state.options.strategy);
    let applied: Vec<String> = fixes
        .iter()
        .filter(|f| f.status == PrebuildFixStatus::AppliedViaToolchain)
        .map(|f| f.description.clone())
        .collect();
    let pending_count = fixes.len() - applied.len();
    if !applied.is_empty() {
        state.iterations.push(IterationRecord {
            number: 0,
            diagnostics: Vec::new(),
            matched_rules: Vec::new(),
            applied_fixes: applied.clone(),
        });
    }
    state.prebuild_fixes = fixes;
    progress.note(&format!(
        "Pre-build fixes: {} applied via toolchain, {} pending Stage 8",
        applied.len(),
        pending_count
    ));
    progress.stage_finished(Stage::ToolchainConfig, true);

    // ---------------- Stage 5: initial build (§5.7) ----------------
    progress.stage_started(Stage::InitialBuild);
    let execution = match build::run_initial_build(
        &repo_path,
        &detection,
        &toolchain,
        &tool_outcome.build_dir,
        &tool_outcome.environment,
        svc.runner,
        progress,
    )
    .await
    {
        Ok(execution) => execution,
        Err(BuildError::ToolNotFound { tool }) => {
            progress.stage_finished(Stage::InitialBuild, false);
            return PipelineOutcome::Failed {
                stage: Stage::InitialBuild,
                kind: FailureKind::Build,
                message: BuildError::ToolNotFound { tool }.to_string(),
            };
        }
        Err(BuildError::Failed(message)) => {
            progress.stage_finished(Stage::InitialBuild, false);
            return PipelineOutcome::Failed {
                stage: Stage::InitialBuild,
                kind: FailureKind::Build,
                message,
            };
        }
    };
    state.first_build_output = Some(execution.output.clone());
    state.first_build = Some(execution.outcome.clone());
    use crate::state::FirstBuildOutcome;
    let (stage_ok, note) = match &execution.outcome {
        FirstBuildOutcome::Success => (
            true,
            "Clean port (§5.7.4): the first build succeeded with no source changes; \
             stages 6–9 will be skipped (§5.8–§5.11) and the run resumes at Stage 10 \
             QEMU deployment (§5.12) once it lands."
                .to_string(),
        ),
        FirstBuildOutcome::CompileErrors { .. } | FirstBuildOutcome::LinkerErrors { .. } => (
            true,
            format!(
                "First build outcome: {}. Stage 6 error analysis (§5.8) is not implemented yet.",
                execution.outcome.as_str()
            ),
        ),
        FirstBuildOutcome::ConfigureFailed { .. } => (
            false,
            "Configure step failed; output captured for Stage 6 (§5.8), \
             which is not implemented yet."
                .to_string(),
        ),
        FirstBuildOutcome::ToolNotFound { .. } | FirstBuildOutcome::OutOfDisk => (
            false,
            format!(
                "First build outcome: {}. Stage 6 error analysis (§5.8) is not implemented yet.",
                execution.outcome.as_str()
            ),
        ),
    };
    progress.note(&note);
    progress.stage_finished(Stage::InitialBuild, stage_ok);

    PipelineOutcome::Stopped {
        last_completed: Stage::InitialBuild,
        workspace,
        note,
    }
}

// ---------------------------------------------------------------------
// Stage stubs (§5.8–§5.14). Each returns its typed not-implemented
// outcome today; the real signatures (state in, stage out) are the
// shape later phases fill in. The pipeline currently stops after
// Stage 5, so these are documentation for the runner loop that will
// call them in order.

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
    use std::sync::Mutex;

    use anyhow::{Result, bail};
    use foundry_core::config::{Arch, Config};
    use foundry_core::git::Git;
    use foundry_core::proc::{CommandSpec, ProcessOutput, Runner, SystemRunner};

    use super::*;
    use crate::progress::PlainProgress;
    use crate::state::{FirstBuildOutcome, PortOptions};

    /// Runner that fails everything; used by the Stage 1 tests,
    /// where the pipeline must stop before running anything real
    /// (preflight/weather overrides short-circuit it).
    struct FailRunner;

    #[async_trait::async_trait]
    impl Runner for FailRunner {
        async fn run(&self, spec: &CommandSpec) -> Result<ProcessOutput> {
            bail!("no processes in tests: {}", spec.program.display())
        }
    }

    /// Records every command, delegates `git` to the real runner
    /// (clone/branch genuinely execute against local fixtures), and
    /// answers build tools with canned output.
    struct RecordedRunner {
        recorded: Mutex<Vec<CommandSpec>>,
        configure_exit: i32,
        build_exit: i32,
        build_output: String,
        fail_tool: Option<String>,
    }

    impl RecordedRunner {
        fn success() -> Self {
            Self {
                recorded: Mutex::new(Vec::new()),
                configure_exit: 0,
                build_exit: 0,
                build_output: String::new(),
                fail_tool: None,
            }
        }

        fn recorded(&self) -> Vec<CommandSpec> {
            self.recorded.lock().unwrap().clone()
        }

        fn find(&self, program: &str, arg_contains: &str) -> Option<CommandSpec> {
            self.recorded().into_iter().find(|s| {
                s.program.file_name().is_some_and(|n| n == program)
                    && s.args.iter().any(|a| a.contains(arg_contains))
            })
        }

        fn program_order(&self, program: &str) -> usize {
            self.recorded()
                .iter()
                .position(|s| s.program.file_name().is_some_and(|n| n == program))
                .unwrap_or(usize::MAX)
        }
    }

    fn canned(exit: i32, stdout: &str) -> ProcessOutput {
        ProcessOutput {
            exit_code: Some(exit),
            stdout: stdout.to_string(),
            stderr: String::new(),
            duration_ms: 1,
            timed_out: false,
        }
    }

    #[async_trait::async_trait]
    impl Runner for RecordedRunner {
        async fn run(&self, spec: &CommandSpec) -> Result<ProcessOutput> {
            self.recorded.lock().unwrap().push(spec.clone());
            let program = spec
                .program
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if let Some(tool) = &self.fail_tool {
                if &program == tool {
                    bail!("{program}: No such file or directory (os error 2)");
                }
            }
            match program.as_str() {
                "git" => SystemRunner.run(spec).await,
                "gcc" => Ok(canned(0, "x86_64-pc-linux-gnu\n")),
                "cmake" => {
                    if spec.args.iter().any(|a| a == "--build") {
                        Ok(canned(self.build_exit, &self.build_output))
                    } else if self.configure_exit == 0 {
                        Ok(canned(0, "-- Configuring done\n"))
                    } else {
                        Ok(canned(
                            self.configure_exit,
                            "CMake Error: a required package was not found\n",
                        ))
                    }
                }
                _ => Ok(canned(0, "")),
            }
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

    fn stage1_services<'a>(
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
            toolchain_override: None,
            clone_source_override: None,
        }
    }

    fn full_services<'a>(
        config: &'a Config,
        paths: &'a Paths,
        runner: &'a dyn Runner,
        progress: &'a dyn ProgressReporter,
        src: &Path,
    ) -> PipelineServices<'a> {
        PipelineServices {
            config,
            paths,
            runner,
            progress,
            prompter: None,
            preflight_override: Some(healthy_env()),
            toolchain_override: Some(Toolchain::new(
                "/opt/qnx/host/usr/bin/qcc",
                Arch::X86_64,
            )),
            clone_source_override: Some(src.display().to_string()),
        }
    }

    /// Builds a committed fixture repository from (path, contents) pairs.
    fn make_source_repo(dir: &Path, files: &[(&str, &str)]) -> PathBuf {
        let git = Git::with_bin("git");
        git.init(dir).unwrap();
        let mut paths = Vec::new();
        for (rel, contents) in files {
            let path = dir.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&path, contents).unwrap();
            paths.push(path);
        }
        git.stage(dir, &paths).unwrap();
        git.commit(dir, "fixture", Some(("Test", "t@example.com")))
            .unwrap();
        dir.to_path_buf()
    }

    /// Runs Stages 1–5 against a fixture repo with a recording runner.
    async fn run_fixture(
        tmp: &Path,
        files: &[(&str, &str)],
        runner: &RecordedRunner,
    ) -> (PortState, PipelineOutcome, PlainProgress, Paths) {
        let src = make_source_repo(&tmp.join("src"), files);
        let paths = Paths::rooted(tmp.join("home"));
        let config = Config::default();
        let progress = PlainProgress::new(false);
        let svc = full_services(&config, &paths, runner, &progress, &src);
        let mut state = PortState::new(PortOptions::new("https://github.com/gabime/spdlog"));
        let outcome = run_pipeline(&mut state, &svc).await;
        (state, outcome, progress, paths)
    }

    // ---------------- Stage 1 failures (unchanged) ----------------

    #[tokio::test]
    async fn bad_url_fails_validation() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::rooted(tmp.path());
        let config = Config::default();
        let progress = PlainProgress::new(false);
        let runner = FailRunner;
        let svc = stage1_services(&config, &paths, &runner, &progress, None);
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
        let svc = stage1_services(&config, &paths, &runner, &progress, None);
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
        let svc = stage1_services(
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

    // ---------------- Stages 2–5 end-to-end scenarios ----------------

    #[tokio::test]
    async fn cmake_happy_path_stops_after_clean_build() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordedRunner::success();
        let (state, outcome, _progress, _paths) = run_fixture(
            tmp.path(),
            &[
                (
                    "CMakeLists.txt",
                    "cmake_minimum_required(VERSION 3.24)\nproject(demo)\nadd_executable(demo main.c)\n",
                ),
                ("main.c", "int main(void){return 0;}\n"),
            ],
            &runner,
        )
        .await;

        match &outcome {
            PipelineOutcome::Stopped {
                last_completed,
                note,
                ..
            } => {
                assert_eq!(*last_completed, Stage::InitialBuild);
                assert!(note.contains("Clean port"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert_eq!(state.first_build, Some(FirstBuildOutcome::Success));
        assert_eq!(state.repo_name, "spdlog");
        assert!(state
            .port_branch
            .as_deref()
            .unwrap()
            .starts_with("qnx-port/"));
        assert_eq!(state.clone_sha.unwrap().len(), 40);
        assert_eq!(state.default_branch.as_deref(), Some("main"));

        let detection = state.detection.as_ref().unwrap();
        assert_eq!(detection.system(), foundry_core::buildsys::BuildSystem::Cmake);
        // 40 (primary) + 15 (project) + 15 (target) + 10 (lonely) = 80.
        assert_eq!(detection.primary.confidence, 80);

        let toolchain_file = state.toolchain_config.expect("toolchain file");
        let contents = std::fs::read_to_string(&toolchain_file).unwrap();
        assert!(contents.contains("CMAKE_SYSTEM_NAME QNX"), "{contents}");
        assert!(contents.contains("CMAKE_THREAD_LIBS_INIT"), "{contents}");
        assert!(contents.contains("-lsocket"), "{contents}");

        let configure = runner
            .find("cmake", "-DCMAKE_TOOLCHAIN_FILE=")
            .expect("cmake configure with toolchain file");
        assert!(configure.args.iter().any(|a| a == "-DCMAKE_BUILD_TYPE=Release"));
        assert!(runner.find("cmake", "--build").is_some());

        let git = Git::with_bin("git");
        assert_eq!(
            git.current_branch(state.repo_path.as_ref().unwrap()).unwrap(),
            state.port_branch.clone().unwrap()
        );
    }

    #[tokio::test]
    async fn cmake_issues_record_fixes_and_classify_compile_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let mut runner = RecordedRunner::success();
        runner.build_exit = 2;
        runner.build_output = "main.c:42:13: error: 'epoll_create1' was not declared in this scope\n\
                               util.c:7:5: error: implicit declaration of function 'foo'\n"
            .into();
        let (state, outcome, _progress, _paths) = run_fixture(
            tmp.path(),
            &[
                (
                    "CMakeLists.txt",
                    "cmake_minimum_required(VERSION 3.14)\nproject(demo)\nfind_package(Threads REQUIRED)\nadd_compile_definitions(__linux__)\nadd_executable(demo main.c)\ntarget_link_libraries(demo -lpthread)\n",
                ),
                ("main.c", "int main(void){return 0;}\n"),
            ],
            &runner,
        )
        .await;

        match &outcome {
            PipelineOutcome::Stopped { note, .. } => {
                assert!(note.contains("compile errors"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert_eq!(
            state.first_build,
            Some(FirstBuildOutcome::CompileErrors { count: 2 })
        );
        assert!(state
            .first_build_output
            .as_ref()
            .unwrap()
            .contains("epoll_create1"));

        let pending: Vec<&str> = state
            .prebuild_fixes
            .iter()
            .filter(|f| f.status == PrebuildFixStatus::PendingStage8)
            .map(|f| f.description.as_str())
            .collect();
        assert!(pending.iter().any(|d| d.contains("3.21")), "{pending:?}");
        assert!(pending.iter().any(|d| d.contains("find_package(Threads")), "{pending:?}");
        assert!(pending.iter().any(|d| d.contains("-lpthread")), "{pending:?}");

        let iteration0 = state
            .iterations
            .iter()
            .find(|i| i.number == 0)
            .expect("iteration-0 record");
        assert!(!iteration0.applied_fixes.is_empty());

        let analysis = state.detection.as_ref().unwrap().cmake_analysis.clone().unwrap();
        assert!(analysis.needs_version_bump);
        assert_eq!(analysis.issues.len(), 3, "{:?}", analysis.issues);
    }

    #[tokio::test]
    async fn meson_fixture_uses_cross_file() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordedRunner::success();
        let (state, outcome, _progress, _paths) = run_fixture(
            tmp.path(),
            &[
                ("meson.build", "project('demo','c')\nsubdir('src')\n"),
                ("src/meson.build", "executable('demo','main.c')\n"),
                ("src/main.c", "int main(void){return 0;}\n"),
            ],
            &runner,
        )
        .await;

        assert!(matches!(outcome, PipelineOutcome::Stopped { .. }), "{outcome:?}");
        assert_eq!(
            state.detection.as_ref().unwrap().system(),
            foundry_core::buildsys::BuildSystem::Meson
        );
        let cross = state.toolchain_config.expect("cross file");
        assert!(cross.ends_with("qnx-cross.ini"));
        let contents = std::fs::read_to_string(&cross).unwrap();
        assert!(contents.contains("['/opt/qnx/host/usr/bin/qcc', '-Vgcc_ntox86_64']"), "{contents}");
        let setup = runner.find("meson", "--cross-file").expect("meson setup");
        assert!(setup.args.iter().any(|a| a == "setup"));
    }

    #[tokio::test]
    async fn autotools_fixture_runs_autoreconf_before_configure() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordedRunner::success();
        let (state, outcome, _progress, _paths) = run_fixture(
            tmp.path(),
            &[
                ("configure.ac", "AC_INIT([demo],[1.0])\nAM_INIT_AUTOMAKE\n"),
                ("Makefile.am", "bin_PROGRAMS = demo\ndemo_SOURCES = main.c\n"),
                ("main.c", "int main(void){return 0;}\n"),
            ],
            &runner,
        )
        .await;

        assert!(matches!(outcome, PipelineOutcome::Stopped { .. }), "{outcome:?}");
        assert_eq!(
            state.detection.as_ref().unwrap().system(),
            foundry_core::buildsys::BuildSystem::Autotools
        );
        // autoreconf (no shipped configure) precedes `sh ./configure`.
        assert!(runner.program_order("autoreconf") < runner.program_order("sh"));
        let configure_spec = runner.find("sh", "--host=").expect("configure run");
        let cc_env = configure_spec
            .env
            .iter()
            .find(|(k, _)| k == "CC")
            .map(|(_, v)| v.clone())
            .expect("CC env injected");
        assert!(cc_env.contains("/opt/qnx/host/usr/bin/qcc"), "{cc_env}");
        assert!(cc_env.contains("-Vgcc_ntox86_64"), "{cc_env}");
        assert!(configure_spec.args.iter().any(|a| a == "--prefix=/usr"));
        assert!(runner.find("make", "-j").is_some());
    }

    #[tokio::test]
    async fn make_fixture_detects_risks_and_injects_cc() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordedRunner::success();
        let (state, outcome, progress, _paths) = run_fixture(
            tmp.path(),
            &[
                (
                    "Makefile",
                    "CC = gcc\nCFLAGS = -O2\nall: demo\ndemo: main.c\n\t$(CC) $(CFLAGS) main.c -o demo\n",
                ),
                ("main.c", "int main(void){return 0;}\n"),
            ],
            &runner,
        )
        .await;

        assert!(matches!(outcome, PipelineOutcome::Stopped { .. }), "{outcome:?}");
        assert_eq!(
            state.detection.as_ref().unwrap().system(),
            foundry_core::buildsys::BuildSystem::Make
        );
        assert!(progress
            .lines()
            .iter()
            .any(|l| l.contains("hardcodes gcc")), "{:?}", progress.lines());
        let make_spec = runner.find("make", "-j").expect("make build");
        let cc_env = make_spec
            .env
            .iter()
            .find(|(k, _)| k == "CC")
            .map(|(_, v)| v.clone())
            .expect("CC injected");
        assert_eq!(cc_env, "/opt/qnx/host/usr/bin/qcc");
        assert!(state
            .prebuild_fixes
            .iter()
            .any(|f| f.description.contains("hardcodes gcc")));
    }

    #[tokio::test]
    async fn configure_failure_skips_build() {
        let tmp = tempfile::tempdir().unwrap();
        let mut runner = RecordedRunner::success();
        runner.configure_exit = 1;
        let (state, outcome, _progress, _paths) = run_fixture(
            tmp.path(),
            &[
                ("CMakeLists.txt", "project(demo)\nadd_executable(demo main.c)\n"),
                ("main.c", "int main(void){return 0;}\n"),
            ],
            &runner,
        )
        .await;

        match &outcome {
            PipelineOutcome::Stopped { note, .. } => {
                assert!(note.contains("Configure step failed"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert!(matches!(
            state.first_build,
            Some(FirstBuildOutcome::ConfigureFailed { .. })
        ));
        assert!(runner.find("cmake", "--build").is_none(), "build must not run");
    }

    #[tokio::test]
    async fn tool_not_found_fails_initial_build_stage() {
        let tmp = tempfile::tempdir().unwrap();
        let mut runner = RecordedRunner::success();
        runner.fail_tool = Some("cmake".into());
        let (_state, outcome, _progress, _paths) = run_fixture(
            tmp.path(),
            &[
                ("CMakeLists.txt", "project(demo)\nadd_executable(demo main.c)\n"),
                ("main.c", "int main(void){return 0;}\n"),
            ],
            &runner,
        )
        .await;

        match outcome {
            PipelineOutcome::Failed {
                stage,
                kind,
                message,
            } => {
                assert_eq!(stage, Stage::InitialBuild);
                assert_eq!(kind, FailureKind::Build);
                assert!(message.contains("cmake"), "{message}");
                assert!(message.contains("foundry doctor"), "{message}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[test]
    fn stage_numbers_and_order() {
        assert_eq!(Stage::InputValidation.number(), 1);
        assert_eq!(Stage::ReportGeneration.number(), 12);
        assert_eq!(Stage::ALL.len(), 12);
    }

    #[test]
    fn remaining_stages_have_stubs() {
        let state = PortState::new(PortOptions::new("https://github.com/a/b"));
        let stubs: Vec<Stage> = [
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
        assert_eq!(stubs, Stage::ALL[5..].to_vec());
    }
}
