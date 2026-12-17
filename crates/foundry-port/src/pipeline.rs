//! The twelve-stage pipeline runner (§5.2.1).
//!
//! Stages run in spec order; each either succeeds and passes control
//! onward or fails and stops the run with a typed outcome. Stages
//! 6–9 form the auto-fix loop (§5.8–§5.11) with its four exit
//! conditions, tracked by [`crate::convergence`].
//!
//! Status: Stages 1–10 are implemented (validation/pre-flight §5.3,
//! clone §5.4, detection §5.5, toolchain §5.6, initial build §5.7,
//! diagnostic parsing §5.8, rule matching §5.9, fix application
//! §5.10, the rebuild/convergence loop §5.11, QEMU deployment
//! §5.12). Stages 11–12 remain typed stubs; the runner stops after
//! Stage 10 with [`PipelineOutcome::Stopped`] so an unimplemented
//! stage can never look like a finished port. A successful first
//! build (§5.7.4) skips stages 6–9 and resumes at Stage 10.

use std::fmt;
use std::path::{Path, PathBuf};

use foundry_core::compiler::Toolchain;
use foundry_core::config::Config;
use foundry_core::git::Git;
use foundry_core::paths::Paths;
use foundry_core::proc::Runner;
use foundry_core::qemu::{InstanceStatus, InstanceStore};

use crate::build::{self, BuildError, BuildExecution};
use crate::clone;
use crate::detect::{self, DetectionReport};
use crate::patch::FixEngine;
use crate::preflight;
use crate::toolchain::BuildEnvironment;
use crate::progress::ProgressReporter;
use crate::state::{FirstBuildOutcome, IterationRecord, LoopExit, PortState, PrebuildFixStatus};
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
    /// Stage 10 transport seam (§5.12). `None` deploys for real via
    /// `SshDeployer`; tests inject a recording fake.
    pub deployer: Option<&'a dyn crate::deploy::Deployer>,
    /// Stage 11 smoke seam (§5.13). `None` smoke-tests for real via
    /// `SshSmokeRunner` on the deployed instance; tests inject a
    /// scripted fake.
    pub smoke_runner: Option<&'a dyn crate::smoke::SmokeRunner>,
    /// Dashboard state dir for the §10.6/§10.7 job/build
    /// producers (`<dir>/jobs`, `<dir>/builds`). `None` resolves
    /// to the shared `foundry_state_dir()`; tests point it at a
    /// temp dir. The CLI always passes `None`.
    pub dashboard_state_dir: Option<PathBuf>,
    /// User `--build-system` override (spec 16.4.1): forces the
    /// primary build system instead of the detected one. The CLI
    /// sets it from the flag; tests usually pass `None`.
    pub build_system_override: Option<foundry_core::buildsys::BuildSystem>,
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
    /// QEMU deployment failed (§5.12).
    Deploy,
}

/// How a pipeline run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineOutcome {
    /// The port completed FULLY PORTED (§5.18): clean build, loop
    /// success, smoke passed or legitimately skipped, and the
    /// Stage 12 report set written. CLI exit 0.
    Completed {
        /// Workspace the port ran in.
        workspace: PathBuf,
        /// Report directory (`<workspace>/report`); `None` when
        /// `--no-report` suppressed generation.
        report_dir: Option<PathBuf>,
        /// Final verdict (always `FullyPorted` here).
        verdict: crate::state::Verdict,
        /// Human-readable summary.
        note: String,
    },
    /// The run stopped part-way (partial port, deployment or smoke
    /// unavailable/skipped, report generated). CLI exit 3.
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
///
/// Wraps the inner runner with the Phase 10 dashboard producers
/// (§10.6/§10.7): a job-state file is emitted at run start, kept
/// current at stage changes and per iteration, and finalized
/// (`COMPLETE`/`FAILED`) from the outcome. All writes are
/// best-effort — they never fail the run.
pub async fn run_pipeline(state: &mut PortState, svc: &PipelineServices<'_>) -> PipelineOutcome {
    let progress = svc.progress;
    let base = dashboard_state_dir(svc);
    let repo_name = validate::parse_repo_url(&state.options.url)
        .or_else(|_| validate::repo_ref_for_local_path(&state.options.url))
        .map(|repo| repo.name)
        .unwrap_or_else(|_| "unknown".to_string());
    let mut job = crate::jobstate::JobStateWriter::new(
        base.join("jobs"),
        &state.options.url,
        &repo_name,
        state.options.max_iterations,
    );
    job_emit(&mut job, progress);
    let outcome = run_pipeline_inner(state, svc, &mut job).await;
    let status = if matches!(outcome, PipelineOutcome::Completed { .. }) {
        "COMPLETE"
    } else {
        "FAILED"
    };
    let smoke = state
        .smoke
        .as_ref()
        .and_then(|s| crate::jobstate::smoke_verdict_str(&s.verdict));
    job.finish(status, smoke);
    job_emit(&mut job, progress);
    outcome
}

/// Shared dashboard state dir (`<state>/jobs`, `<state>/builds`).
fn dashboard_state_dir(svc: &PipelineServices<'_>) -> PathBuf {
    svc.dashboard_state_dir
        .clone()
        .unwrap_or_else(foundry_core::qemu::foundry_state_dir)
}

/// Best-effort job-state emission: write failures warn only.
fn job_emit(job: &mut crate::jobstate::JobStateWriter, progress: &dyn ProgressReporter) {
    if let Err(err) = job.write() {
        progress.note(&format!("dashboard job state not written: {err}"));
    }
}

