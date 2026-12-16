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
    /// Stage 10 transport seam (§5.12). `None` deploys for real via
    /// `SshDeployer`; tests inject a recording fake.
    pub deployer: Option<&'a dyn crate::deploy::Deployer>,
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
        return finish_after_loop(state, svc, workspace, &tool_outcome.build_dir).await;
    }

    // ---------------- Stages 6–9: auto-fix loop (§5.11) ----------------
    let engine = crate::patch::PureRustFixEngine::new();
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
        progress.note(&format!(
            "Iteration {iteration}: {error_count} error(s) parsed"
        ));
        progress.stage_finished(Stage::ErrorParsing, true);

        // ---- Stage 7: rule matching (§5.9) ----
        progress.stage_started(Stage::RuleMatching);
        let plan =
            crate::rules::match_diagnostics(&ordered, &repo_path, state.options.strategy);
        state.unresolved = plan.unresolved.clone();
        if plan.items.is_empty() {
            progress.stage_finished(Stage::RuleMatching, false);
            loop_exit = Some(LoopExit::NoMatchingRules);
            break;
        }
        progress.stage_finished(Stage::RuleMatching, true);

        // ---- Stage 8: fix application (§5.10) ----
        progress.stage_started(Stage::FixApplication);
        let ctx = crate::patch::ApplyContext {
            strategy: state.options.strategy,
            toolchain_config: state.toolchain_config.clone(),
            detection: detection.clone(),
        };
        let report = engine.apply(&repo_path, &plan, &ctx);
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
            matched_rules,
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
        progress.stage_finished(Stage::FixApplication, !report.applied.is_empty());

        // ---- Stage 9: rebuild + convergence (§5.11) ----
        progress.stage_started(Stage::Rebuild);
        let exec2 = match rebuild_build(
            &repo_path,
            &detection,
            &toolchain,
            &tool_outcome.build_dir,
            &rebuild_env,
            svc,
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
                loop_exit = Some(LoopExit::Success);
                break;
            }
            Convergence::Stall => {
                progress.stage_finished(Stage::Rebuild, false);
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
                if added > 2 * fixed {
                    // §5.11.3: the fixes made things much worse — revert
                    // this iteration's edits in files carrying new errors.
                    let added_files: std::collections::HashSet<String> = new_diags
                        .iter()
                        .filter(|d| added_ids.contains(&d.id))
                        .map(|d| d.file.clone())
                        .collect();
                    let mut reverted_files: Vec<String> = Vec::new();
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
                        match crate::convergence::compare(&prev_set, &set3) {
                            Convergence::Success => {
                                progress.stage_finished(Stage::Rebuild, true);
                                loop_exit = Some(LoopExit::Success);
                                break 'iterations;
                            }
                            Convergence::Stall => {
                                progress.stage_finished(Stage::Rebuild, false);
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
        return PipelineOutcome::Stopped {
            last_completed: Stage::Rebuild,
            workspace,
            note: partial_note(exit, state),
        };
    }
    finish_after_loop(state, svc, workspace, &tool_outcome.build_dir).await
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
async fn rebuild_build(
    repo_path: &Path,
    detection: &DetectionReport,
    toolchain: &Toolchain,
    build_dir: &Path,
    env: &BuildEnvironment,
    svc: &PipelineServices<'_>,
) -> Result<BuildExecution, PipelineOutcome> {
    build::run_initial_build(
        repo_path,
        detection,
        toolchain,
        build_dir,
        env,
        svc.runner,
        svc.progress,
    )
    .await
    .map_err(|err| PipelineOutcome::Failed {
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

/// The note for a partial port (loop exited without success).
fn partial_note(exit: LoopExit, state: &PortState) -> String {
    let mut note = format!(
        "Auto-fix loop exited: {} ({} iteration(s) recorded); \
         {} unresolved error(s). Stage 12 report generation (§5.14) \
         is not implemented yet.",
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
) -> PipelineOutcome {
    let progress = svc.progress;
    if state.options.no_qemu {
        return PipelineOutcome::Stopped {
            last_completed: Stage::Rebuild,
            workspace,
            note: "Build clean; QEMU deployment skipped (--no-qemu). \
                   Stage 11 smoke testing (§5.13) is not implemented yet."
                .to_string(),
        };
    }
    let instance = InstanceStore::new(svc.paths.instances_dir())
        .list()
        .ok()
        .and_then(|list| {
            list.into_iter()
                .find(|instance| instance.status == InstanceStatus::Ready)
        });
    let Some(instance) = instance else {
        return PipelineOutcome::Stopped {
            last_completed: Stage::Rebuild,
            workspace,
            note: "Build clean, but no QEMU instance is running; deployment \
                   skipped. Start one with `foundry qemu` and re-run to deploy."
                .to_string(),
        };
    };
    progress.stage_started(Stage::QemuDeployment);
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
            PipelineOutcome::Stopped {
                last_completed: Stage::QemuDeployment,
                workspace,
                note: "Build succeeded but no binary was produced \
                       (header-only library?); deployment skipped. \
                       Stage 11 smoke testing (§5.13) is not implemented yet."
                    .to_string(),
            }
        }
        Ok(crate::deploy::DeploymentOutcome::Deployed(report)) => {
            progress.stage_finished(Stage::QemuDeployment, true);
            let note = format!(
                "Deployed {} artifact(s) to instance '{}' at {}; \
                 Stage 11 smoke testing (§5.13) is not implemented yet.",
                report.artifacts.len(),
                report.instance,
                report.remote_dir
            );
            state.deployment = Some(report);
            PipelineOutcome::Stopped {
                last_completed: Stage::QemuDeployment,
                workspace,
                note,
            }
        }
    }
}

// ---------------------------------------------------------------------
// Stage stubs (§5.13–§5.14). Stages 6–10 now run for real inside
// `run_pipeline` (diagnostics/rules/patch modules + the loop above +
// Stage 10 gating); these two remain typed not-implemented outcomes.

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
    /// runner; `mutate` adjusts options, `deployer` injects Stage 10.
    async fn run_fixture_with<F: FnOnce(&mut PortOptions)>(
        tmp: &Path,
        files: &[(&str, &str)],
        runner: &RecordedRunner,
        deployer: Option<&dyn crate::deploy::Deployer>,
        mutate: F,
    ) -> (PortState, PipelineOutcome, PlainProgress, Paths) {
        let src = make_source_repo(&tmp.join("src"), files);
        let paths = Paths::rooted(tmp.join("home"));
        let config = Config::default();
        let progress = PlainProgress::new(false);
        let mut svc = full_services(&config, &paths, runner, &progress, &src);
        svc.deployer = deployer;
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
        run_fixture_with(tmp, files, runner, None, |_| {}).await
    }

    /// Saves a Ready instance into the standard test `Paths` root.
    fn save_ready_instance(tmp: &Path) {
        let paths = Paths::rooted(tmp.join("home"));
        let store = InstanceStore::new(paths.instances_dir());
        store
            .save(&foundry_core::qemu::InstanceState {
                name: "qnx-test".into(),
                pid: 4242,
                arch: Arch::X86_64,
                ssh_port: 2222,
                image: PathBuf::from("qnx.qcow2"),
                booted_at_unix: 1_700_000_000,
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
                // Clean port (§5.7.4): loop skipped, Stage 10 stops at
                // the gate because no QEMU instance runs on this host.
                assert_eq!(*last_completed, Stage::Rebuild);
                assert!(note.contains("no QEMU instance is running"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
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
        let (state, outcome, _progress, _paths) = run_fixture(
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
            PipelineOutcome::Stopped {
                last_completed,
                note,
                ..
            } => {
                assert_eq!(*last_completed, Stage::Rebuild);
                assert!(note.contains("no QEMU instance is running"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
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

        // Configure output carries no parseable diagnostics, so the
        // loop exits with NoMatchingRules without ever rebuilding.
        assert_eq!(state.loop_exit, Some(LoopExit::NoMatchingRules));
        match &outcome {
            PipelineOutcome::Stopped { note, .. } => {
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
    fn remaining_stages_have_stubs() {
        let state = PortState::new(PortOptions::new("https://github.com/a/b"));
        let stubs: Vec<Stage> = [
            stage_smoke_test(&state).stage,
            stage_report_generation(&state).stage,
        ]
        .into_iter()
        .collect();
        assert_eq!(stubs, Stage::ALL[10..].to_vec());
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
                assert_eq!(*last_completed, Stage::Rebuild);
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
            PipelineOutcome::Stopped { note, .. } => {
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
            |opts| opts.max_iterations = 2,
        )
        .await;
        assert_eq!(state.loop_exit, Some(LoopExit::MaxIterations));
        assert_eq!(runner.build_invocations(), 3);
        assert_eq!(state.iterations.len(), 3);
        match &outcome {
            PipelineOutcome::Stopped { note, .. } => {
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
            run_fixture_with(tmp.path(), &files, &runner, Some(&fake), |_| {}).await;
        match &outcome {
            PipelineOutcome::Stopped {
                last_completed,
                note,
                ..
            } => {
                assert_eq!(*last_completed, Stage::QemuDeployment);
                assert!(note.contains("Deployed"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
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
            run_fixture_with(tmp.path(), &files, &runner, Some(&fake), |_| {}).await;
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
            |opts| opts.no_qemu = true,
        )
        .await;
        assert_eq!(state.loop_exit, Some(LoopExit::Success));
        match &outcome {
            PipelineOutcome::Stopped {
                last_completed,
                note,
                ..
            } => {
                assert_eq!(*last_completed, Stage::Rebuild);
                assert!(note.contains("--no-qemu"), "{note}");
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        assert!(fake.calls.lock().unwrap().is_empty());
    }
}