async fn run_pipeline_inner(
    state: &mut PortState,
    svc: &PipelineServices<'_>,
    job: &mut crate::jobstate::JobStateWriter,
) -> PipelineOutcome {
    let progress = svc.progress;
    let builds_dir = dashboard_state_dir(svc).join("builds");

    // ---------------- Stage 1: validation & pre-flight (§5.3) ----------------
    progress.stage_started(Stage::InputValidation);
    job.set_stage(Stage::InputValidation);
    job_emit(job, progress);
    progress.set_iteration(state.iterations.len() as u32, state.options.max_iterations);
    progress.set_error_count(0);

    let repo = match validate::parse_repo_url(&state.options.url) {
        Ok(repo) => repo,
        Err(err) => {
            // Spec 16.4.4 `--local`: an existing directory path is
            // accepted as the source (clone is then a local copy);
            // identity derives from the directory name.
            match validate::repo_ref_for_local_path(&state.options.url) {
                Ok(repo) => repo,
                Err(_) => {
                    progress.stage_finished(Stage::InputValidation, false);
                    return PipelineOutcome::Failed {
                        stage: Stage::InputValidation,
                        kind: FailureKind::Validation,
                        message: err.to_string(),
                    };
                }
            }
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
    job.set_stage(Stage::RepositoryClone);
    job_emit(job, progress);
    let source = svc
        .clone_source_override
        .as_deref()
        .unwrap_or(state.options.url.as_str());
    let clone_outcome = match clone::clone_repository(
        &workspace,
        source,
        state.options.full_clone,
        state.options.submodules,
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
    job.set_stage(Stage::BuildSystemDetection);
    job_emit(job, progress);
    let mut detection = detect::detect_build_systems(&repo_path);
    if let Some(forced) = svc.build_system_override {
        progress.note(&format!(
            "Build system overridden to {} via --build-system (detected: {})",
            forced.as_str(),
            detection.system().as_str()
        ));
        detection = detection.with_system_override(&repo_path, forced);
    }
    progress.note(&detection.render());
    // §5.17.3: existing QNX support is good news, not a problem —
    // record it so the report can say so and the matcher avoids
    // duplicate branches.
    state.existing_qnx_support = !detection.existing_qnx_files.is_empty();
    if state.existing_qnx_support {
        progress.note(&format!(
            "Existing QNX support detected in: {}",
            detection.existing_qnx_files.join(", ")
        ));
    }
    if detection.header_only {
        progress.note(&format!(
            "Header-only project detected (§5.17.1); main header: {}",
            detection.main_header.as_deref().unwrap_or("(all public headers)")
        ));
    }
    state.detection = Some(detection.clone());
    progress.stage_finished(Stage::BuildSystemDetection, true);

    // ---------------- Stage 4: toolchain (§5.6) ----------------
    progress.stage_started(Stage::ToolchainConfig);
    job.set_stage(Stage::ToolchainConfig);
    job_emit(job, progress);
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
            reverted_fixes: Vec::new(),
            files_modified: Vec::new(),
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
    job.set_stage(Stage::InitialBuild);
    job_emit(job, progress);
    let build_run = crate::jobstate::build_begin(&builds_dir, &state.repo_name);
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
            let _ = crate::jobstate::build_finish(&build_run, &builds_dir, &state.repo_name, false, &[]);
            progress.stage_finished(Stage::InitialBuild, false);
            return PipelineOutcome::Failed {
                stage: Stage::InitialBuild,
                kind: FailureKind::Build,
                message: BuildError::ToolNotFound { tool }.to_string(),
            };
        }
        Err(BuildError::Failed(message)) => {
            let _ = crate::jobstate::build_finish(&build_run, &builds_dir, &state.repo_name, false, &[]);
            progress.stage_finished(Stage::InitialBuild, false);
            return PipelineOutcome::Failed {
                stage: Stage::InitialBuild,
                kind: FailureKind::Build,
                message,
            };
        }
    };
    let _ = crate::jobstate::build_finish(
        &build_run,
        &builds_dir,
        &state.repo_name,
        matches!(execution.outcome, FirstBuildOutcome::Success),
        &crate::diagnostics::parse_diagnostics(&execution.output, &repo_path),
    );
    state.first_build_output = Some(execution.output.clone());
    state.first_build = Some(execution.outcome.clone());
    progress.note(&format!(
        "Initial build: {}",
        execution.outcome.as_str()
    ));
    progress.stage_finished(
        Stage::InitialBuild,
        matches!(execution.outcome, FirstBuildOutcome::Success),
    );

    // §5.7.4: a clean first build skips the auto-fix loop entirely.
    if execution.outcome == FirstBuildOutcome::Success {
        state.loop_exit = Some(LoopExit::Success);
        return finish_after_loop(state, svc, workspace, &tool_outcome.build_dir, job).await;
    }

    // ---------------- Stages 6–9: auto-fix loop (§5.11) ----------------
    let engine = crate::patch::PureRustFixEngine::new();
    // §5.16.2: one match cache across iterations (per-diagnostic
    // winners are file-content-addressed; ordering is recomputed).
    let mut match_cache = crate::rules::MatchCache::default();
    let mut rebuild_env = tool_outcome.environment.clone();
    let mut current_output = execution.output.clone();
    let mut consecutive_regressions: u32 = 0;
    let mut loop_exit: Option<LoopExit> = None;
    let max_iterations = state.options.max_iterations.max(1);

    'iterations: for iteration in 1..=max_iterations {
        // ---- Stage 6: parse + prioritize (§5.8) ----
        let parsed = crate::diagnostics::parse_diagnostics(&current_output, &repo_path);
        let ordered = crate::diagnostics::priority_order(&parsed);
        let prev_set = crate::diagnostics::fingerprint_set(&parsed);
        let error_count = ordered
            .iter()
            .filter(|d| d.severity.is_error())
            .count() as u32;
        progress.stage_started(Stage::ErrorParsing);
        job.set_stage(Stage::ErrorParsing);
        job_emit(job, progress);
        progress.note(&format!(
            "Iteration {iteration}: {error_count} error(s) parsed"
        ));
        progress.stage_finished(Stage::ErrorParsing, true);

        // ---- Stage 7: rule matching (§5.9) ----
        progress.stage_started(Stage::RuleMatching);
        job.set_stage(Stage::RuleMatching);
        job_emit(job, progress);
        let plan = crate::rules::match_diagnostics_cached(
            &ordered,
            &repo_path,
            state.options.strategy,
            &mut match_cache,
        );
        state.unresolved = plan.unresolved.clone();
        state.conflicts_dropped = plan.conflicts_dropped.clone();
        for gid in &plan.suppressed_by_guard {
            if let Some(d) = ordered.iter().find(|d| d.id == *gid) {
                let entry = crate::state::GuardSuppression {
                    diagnostic_id: d.id,
                    file: d.file.clone(),
                    line: d.line,
                };
                if !state.suppressed_by_guard.contains(&entry) {
                    state.suppressed_by_guard.push(entry);
                }
            }
        }
        if plan.items.is_empty() {
            progress.stage_finished(Stage::RuleMatching, false);
            loop_exit = Some(LoopExit::NoMatchingRules);
            break;
        }
        progress.stage_finished(Stage::RuleMatching, true);

        // ---- Stage 8: fix application (§5.10) ----
        progress.stage_started(Stage::FixApplication);
        job.set_stage(Stage::FixApplication);
        job_emit(job, progress);
        let ctx = crate::patch::ApplyContext {
            strategy: state.options.strategy,
            toolchain_config: state.toolchain_config.clone(),
            detection: detection.clone(),
        };
        let report = engine.apply(&repo_path, &plan, &ctx);
        // (rule_id, file) pairs actually written — correlates plan
        // items with applied fixes for §5.15.2 outcome recording.
        let applied_keys: Vec<(u32, String)> = report
            .applied
            .iter()
            .map(|a| (a.rule_id, a.file.clone()))
            .collect();
        for flag in &report.link_flags {
            merge_ldflag(&mut rebuild_env, flag);
        }
        let touches_build_system = report.modified_files.iter().any(|f| {
            f.file_name().is_some_and(|n| n == "CMakeLists.txt")
                || state
                    .toolchain_config
                    .as_ref()
                    .is_some_and(|tc| tc == f)
        });
        if touches_build_system {
            // §5.11.1: stale cache would shadow the edited files.
            let _ = std::fs::remove_file(tool_outcome.build_dir.join("CMakeCache.txt"));
        }
        let mut matched_rules: Vec<u32> = Vec::new();
        for item in &plan.items {
            if !matched_rules.contains(&item.rule_id) {
                matched_rules.push(item.rule_id);
            }
        }
        let record_idx = state.iterations.len();
        state.iterations.push(IterationRecord {
            number: iteration,
            diagnostics: ordered.clone(),
            matched_rules: matched_rules.clone(),
            applied_fixes: report
                .applied
                .iter()
                .map(|a| a.description.clone())
                .collect(),
            reverted_fixes: Vec::new(),
            files_modified: report
                .modified_files
                .iter()
                .map(|f| match f.strip_prefix(&repo_path) {
                    Ok(rel) => rel.display().to_string().replace('\\', "/"),
                    Err(_) => f.display().to_string().replace('\\', "/"),
                })
                .collect(),
        });
        job.apply_iteration(
            iteration,
            error_count,
            crate::jobstate::distinct_files_patched(&state.iterations),
            &matched_rules,
            ordered.first().map(|d| d.message.as_str()).unwrap_or(""),
            &current_output,
        );
        job_emit(job, progress);
        progress.stage_finished(Stage::FixApplication, !report.applied.is_empty());

        // ---- Stage 9: rebuild + convergence (§5.11) ----
        progress.stage_started(Stage::Rebuild);
        job.set_stage(Stage::Rebuild);
        job_emit(job, progress);
        let exec2 = match rebuild_build(
            &repo_path,
            &detection,
            &toolchain,
            &tool_outcome.build_dir,
            &rebuild_env,
            svc,
            &builds_dir,
            &state.repo_name,
        )
        .await
        {
            Ok(exec) => exec,
            Err(outcome) => return outcome,
        };
        let new_diags = crate::diagnostics::parse_diagnostics(&exec2.output, &repo_path);
        let new_set = crate::diagnostics::fingerprint_set(&new_diags);
        use crate::convergence::Convergence;
        match crate::convergence::compare(&prev_set, &new_set) {
            Convergence::Success => {
                commit_iteration(
                    svc,
                    &repo_path,
                    iteration,
                    error_count,
                    0,
                    &state.iterations[record_idx],
                    &report,
                );
                progress.stage_finished(Stage::Rebuild, true);
                state.rule_outcomes.extend(rule_outcomes_for(
                    iteration,
                    &plan.items,
                    &applied_keys,
                    &new_set,
                    &[],
                ));
                job.set_current_errors(0);
                job_emit(job, progress);
                loop_exit = Some(LoopExit::Success);
                break;
            }
            Convergence::Stall => {
                progress.stage_finished(Stage::Rebuild, false);
                state.rule_outcomes.extend(rule_outcomes_for(
                    iteration,
                    &plan.items,
                    &applied_keys,
                    &new_set,
                    &[],
                ));
                loop_exit = Some(LoopExit::Stall);
                break;
            }
            Convergence::Progress => {
                consecutive_regressions = 0;
                let new_count = new_diags
                    .iter()
                    .filter(|d| d.severity.is_error())
                    .count() as u32;
                commit_iteration(
                    svc,
                    &repo_path,
                    iteration,
                    error_count,
                    new_count,
                    &state.iterations[record_idx],
                    &report,
                );
                progress.stage_finished(Stage::Rebuild, true);
                state.rule_outcomes.extend(rule_outcomes_for(
                    iteration,
                    &plan.items,
                    &applied_keys,
                    &new_set,
                    &[],
                ));
                job.set_current_errors(new_count);
                job_emit(job, progress);
                current_output = exec2.output;
                if iteration >= max_iterations {
                    loop_exit = Some(LoopExit::MaxIterations);
                    break;
                }
                continue 'iterations;
            }
            Convergence::Regression => {
                let fixed = prev_set.difference(&new_set).count() as u32;
                let added_ids: std::collections::HashSet<u64> =
                    new_set.difference(&prev_set).copied().collect();
                let added = added_ids.len() as u32;
                let mut latest_output = exec2.output.clone();
                let mut reverted_progress = false;
                // §5.15.2 outcome inputs for this arm: the final
                // post-rebuild fingerprint set (set3 when the
                // revert-rebuild ran) and any reverted files.
                let mut final_present = new_set.clone();
                let mut reverted_files: Vec<String> = Vec::new();
                if added > 2 * fixed {
                    // §5.11.3: the fixes made things much worse — revert
                    // this iteration's edits in files carrying new errors.
                    let added_files: std::collections::HashSet<String> = new_diags
                        .iter()
                        .filter(|d| added_ids.contains(&d.id))
                        .map(|d| d.file.clone())
                        .collect();
                    if let Ok(git) = Git::discover() {
                        for file in &report.modified_files {
                            let Ok(rel) = file.strip_prefix(&repo_path) else {
                                continue;
                            };
                            let rel_display =
                                rel.display().to_string().replace('\\', "/");
                            if added_files.contains(&rel_display)
                                && git.restore_file(&repo_path, rel).is_ok()
                            {
                                reverted_files.push(rel_display);
                            }
                        }
                    }
                    if !reverted_files.is_empty() {
                        let descriptions: Vec<String> = reverted_files
                            .iter()
                            .map(|f| format!("reverted fixes in {f}"))
                            .collect();
                        state.iterations[record_idx].reverted_fixes = descriptions;
                        state.regressions.push(format!(
                            "iteration {iteration}: {added} new error(s) after fixes \
                             (only {fixed} fixed); reverted edits in {}",
                            reverted_files.join(", ")
                        ));
                        progress.note(&format!(
                            "Regression on iteration {iteration}; reverted {}",
                            reverted_files.join(", ")
                        ));
                        // Rebuild once more and re-evaluate (§5.11.3).
                        let exec3 = match rebuild_build(
                            &repo_path,
                            &detection,
                            &toolchain,
                            &tool_outcome.build_dir,
                            &rebuild_env,
                            svc,
                            &builds_dir,
                            &state.repo_name,
                        )
                        .await
                        {
                            Ok(exec) => exec,
                            Err(outcome) => return outcome,
                        };
                        latest_output = exec3.output.clone();
                        let diags3 =
                            crate::diagnostics::parse_diagnostics(&latest_output, &repo_path);
                        let set3 = crate::diagnostics::fingerprint_set(&diags3);
                        final_present = set3.clone();
                        match crate::convergence::compare(&prev_set, &set3) {
                            Convergence::Success => {
                                progress.stage_finished(Stage::Rebuild, true);
                                state.rule_outcomes.extend(rule_outcomes_for(
                                    iteration,
                                    &plan.items,
                                    &applied_keys,
                                    &set3,
                                    &reverted_files,
                                ));
                                loop_exit = Some(LoopExit::Success);
                                break 'iterations;
                            }
                            Convergence::Stall => {
                                progress.stage_finished(Stage::Rebuild, false);
                                state.rule_outcomes.extend(rule_outcomes_for(
                                    iteration,
                                    &plan.items,
                                    &applied_keys,
                                    &set3,
                                    &reverted_files,
                                ));
                                loop_exit = Some(LoopExit::Stall);
                                break 'iterations;
                            }
                            Convergence::Progress => {
                                consecutive_regressions = 0;
                                reverted_progress = true;
                            }
                            Convergence::Regression => {}
                        }
                    }
                }
                if reverted_progress {
                    progress.stage_finished(Stage::Rebuild, true);
                    state.rule_outcomes.extend(rule_outcomes_for(
                        iteration,
                        &plan.items,
                        &applied_keys,
                        &final_present,
                        &reverted_files,
                    ));
                    current_output = latest_output;
                    if iteration >= max_iterations {
                        loop_exit = Some(LoopExit::MaxIterations);
                        break;
                    }
                    continue 'iterations;
                }
                // Worse-but-tolerable (or un-revertable) regression:
                // continue one iteration for the temporary-visibility
                // case, counting toward the spiral (§5.11.3).
                consecutive_regressions += 1;
                progress.stage_finished(Stage::Rebuild, false);
                state.rule_outcomes.extend(rule_outcomes_for(
                    iteration,
                    &plan.items,
                    &applied_keys,
                    &final_present,
                    &reverted_files,
                ));
                if consecutive_regressions >= 2 {
                    loop_exit = Some(LoopExit::RegressionSpiral);
                    break;
                }
                current_output = latest_output;
                continue 'iterations;
            }
        }
    }

    let exit = loop_exit.unwrap_or(LoopExit::MaxIterations);
    state.loop_exit = Some(exit);
    if exit != LoopExit::Success {
        if exit != LoopExit::NoMatchingRules {
            let latest =
                crate::diagnostics::parse_diagnostics(&current_output, &repo_path);
            state.unresolved = latest
                .into_iter()
                .filter(|d| d.severity.is_error())
                .collect::<Vec<_>>();
        }
        // Partial port: still run the Stage 12 tail (stats merge +
        // report) so the user gets the full §5.14 artifact set;
        // the verdict computes to PartiallyPorted → Stopped.
        let note = partial_note(exit, state);
        return finish_tail(state, svc, workspace, Stage::Rebuild, None, note, job).await;
    }
    finish_after_loop(state, svc, workspace, &tool_outcome.build_dir, job).await
}

/// Adds one flag to the `LDFLAGS` entry of a rebuild environment
/// (link flags discovered by the patcher, §5.10.6).
fn merge_ldflag(env: &mut BuildEnvironment, flag: &str) {
    match env.env.iter_mut().find(|(key, _)| key == "LDFLAGS") {
        Some((_, value)) => {
            if !value.split_whitespace().any(|token| token == flag) {
                *value = format!("{value} {flag}");
            }
        }
        None => env.env.push(("LDFLAGS".to_string(), flag.to_string())),
    }
}

/// Re-runs the build for Stage 9, mapping tool failures to a
/// `Failed` outcome at the Rebuild stage.
#[allow(clippy::too_many_arguments)] // mirrors run_initial_build + producer params
async fn rebuild_build(
    repo_path: &Path,
    detection: &DetectionReport,
    toolchain: &Toolchain,
    build_dir: &Path,
    env: &BuildEnvironment,
    svc: &PipelineServices<'_>,
    builds_dir: &Path,
    repo_name: &str,
) -> Result<BuildExecution, PipelineOutcome> {
    // §10.7 build-result producer: provisional IN_PROGRESS
    // record at start, final verdict at completion (best-effort).
    let run = crate::jobstate::build_begin(builds_dir, repo_name);
    let result = build::run_initial_build(
        repo_path,
        detection,
        toolchain,
        build_dir,
        env,
        svc.runner,
        svc.progress,
    )
    .await;
    match &result {
        Ok(exec) => {
            let diags = crate::diagnostics::parse_diagnostics(&exec.output, repo_path);
            let _ = crate::jobstate::build_finish(
                &run,
                builds_dir,
                repo_name,
                matches!(exec.outcome, FirstBuildOutcome::Success),
                &diags,
            );
        }
        Err(_) => {
            let _ = crate::jobstate::build_finish(&run, builds_dir, repo_name, false, &[]);
        }
    }
    result.map_err(|err| PipelineOutcome::Failed {
        stage: Stage::Rebuild,
        kind: FailureKind::Build,
        message: err.to_string(),
    })
}

/// Commits one successful iteration on the port branch (§5.11.4).
/// Failures are notes, never fatal: the loop continues either way.
fn commit_iteration(
    svc: &PipelineServices<'_>,
    repo_path: &Path,
    iteration: u32,
    from: u32,
    to: u32,
    record: &IterationRecord,
    report: &crate::patch::ApplyReport,
) {
    let progress = svc.progress;
    let git = match Git::discover() {
        Ok(git) => git,
        Err(err) => {
            progress.note(&format!("iteration commit skipped: {err:#}"));
            return;
        }
    };
    if let Err(err) = git.stage(repo_path, &report.modified_files) {
        progress.note(&format!("iteration commit skipped: {err:#}"));
        return;
    }
    let mut message = format!(
        "fix(qnx): port iteration {iteration} — applied {} fixes, \
         reduced errors from {from} to {to}",
        record.applied_fixes.len()
    );
    if !record.applied_fixes.is_empty() {
        message.push_str("\n\n");
        for fix in &record.applied_fixes {
            message.push_str(&format!("- {fix}\n"));
        }
    }
    let author = match (&svc.config.git.author_name, &svc.config.git.author_email) {
        (Some(name), Some(email)) => Some((name.as_str(), email.as_str())),
        _ => None,
    };
    match git.commit(repo_path, &message, author) {
        Ok(sha) => progress.note(&format!("iteration {iteration} committed: {sha}")),
        Err(err) => progress.note(&format!("iteration commit skipped: {err:#}")),
    }
}

/// Computes this iteration's per-rule effectiveness outcomes
/// (§5.15.2) from the applied plan items and the post-rebuild
/// diagnostic fingerprint set: all addressed diagnostics gone →
/// `Fixed`; any still present → `Persisted`; edits reverted by
/// the §5.11.3 handler → `Regressed`. Only rules with at least
/// one actually-applied fix get an outcome.
fn rule_outcomes_for(
    iteration: u32,
    items: &[crate::rules::FixPlanItem],
    applied: &[(u32, String)],
    present: &std::collections::HashSet<u64>,
    reverted_files: &[String],
) -> Vec<crate::state::RuleOutcome> {
    use crate::state::{RuleEffect, RuleOutcome};
    let mut by_rule: Vec<(u32, Vec<&crate::rules::FixPlanItem>)> = Vec::new();
    for item in items {
        if !applied
            .iter()
            .any(|(r, f)| *r == item.rule_id && f == &item.file)
        {
            continue;
        }
        match by_rule.iter_mut().find(|(r, _)| *r == item.rule_id) {
            Some((_, group)) => group.push(item),
            None => by_rule.push((item.rule_id, vec![item])),
        }
    }
    by_rule
        .into_iter()
        .map(|(rule_id, group)| {
            let effect = if group
                .iter()
                .any(|i| reverted_files.iter().any(|f| f == &i.file))
            {
                RuleEffect::Regressed
            } else if group.iter().all(|i| !present.contains(&i.diagnostic_id)) {
                RuleEffect::Fixed
            } else {
                RuleEffect::Persisted
            };
            RuleOutcome {
                rule_id,
                iteration,
                effect,
            }
        })
        .collect()
}

/// The note for a partial port (loop exited without success).
fn partial_note(exit: LoopExit, state: &PortState) -> String {
    let mut note = format!(
        "Auto-fix loop exited: {} ({} iteration(s) recorded); \
         {} unresolved error(s).",
        exit.as_str(),
        state.iterations.len().saturating_sub(1),
        state.unresolved.len()
    );
    match exit {
        LoopExit::NoMatchingRules => note.push_str(
            " No automatic fix is available for the remaining errors; \
             manual intervention is required.",
        ),
        LoopExit::RegressionSpiral => note.push_str(&format!(
            " Recommendation: retry with the other --fix-strategy \
             (current: {}).",
            state.options.strategy
        )),
        _ => {}
    }
    note
}

/// Stage 10 gating (§5.12.1): deploy only on loop success, only
/// with a running instance and produced artifacts.
async fn finish_after_loop(
    state: &mut PortState,
    svc: &PipelineServices<'_>,
    workspace: PathBuf,
    build_dir: &Path,
    job: &mut crate::jobstate::JobStateWriter,
) -> PipelineOutcome {
    let progress = svc.progress;
    if state.options.no_qemu {
        return finish_tail(
            state,
            svc,
            workspace,
            Stage::Rebuild,
            None,
            "Build clean; QEMU deployment skipped (--no-qemu).".to_string(),
            job,
        )
        .await;
    }
    let instance = InstanceStore::new(svc.paths.instances_dir())
        .list()
        .ok()
        .and_then(|list| {
            list.into_iter()
                .find(|instance| instance.status == InstanceStatus::Ready)
        });
    let Some(instance) = instance else {
        return finish_tail(
            state,
            svc,
            workspace,
            Stage::Rebuild,
            None,
            "Build clean, but no QEMU instance is running; deployment \
             skipped. Start one with `foundry qemu` and re-run to deploy."
                .to_string(),
            job,
        )
        .await;
    };
    progress.stage_started(Stage::QemuDeployment);
    job.set_stage(Stage::QemuDeployment);
    job_emit(job, progress);
    let outcome = match svc.deployer {
        Some(deployer) => {
            crate::deploy::deploy_artifacts(
                build_dir,
                state.options.arch,
                &instance,
                deployer,
                &state.repo_name,
            )
            .await
        }
        None => {
            let ssh_deployer = crate::deploy::SshDeployer::new(svc.config.clone());
            crate::deploy::deploy_artifacts(
                build_dir,
                state.options.arch,
                &instance,
                &ssh_deployer,
                &state.repo_name,
            )
            .await
        }
    };
    match outcome {
        Err(err) => {
            progress.stage_finished(Stage::QemuDeployment, false);
            PipelineOutcome::Failed {
                stage: Stage::QemuDeployment,
                kind: FailureKind::Deploy,
                message: err.to_string(),
            }
        }
        Ok(crate::deploy::DeploymentOutcome::NoBinary) => {
            progress.stage_finished(Stage::QemuDeployment, true);
            finish_tail(
                state,
                svc,
                workspace,
                Stage::QemuDeployment,
                Some(instance.ssh_port),
                "Build succeeded but no binary was produced \
                 (header-only library?); deployment skipped."
                    .to_string(),
                job,
            )
            .await
        }
        Ok(crate::deploy::DeploymentOutcome::Deployed(report)) => {
            progress.stage_finished(Stage::QemuDeployment, true);
            let note = format!(
                "Deployed {} artifact(s) to instance '{}' at {}.",
                report.artifacts.len(),
                report.instance,
                report.remote_dir
            );
            state.deployment = Some(report);
            finish_tail(
                state,
                svc,
                workspace,
                Stage::QemuDeployment,
                Some(instance.ssh_port),
                note,
                job,
            )
            .await
        }
    }
}

/// Stages 11–12 tail (§5.13–§5.14): smoke gate → §5.15 rule-stats
/// merge → report generation → Completed/Stopped outcome. Reached
/// from both the loop-success path (`finish_after_loop`) and the
/// partial-port path, so a report exists for every non-Failed
/// ending (unless `--no-report`).
async fn finish_tail(
    state: &mut PortState,
    svc: &PipelineServices<'_>,
    workspace: PathBuf,
    mut last_completed: Stage,
    ssh_port: Option<u16>,
    mut note: String,
    job: &mut crate::jobstate::JobStateWriter,
) -> PipelineOutcome {
    let progress = svc.progress;

    // ---- Stage 11: smoke tests (§5.13) ----
    let deployed_binary: Option<String> = state.deployment.as_ref().and_then(|report| {
        report
            .artifacts
            .iter()
            .find(|name| !name.ends_with(".so"))
            .map(|name| format!("{}/{}", report.remote_dir.trim_end_matches('/'), name))
    });
    if state.options.smoke_test && state.deployment.is_some() {
        progress.stage_started(Stage::SmokeTest);
        job.set_stage(Stage::SmokeTest);
        job_emit(job, progress);
        let result = match deployed_binary.clone() {
            None => crate::smoke::SmokeResult::skipped(
                "",
                "no non-library binary artifact deployed",
            ),
            Some(binary) => {
                let ssh_owned = if svc.smoke_runner.is_none() {
                    ssh_port.and_then(|p| crate::smoke::SshSmokeRunner::new(svc.config, p).ok())
                } else {
                    None
                };
                let runner: Option<&dyn crate::smoke::SmokeRunner> = match svc.smoke_runner {
                    Some(r) => Some(r),
                    None => ssh_owned
                        .as_ref()
                        .map(|r| r as &dyn crate::smoke::SmokeRunner),
                };
                match runner {
                    Some(runner) => crate::smoke::run_smoke_tests(runner, &binary).await,
                    None => crate::smoke::SmokeResult::skipped(
                        binary,
                        "no smoke runner available (no guest SSH endpoint)",
                    ),
                }
            }
        };
        let passed = matches!(result.verdict, crate::smoke::SmokeVerdict::Passed);
        note.push_str(&format!(" Smoke: {}.", result.verdict.label()));
        state.smoke = Some(result);
        last_completed = Stage::SmokeTest;
        progress.stage_finished(Stage::SmokeTest, passed);
    } else if state.options.smoke_test {
        state.smoke = Some(crate::smoke::SmokeResult::skipped(
            deployed_binary.unwrap_or_default(),
            "deployment skipped or unavailable",
        ));
    } else if state.deployment.is_some() {
        state.smoke = Some(crate::smoke::SmokeResult::skipped(
            deployed_binary.unwrap_or_default(),
            "not requested (--smoke-test not set)",
        ));
    }

    // §5.15.2: merge this run's rule outcomes into the persisted
    // cross-run store. Best-effort — stats never fail the pipeline.
    {
        let mut store = crate::rule_stats::RuleStatsStore::load(svc.paths);
        if let Some(backup) = &store.corrupt_backup {
            progress.note(&format!(
                "rule-stats file was corrupt; backed up to {} and started fresh",
                backup.display()
            ));
        }
        store.record(&state.rule_outcomes, &state.repo_name);
        if let Err(err) = store.save(svc.paths) {
            progress.note(&format!("rule stats not saved: {err}"));
        }
    }

    // ---- Stage 12: report, PR text, patch set (§5.14) ----
    state.verdict = Some(crate::report::compute_verdict(state));
    if state.options.report {
        progress.stage_started(Stage::ReportGeneration);
        job.set_stage(Stage::ReportGeneration);
        job_emit(job, progress);
        match crate::report::write_report_set(state, &workspace) {
            Ok(dir) => {
                progress.note(&format!(
                    "Report written to {} (Markdown/HTML/JSON, PR description, patches)",
                    dir.display()
                ));
                state.report_dir = Some(dir);
                progress.stage_finished(Stage::ReportGeneration, true);
            }
            Err(err) => {
                progress.note(&format!("report generation failed: {err}"));
                progress.stage_finished(Stage::ReportGeneration, false);
            }
        }
        last_completed = Stage::ReportGeneration;
    }
    if let Some(dir) = &state.report_dir {
        note.push_str(&format!(" Report: {}", dir.join("port-report.md").display()));
    }

    let verdict = state.verdict.unwrap_or(crate::state::Verdict::PartiallyPorted);
    if verdict == crate::state::Verdict::FullyPorted {
        PipelineOutcome::Completed {
            workspace,
            report_dir: state.report_dir.clone(),
            verdict,
            note,
        }
    } else {
        PipelineOutcome::Stopped {
            last_completed,
            workspace,
            note,
        }
    }
}

// ---------------------------------------------------------------------
// Stages 11–12 (§5.13–§5.14) run inside `finish_tail` above
// (smoke → rule-stats merge → report), driven from both the
// loop-success path (`finish_after_loop`) and the partial-port
// path at the end of the auto-fix loop.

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
        /// Per-build outputs popped in order (Stage 9 loop scenarios);
        /// falls back to `build_exit`/`build_output` when drained.
        build_sequence: Mutex<std::collections::VecDeque<(i32, String)>>,
        /// ELF parameters for the dummy binary written on successful
        /// `cmake --build` runs, so Stage 10 has a real file to find.
        elf_osabi: u8,
        elf_machine: u16,
        elf_extra: String,
        fail_tool: Option<String>,
    }

    impl RecordedRunner {
        fn success() -> Self {
            Self {
                recorded: Mutex::new(Vec::new()),
                configure_exit: 0,
                build_exit: 0,
                build_output: String::new(),
                build_sequence: Mutex::new(std::collections::VecDeque::new()),
                elf_osabi: 0x0A,
                elf_machine: 0x3E,
                elf_extra: String::new(),
                fail_tool: None,
            }
        }

        fn build_invocations(&self) -> usize {
            self.recorded()
                .iter()
                .filter(|s| {
                    s.program.file_name().is_some_and(|n| n == "cmake")
                        && s.args.iter().any(|a| a == "--build")
                })
                .count()
        }

        /// Writes a dummy ELF named `demo` into the `--build` dir.
        fn write_dummy_elf(&self, spec: &CommandSpec) {
            let Some(pos) = spec.args.iter().position(|a| a == "--build") else {
                return;
            };
            let Some(dir) = spec.args.get(pos + 1) else {
                return;
            };
            let dir = PathBuf::from(dir);
            if std::fs::create_dir_all(&dir).is_err() {
                return;
            }
            let mut bytes = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, self.elf_osabi];
            bytes.extend_from_slice(&[0u8; 10]);
            bytes.extend_from_slice(&self.elf_machine.to_le_bytes());
            bytes.extend_from_slice(self.elf_extra.as_bytes());
            let _ = std::fs::write(dir.join("demo"), bytes);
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
                        let (exit, out) = match self.build_sequence.lock().unwrap().pop_front()
                        {
                            Some(pair) => pair,
                            None => (self.build_exit, self.build_output.clone()),
                        };
                        if exit == 0 {
                            self.write_dummy_elf(spec);
                        }
                        Ok(canned(exit, &out))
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
            deployer: None,
            smoke_runner: None,
            dashboard_state_dir: None,
            build_system_override: None,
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
            deployer: None,
            smoke_runner: None,
            // Job/build producer files land under the temp Paths
            // root, never the developer's real state dir.
            dashboard_state_dir: Some(paths.data_dir.clone()),
            build_system_override: None,
        }
    }

    /// Builds a committed fixture repository from (path, contents) pairs.
    fn make_source_repo(dir: &Path, files: &[(&str, &str)]) -> PathBuf {
        let git = Git::with_bin("git");
        git.init(dir).unwrap();
        // Identity so Stage 9 iteration commits (§5.11.4) succeed
        // without an author configured in the test config.
        for (key, value) in [("user.email", "t@example.com"), ("user.name", "Test")] {
            std::process::Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(["config", key, value])
                .status()
                .unwrap();
        }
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

    /// Runs the pipeline against a fixture repo with a recording
    /// runner; `mutate` adjusts options, `deployer` injects Stage 10,
    /// `smoke_runner` injects Stage 11.
    async fn run_fixture_with<F: FnOnce(&mut PortOptions)>(
        tmp: &Path,
        files: &[(&str, &str)],
        runner: &RecordedRunner,
        deployer: Option<&dyn crate::deploy::Deployer>,
        smoke_runner: Option<&dyn crate::smoke::SmokeRunner>,
        mutate: F,
    ) -> (PortState, PipelineOutcome, PlainProgress, Paths) {
        let src = make_source_repo(&tmp.join("src"), files);
        let paths = Paths::rooted(tmp.join("home"));
        let config = Config::default();
        let progress = PlainProgress::new(false);
        let mut svc = full_services(&config, &paths, runner, &progress, &src);
        svc.deployer = deployer;
        svc.smoke_runner = smoke_runner;
        let mut opts = PortOptions::new("https://github.com/gabime/spdlog");
        mutate(&mut opts);
        let mut state = PortState::new(opts);
        let outcome = run_pipeline(&mut state, &svc).await;
        (state, outcome, progress, paths)
    }

    async fn run_fixture(
        tmp: &Path,
        files: &[(&str, &str)],
        runner: &RecordedRunner,
    ) -> (PortState, PipelineOutcome, PlainProgress, Paths) {
        run_fixture_with(tmp, files, runner, None, None, |_| {}).await
    }

    /// Saves a Ready instance into the standard test `Paths` root.
    fn save_ready_instance(tmp: &Path) {
        let paths = Paths::rooted(tmp.join("home"));
        let store = InstanceStore::new(paths.instances_dir());
        store
            .save(&foundry_core::qemu::InstanceState {
                name: "qnx-test".into(),
                pid: Some(4242),
                ssh_port: 2222,
                qmp_port: None,
                arch: Arch::X86_64,
                image_path: PathBuf::from("qnx.qcow2"),
                boot_time_utc: "2023-11-14T22:13:20Z".into(),
                last_active_utc: "2023-11-14T22:13:20Z".into(),
                kvm_enabled: false,
                memory_mb: 512,
                extra_flags: Vec::new(),
                foundry_version: "0.1.0".into(),
                status: InstanceStatus::Ready,
            })
            .unwrap();
    }

    /// Counting fake deployer for Stage 10 tests.
    struct FakeDeployer {
        calls: Mutex<Vec<(String, String, Vec<String>)>>,
    }

    #[async_trait::async_trait]
    impl crate::deploy::Deployer for FakeDeployer {
        async fn deploy(
            &self,
            instance: &foundry_core::qemu::InstanceState,
            artifacts: &[PathBuf],
            remote_dir: &str,
        ) -> Result<crate::deploy::DeploymentReport, crate::deploy::DeployError> {
            let names: Vec<String> = artifacts
                .iter()
                .map(|p| {
                    p.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                })
                .collect();
            self.calls.lock().unwrap().push((
                instance.name.clone(),
                remote_dir.to_string(),
                names.clone(),
            ));
            Ok(crate::deploy::DeploymentReport {
                instance: instance.name.clone(),
                remote_dir: remote_dir.to_string(),
                artifacts: names,
            })
        }
    }

    /// Scripted Stage 11 runner: pops canned outputs in order and
    /// records every command it was asked to run.
    struct FakeSmokeRunner {
        outputs: Mutex<std::collections::VecDeque<Result<ProcessOutput, String>>>,
        commands: Mutex<Vec<String>>,
    }

    impl FakeSmokeRunner {
        fn new(outputs: Vec<Result<ProcessOutput, String>>) -> Self {
            Self {
                outputs: Mutex::new(outputs.into()),
                commands: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait::async_trait]
    impl crate::smoke::SmokeRunner for FakeSmokeRunner {
        async fn run(
            &self,
            command: &str,
            _timeout_secs: u32,
        ) -> Result<ProcessOutput, String> {
            self.commands.lock().unwrap().push(command.to_string());
            self.outputs
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err("script exhausted".into()))
        }
    }

    fn smoke_out(exit: i32, stdout: &str, stderr: &str) -> ProcessOutput {
        ProcessOutput {
            exit_code: Some(exit),
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            duration_ms: 50,
            timed_out: false,
        }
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
    async fn cmake_happy_path_completes_with_report() {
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
            PipelineOutcome::Completed {
                workspace,
                report_dir,
                verdict,
                note,
            } => {
                // Clean port (§5.7.4): loop skipped; no QEMU instance
                // on this host, so deployment/smoke are legitimately
                // absent — still FULLY PORTED with a report (§5.18).
                assert_eq!(*verdict, crate::state::Verdict::FullyPorted);
                assert!(note.contains("no QEMU instance is running"), "{note}");
                let dir = report_dir.as_ref().expect("report dir");
                assert_eq!(*dir, workspace.join("report"));
                for name in [
                    "port-report.md",
                    "port-report.html",
                    "port-report.json",
                    "pr-description.md",
                ] {
                    assert!(dir.join(name).is_file(), "missing {name}");
                }
                let pr = std::fs::read_to_string(dir.join("pr-description.md")).unwrap();
                assert!(pr.contains("NOT VERIFIED"), "PR text must not overclaim: {pr}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert_eq!(state.verdict, Some(crate::state::Verdict::FullyPorted));
        assert!(state.report_dir.is_some());
        assert_eq!(state.loop_exit, Some(LoopExit::Success));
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
    async fn cmake_issues_then_epoll_loop_converges_and_commits() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordedRunner::success();
        // First build: missing epoll header. Rebuild after the rule-5
        // fix: clean.
        runner.build_sequence.lock().unwrap().push_back((
            2,
            "src/main.c:1:10: fatal error: sys/epoll.h: No such file or directory\n\
             src/main.c:5:9: error: 'EPOLLIN' was not declared in this scope\n"
                .into(),
        ));
        runner
            .build_sequence
            .lock()
            .unwrap()
            .push_back((0, String::new()));
        let (state, outcome, _progress, paths) = run_fixture(
            tmp.path(),
            &[
                (
                    "CMakeLists.txt",
                    "cmake_minimum_required(VERSION 3.14)\nproject(demo)\nfind_package(Threads REQUIRED)\nadd_compile_definitions(__linux__)\nadd_executable(demo src/main.c)\ntarget_link_libraries(demo -lpthread)\n",
                ),
                (
                    "src/main.c",
                    "#include <sys/epoll.h>\nint main(void){return EPOLLIN;}\n",
                ),
            ],
            &runner,
        )
        .await;

        match &outcome {
            PipelineOutcome::Completed { verdict, note, .. } => {
                assert_eq!(*verdict, crate::state::Verdict::FullyPorted);
                assert!(note.contains("no QEMU instance is running"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        // §5.15.2: rule 5's outcome was recorded and merged into
        // the persisted cross-run store at Stage 12.
        assert!(
            state
                .rule_outcomes
                .iter()
                .any(|o| o.rule_id == 5 && o.effect == crate::state::RuleEffect::Fixed),
            "{:?}",
            state.rule_outcomes
        );
        let stats_path = paths.rule_stats_path();
        assert!(stats_path.is_file(), "rule-stats not written: {stats_path:?}");
        let stats = std::fs::read_to_string(&stats_path).unwrap();
        assert!(stats.contains("\"5\""), "rule 5 missing from stats: {stats}");
        assert!(stats.contains("fixed"), "{stats}");
        assert_eq!(state.loop_exit, Some(LoopExit::Success));
        assert_eq!(
            state.first_build,
            Some(FirstBuildOutcome::CompileErrors { count: 2 })
        );
        assert!(state
            .first_build_output
            .as_ref()
            .unwrap()
            .contains("sys/epoll.h"));
        assert_eq!(runner.build_invocations(), 2);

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

        // Loop iteration 1: rule 5 matched and applied; source rewritten.
        let iteration1 = state
            .iterations
            .iter()
            .find(|i| i.number == 1)
            .expect("iteration-1 record");
        assert!(iteration1.matched_rules.contains(&5), "{:?}", iteration1);
        assert!(!iteration1.applied_fixes.is_empty());
        let repo = state.repo_path.as_ref().unwrap();
        let patched = std::fs::read_to_string(repo.join("src/main.c")).unwrap();
        assert!(patched.contains("qnxcompat/epoll.h"), "{patched}");

        // Iteration commit exists on the port branch (fixture commit +
        // iteration commit = 2).
        let count = std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["rev-list", "--count", "HEAD"])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&count.stdout).trim(),
            "2",
            "git log: {}",
            String::from_utf8_lossy(&count.stderr)
        );

        let analysis = state.detection.as_ref().unwrap().cmake_analysis.clone().unwrap();
        assert!(analysis.needs_version_bump);
        assert_eq!(analysis.issues.len(), 3, "{:?}", analysis.issues);
    }

    #[tokio::test]
    async fn dashboard_producers_write_job_and_build_files() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordedRunner::success();
        runner.build_sequence.lock().unwrap().push_back((
            2,
            "src/main.c:1:10: fatal error: sys/epoll.h: No such file or directory\n\
             src/main.c:5:9: error: 'EPOLLIN' was not declared in this scope\n"
                .into(),
        ));
        runner
            .build_sequence
            .lock()
            .unwrap()
            .push_back((0, String::new()));
        let (_state, outcome, _progress, paths) = run_fixture(
            tmp.path(),
            &epoll_files(),
            &runner,
        )
        .await;
        assert!(matches!(outcome, PipelineOutcome::Completed { .. }), "{outcome:?}");

        // §10.6: exactly one job file, COMPLETE, schema populated
        // from the converged loop (2 errors -> 0 via rule 5).
        let jobs_dir = paths.data_dir.join("jobs");
        let job_files: Vec<PathBuf> = std::fs::read_dir(&jobs_dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        assert_eq!(job_files.len(), 1, "job files in {jobs_dir:?}");
        let job: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&job_files[0]).unwrap()).unwrap();
        assert_eq!(job["status"], "COMPLETE");
        assert_eq!(job["repo_name"], "spdlog");
        assert_eq!(job["iteration_count"], 1);
        assert_eq!(job["total_errors_at_start"], 2);
        assert_eq!(job["current_error_count"], 0);
        assert_eq!(job["errors_fixed"], 2);
        assert_eq!(job["current_stage"], 12);
        let rules = job["rules_applied"].as_array().unwrap();
        assert!(rules.iter().any(|r| r.as_str().unwrap().starts_with("R5")), "{rules:?}");

        // §10.7: two build records (initial FAIL with 2 errors,
        // rebuild PASS), newest PASS sorts last by start time.
        let builds_dir = paths.data_dir.join("builds");
        let mut builds: Vec<serde_json::Value> = std::fs::read_dir(&builds_dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .map(|p| serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap())
            .collect();
        builds.sort_by(|a, b| a["start_time_utc"].as_str().cmp(&b["start_time_utc"].as_str()));
        assert_eq!(builds.len(), 2, "build records: {builds:?}");
        assert_eq!(builds[0]["verdict"], "FAIL");
        assert_eq!(builds[0]["error_count"], 2);
        assert_eq!(builds[1]["verdict"], "PASS");
        assert_eq!(builds[1]["error_count"], 0);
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

        assert!(matches!(outcome, PipelineOutcome::Completed { .. }), "{outcome:?}");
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

        assert!(matches!(outcome, PipelineOutcome::Completed { .. }), "{outcome:?}");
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

        assert!(matches!(outcome, PipelineOutcome::Completed { .. }), "{outcome:?}");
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

        // Configure output carries no parseable diagnostics, so the
        // loop exits with NoMatchingRules without ever rebuilding.
        assert_eq!(state.loop_exit, Some(LoopExit::NoMatchingRules));
        match &outcome {
            PipelineOutcome::Stopped { last_completed, note, .. } => {
                assert_eq!(*last_completed, Stage::ReportGeneration);
                assert!(note.contains("no matching rules"), "{note}");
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
    fn all_twelve_stages_implemented() {
        // Phase 5 complete: Stages 11–12 run for real in
        // `finish_tail`; no typed stubs remain.
        assert_eq!(Stage::ALL.len(), 12);
        assert_eq!(Stage::ALL[10], Stage::SmokeTest);
        assert_eq!(Stage::ALL[11], Stage::ReportGeneration);
    }

    // ---------------- Stage 9 loop scenarios ----------------

    const EPOLL_FATAL_OUT: &str =
        "src/main.c:1:10: fatal error: sys/epoll.h: No such file or directory\n\
         src/main.c:5:9: error: 'EPOLLIN' was not declared in this scope\n";

    fn epoll_files() -> [(&'static str, &'static str); 2] {
        [
            (
                "CMakeLists.txt",
                "cmake_minimum_required(VERSION 3.24)\nproject(demo)\nadd_executable(demo src/main.c)\n",
            ),
            (
                "src/main.c",
                "#include <sys/epoll.h>\nint main(void){return EPOLLIN;}\n",
            ),
        ]
    }

    #[tokio::test]
    async fn loop_stall_when_output_identical() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordedRunner::success();
        for _ in 0..2 {
            runner
                .build_sequence
                .lock()
                .unwrap()
                .push_back((2, EPOLL_FATAL_OUT.into()));
        }
        let (state, outcome, _p, _paths) = run_fixture(tmp.path(), &epoll_files(), &runner).await;
        assert_eq!(state.loop_exit, Some(LoopExit::Stall));
        assert_eq!(runner.build_invocations(), 2);
        match &outcome {
            PipelineOutcome::Stopped { last_completed, note, .. } => {
                assert_eq!(*last_completed, Stage::ReportGeneration);
                assert!(note.contains("stall"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[tokio::test]
    async fn loop_no_matching_rules_exits_without_rebuild() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordedRunner::success();
        runner.build_sequence.lock().unwrap().push_back((
            2,
            "src/main.c:3:5: error: 'frobnicate' was not declared in this scope\n".into(),
        ));
        let (state, outcome, _p, _paths) = run_fixture(tmp.path(), &epoll_files(), &runner).await;
        assert_eq!(state.loop_exit, Some(LoopExit::NoMatchingRules));
        assert_eq!(runner.build_invocations(), 1);
        assert_eq!(state.unresolved.len(), 1);
        match &outcome {
            PipelineOutcome::Stopped { last_completed, note, .. } => {
                assert_eq!(*last_completed, Stage::ReportGeneration);
                assert!(note.contains("no matching rules"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[tokio::test]
    async fn loop_max_iterations_on_shrinking_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordedRunner::success();
        let three = "src/main.c:1:9: error: 'SOCK_NONBLOCK' was not declared in this scope\n\
                     src/main.c:2:9: error: 'SOCK_CLOEXEC' was not declared in this scope\n\
                     src/main.c:3:9: error: 'MSG_NOSIGNAL' was not declared in this scope\n";
        let two = "src/main.c:1:9: error: 'SOCK_NONBLOCK' was not declared in this scope\n\
                   src/main.c:2:9: error: 'SOCK_CLOEXEC' was not declared in this scope\n";
        let one = "src/main.c:1:9: error: 'SOCK_NONBLOCK' was not declared in this scope\n";
        for out in [three, two, one] {
            runner
                .build_sequence
                .lock()
                .unwrap()
                .push_back((2, out.into()));
        }
        let files = [
            epoll_files()[0],
            (
                "src/main.c",
                "int f(void){return SOCK_NONBLOCK|SOCK_CLOEXEC|MSG_NOSIGNAL;}\n",
            ),
        ];
        let (state, outcome, _p, _paths) = run_fixture_with(
            tmp.path(),
            &files,
            &runner,
            None,
            None,
            |opts| opts.max_iterations = 2,
        )
        .await;
        assert_eq!(state.loop_exit, Some(LoopExit::MaxIterations));
        assert_eq!(runner.build_invocations(), 3);
        assert_eq!(state.iterations.len(), 3);
        match &outcome {
            PipelineOutcome::Stopped { last_completed, note, .. } => {
                assert_eq!(*last_completed, Stage::ReportGeneration);
                assert!(note.contains("max iterations"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[tokio::test]
    async fn loop_regression_reverts_and_stalls() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordedRunner::success();
        // One fatal error first (fixed=1), then a burst of 4 new
        // errors in the patched file (added=4 > 2×fixed → revert).
        let fatal_only =
            "src/main.c:1:10: fatal error: sys/epoll.h: No such file or directory\n";
        let burst = "src/main.c:10:9: error: 'EPOLLIN' was not declared in this scope\n\
                     src/main.c:11:9: error: 'epoll_ctl' was not declared in this scope\n\
                     src/main.c:12:9: error: 'epoll_wait' was not declared in this scope\n\
                     src/main.c:13:9: error: 'EPOLLOUT' was not declared in this scope\n";
        for out in [fatal_only, burst, fatal_only] {
            runner
                .build_sequence
                .lock()
                .unwrap()
                .push_back((2, out.into()));
        }
        let (state, outcome, _p, _paths) = run_fixture(tmp.path(), &epoll_files(), &runner).await;
        assert_eq!(state.loop_exit, Some(LoopExit::Stall), "{state:?}");
        assert_eq!(runner.build_invocations(), 3);
        // Patched file restored to its pre-iteration content.
        let repo = state.repo_path.as_ref().unwrap();
        let restored = std::fs::read_to_string(repo.join("src/main.c")).unwrap();
        assert!(restored.contains("<sys/epoll.h>"), "{restored}");
        assert!(!restored.contains("qnxcompat"), "{restored}");
        let record1 = state
            .iterations
            .iter()
            .find(|i| i.number == 1)
            .expect("iteration 1");
        assert!(!record1.reverted_fixes.is_empty(), "{record1:?}");
        assert!(!state.regressions.is_empty());
        // §5.15.2: the reverted rule recorded a Regressed outcome.
        assert!(
            state
                .rule_outcomes
                .iter()
                .any(|o| o.effect == crate::state::RuleEffect::Regressed),
            "{:?}",
            state.rule_outcomes
        );
        match &outcome {
            PipelineOutcome::Stopped { note, .. } => {
                assert!(note.contains("stall"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    // ---------------- Stage 10 gating ----------------

    #[tokio::test]
    async fn deploy_success_with_fake_deployer_and_instance() {
        let tmp = tempfile::tempdir().unwrap();
        save_ready_instance(tmp.path());
        let runner = RecordedRunner::success();
        let fake = FakeDeployer {
            calls: Mutex::new(Vec::new()),
        };
        let files = [
            (
                "CMakeLists.txt",
                "cmake_minimum_required(VERSION 3.24)\nproject(demo)\nadd_executable(demo main.c)\n",
            ),
            ("main.c", "int main(void){return 0;}\n"),
        ];
        let (state, outcome, _p, _paths) =
            run_fixture_with(tmp.path(), &files, &runner, Some(&fake), None, |_| {}).await;
        match &outcome {
            PipelineOutcome::Completed { verdict, note, .. } => {
                // Deployed; smoke not requested → FULLY PORTED.
                assert_eq!(*verdict, crate::state::Verdict::FullyPorted);
                assert!(note.contains("Deployed"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert!(matches!(
            state.smoke.as_ref().map(|s| &s.verdict),
            Some(crate::smoke::SmokeVerdict::Skipped(_))
        ));
        let deployment = state.deployment.expect("deployment recorded");
        assert_eq!(deployment.remote_dir, "/tmp/foundry-port/spdlog");
        assert!(deployment.artifacts.contains(&"demo".to_string()));
        let calls = fake.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1, "/tmp/foundry-port/spdlog");
    }

    #[tokio::test]
    async fn deploy_validation_failure_is_failed_outcome() {
        let tmp = tempfile::tempdir().unwrap();
        save_ready_instance(tmp.path());
        let mut runner = RecordedRunner::success();
        runner.elf_extra = " /lib64/ld-linux-x86-64.so.2 libc.so.6".into();
        let fake = FakeDeployer {
            calls: Mutex::new(Vec::new()),
        };
        let files = [
            (
                "CMakeLists.txt",
                "cmake_minimum_required(VERSION 3.24)\nproject(demo)\nadd_executable(demo main.c)\n",
            ),
            ("main.c", "int main(void){return 0;}\n"),
        ];
        let (_state, outcome, _p, _paths) =
            run_fixture_with(tmp.path(), &files, &runner, Some(&fake), None, |_| {}).await;
        match &outcome {
            PipelineOutcome::Failed {
                stage,
                kind,
                message,
            } => {
                assert_eq!(*stage, Stage::QemuDeployment);
                assert_eq!(*kind, FailureKind::Deploy);
                assert!(message.contains("Linux libc"), "{message}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert!(fake.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn no_qemu_skips_deployment() {
        let tmp = tempfile::tempdir().unwrap();
        save_ready_instance(tmp.path());
        let runner = RecordedRunner::success();
        let fake = FakeDeployer {
            calls: Mutex::new(Vec::new()),
        };
        let files = [
            (
                "CMakeLists.txt",
                "cmake_minimum_required(VERSION 3.24)\nproject(demo)\nadd_executable(demo main.c)\n",
            ),
            ("main.c", "int main(void){return 0;}\n"),
        ];
        let (state, outcome, _p, _paths) = run_fixture_with(
            tmp.path(),
            &files,
            &runner,
            Some(&fake),
            None,
            |opts| opts.no_qemu = true,
        )
        .await;
        assert_eq!(state.loop_exit, Some(LoopExit::Success));
        match &outcome {
            PipelineOutcome::Completed { verdict, note, .. } => {
                assert_eq!(*verdict, crate::state::Verdict::FullyPorted);
                assert!(note.contains("--no-qemu"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert!(fake.calls.lock().unwrap().is_empty());
    }

    // ---------------- Stages 11–12 + §5.17 scenarios ----------------

    fn demo_files() -> [(&'static str, &'static str); 2] {
        [
            (
                "CMakeLists.txt",
                "cmake_minimum_required(VERSION 3.24)\nproject(demo)\nadd_executable(demo main.c)\n",
            ),
            ("main.c", "int main(void){return 0;}\n"),
        ]
    }

    #[tokio::test]
    async fn smoke_help_pass_completes_fully_ported() {
        let tmp = tempfile::tempdir().unwrap();
        save_ready_instance(tmp.path());
        let runner = RecordedRunner::success();
        let deployer = FakeDeployer {
            calls: Mutex::new(Vec::new()),
        };
        let smoke = FakeSmokeRunner::new(vec![Ok(smoke_out(
            0,
            "usage: demo [-h] [--help]\n",
            "",
        ))]);
        let (state, outcome, _p, _paths) = run_fixture_with(
            tmp.path(),
            &demo_files(),
            &runner,
            Some(&deployer),
            Some(&smoke),
            |opts| opts.smoke_test = true,
        )
        .await;
        match &outcome {
            PipelineOutcome::Completed { verdict, note, .. } => {
                assert_eq!(*verdict, crate::state::Verdict::FullyPorted);
                assert!(note.contains("Smoke: PASSED"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        let result = state.smoke.clone().expect("smoke recorded");
        assert_eq!(result.verdict, crate::smoke::SmokeVerdict::Passed);
        assert_eq!(
            result.strategy,
            Some(crate::smoke::SmokeStrategy::HelpFlag)
        );
        assert!(result.binary.ends_with("/demo"), "{}", result.binary);
        assert_eq!(smoke.commands.lock().unwrap().len(), 1);
        // With a real smoke pass the PR text may say so (§5.14.2).
        let pr = std::fs::read_to_string(
            state.report_dir.clone().unwrap().join("pr-description.md"),
        )
        .unwrap();
        assert!(pr.contains("Smoke-tested on QNX 8.0 in QEMU"), "{pr}");
    }

    #[tokio::test]
    async fn smoke_library_failure_is_partial_with_named_library() {
        let tmp = tempfile::tempdir().unwrap();
        save_ready_instance(tmp.path());
        let runner = RecordedRunner::success();
        let deployer = FakeDeployer {
            calls: Mutex::new(Vec::new()),
        };
        let lib_err = "libfoo.so.1: cannot open shared object file: No such file or directory\n";
        let smoke = FakeSmokeRunner::new(vec![
            Ok(smoke_out(127, "", lib_err)),
            Ok(smoke_out(127, "", lib_err)),
            Ok(smoke_out(127, "", lib_err)),
            Ok(smoke_out(127, "", lib_err)),
            Ok(smoke_out(127, "", lib_err)),
            Ok(smoke_out(127, "FOUNDRY_GONE:127\n", lib_err)),
        ]);
        let (state, outcome, _p, _paths) = run_fixture_with(
            tmp.path(),
            &demo_files(),
            &runner,
            Some(&deployer),
            Some(&smoke),
            |opts| opts.smoke_test = true,
        )
        .await;
        match &outcome {
            PipelineOutcome::Stopped {
                last_completed, note, ..
            } => {
                assert_eq!(*last_completed, Stage::ReportGeneration);
                assert!(
                    note.contains("library not found: libfoo.so.1"),
                    "{note}"
                );
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert_eq!(
            state.verdict,
            Some(crate::state::Verdict::PartiallyPorted)
        );
        assert_eq!(
            state.smoke.as_ref().map(|s| &s.verdict),
            Some(&crate::smoke::SmokeVerdict::FailedLibrary(
                "libfoo.so.1".into()
            ))
        );
        let md = std::fs::read_to_string(
            state.report_dir.clone().unwrap().join("port-report.md"),
        )
        .unwrap();
        assert!(md.contains("libfoo.so.1"), "report must name the library:\n{md}");
    }

    #[tokio::test]
    async fn header_only_project_builds_compile_check() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordedRunner::success();
        let (state, outcome, _p, _paths) = run_fixture(
            tmp.path(),
            &[
                (
                    "CMakeLists.txt",
                    "cmake_minimum_required(VERSION 3.24)\nproject(myjson)\nfind_package(nlohmann_json REQUIRED)\n",
                ),
                (
                    "include/myjson/json.hpp",
                    "#pragma once\nnamespace myjson { struct value {}; }\n",
                ),
            ],
            &runner,
        )
        .await;
        assert!(
            matches!(outcome, PipelineOutcome::Completed { .. }),
            "{outcome:?}"
        );
        let detection = state.detection.as_ref().unwrap();
        assert!(detection.header_only, "{detection:?}");
        assert_eq!(
            detection.main_header.as_deref(),
            Some("include/myjson/json.hpp")
        );
        // The generated compile-check program exists in the build
        // dir and was handed to qcc.
        let build_dir = state.build_dir.clone().expect("build dir");
        let check = std::fs::read_to_string(build_dir.join("foundry_header_check.c"))
            .expect("header check source");
        assert!(check.contains("#include \"include/myjson/json.hpp\""), "{check}");
        assert!(check.contains("int main(void)"), "{check}");
        assert!(
            runner.find("qcc", "foundry_header_check.c").is_some(),
            "qcc compile-check invocation missing: {:?}",
            runner.recorded()
        );
    }

    #[tokio::test]
    async fn existing_qnx_support_recorded_in_state_and_report() {
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordedRunner::success();
        let (state, outcome, _p, _paths) = run_fixture(
            tmp.path(),
            &[
                (
                    "CMakeLists.txt",
                    "cmake_minimum_required(VERSION 3.24)\nproject(demo)\nadd_executable(demo main.c)\n",
                ),
                ("main.c", "int main(void){return 0;}\n"),
                (
                    "src/platform.c",
                    "#if defined(__QNX__) || defined(__QNXNTO__)\nint qnx_path(void){return 1;}\n#endif\n",
                ),
            ],
            &runner,
        )
        .await;
        assert!(
            matches!(outcome, PipelineOutcome::Completed { .. }),
            "{outcome:?}"
        );
        assert!(state.existing_qnx_support);
        let md = std::fs::read_to_string(
            state.report_dir.clone().unwrap().join("port-report.md"),
        )
        .unwrap();
        assert!(md.contains("**Existing QNX support:** yes"), "{md}");
    }
}
