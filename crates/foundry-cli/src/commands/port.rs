//! `foundry port` — port a Linux C/C++ project to QNX 8.0 (Phase 5).
//!
//! All twelve stages are implemented: validation/pre-flight/
//! workspace (§5.3), clone + porting branch (§5.4), build-system
//! detection (§5.5), toolchain generation (§5.6), the streamed
//! initial build (§5.7) with failure classification, diagnostic
//! parsing (§5.8), the 37-rule matcher (§5.9), structure-aware
//! patching (§5.10), the rebuild/convergence auto-fix loop
//! (§5.11), QEMU deployment (§5.12), guest smoke tests (§5.13),
//! and report/PR/patch generation (§5.14).
//!
//! Exit codes: 0 = FULLY PORTED (clean build, loop success, smoke
//! passed or legitimately skipped, report written), 1 = stage
//! failure (pre-flight, workspace, clone, toolchain, build,
//! deploy), 2 = validation failure, 3 = stopped (partial port;
//! report still generated).

use std::io::{BufRead, IsTerminal, Write};

use anyhow::Result;
use clap::{Args, ValueEnum};
use foundry_core::buildsys::BuildSystem;
use foundry_core::config::Strategy;
use foundry_core::paths::Paths;
use foundry_core::proc::SystemRunner;
use foundry_port::pipeline::{self, FailureKind, PipelineServices};
use foundry_port::progress::{IndicatifProgress, PlainProgress, ProgressReporter};
use foundry_port::state::PortOptions;
use foundry_port::workspace::WorkspaceChoice;
use foundry_port::PortState;

use super::Context;

/// Fix strategy flag (§5.3.1): `patch` rewrites sources, `shim`
/// links libqnxcompat instead. Mirrors the shared config enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum FixStrategyArg {
    /// Rewrite source files (the default).
    Patch,
    /// Keep sources untouched; satisfy missing APIs via libqnxcompat.
    Shim,
}

impl From<FixStrategyArg> for Strategy {
    fn from(arg: FixStrategyArg) -> Self {
        match arg {
            FixStrategyArg::Patch => Strategy::Patch,
            FixStrategyArg::Shim => Strategy::Shim,
        }
    }
}

#[derive(Args, Debug)]
pub struct PortArgs {
    /// Repository clone URL (https://… or git@…:…).
    /// Required unless --local is given.
    #[arg(required_unless_present = "local", conflicts_with = "local")]
    pub url: Option<String>,

    /// Port an existing local repository directory instead of
    /// cloning (spec 16.4.4): skips the network clone; the local
    /// tree is copied into the workspace like any clone source.
    #[arg(long, value_name = "PATH")]
    pub local: Option<String>,

    /// How fixes are applied: patch the sources, or shim them with
    /// libqnxcompat. Default: the [port] config strategy.
    #[arg(long, value_enum)]
    pub fix_strategy: Option<FixStrategyArg>,

    /// Maximum auto-fix iterations (1–50). Default: the [port] config
    /// value (spec default 10).
    #[arg(long)]
    pub max_iterations: Option<u32>,

    /// Skip QEMU deployment and smoke-test stages.
    #[arg(long)]
    pub no_qemu: bool,

    /// Run the smoke test after deployment (conflicts with --no-qemu).
    #[arg(long)]
    pub smoke_test: bool,

    /// Start from a fresh workspace without asking (§5.3.2).
    #[arg(long)]
    pub yes: bool,

    /// Clone with full history instead of the default shallow clone.
    #[arg(long)]
    pub full_clone: bool,

    /// Skip initializing git submodules after cloning (§5.17.2).
    #[arg(long)]
    pub no_submodules: bool,

    /// Force a build system instead of detecting one (spec
    /// 16.4.1): cmake, meson, autotools, make, or direct.
    #[arg(long, value_name = "NAME")]
    pub build_system: Option<String>,
}

pub async fn run(args: &PortArgs, ctx: &Context) -> Result<i32> {
    let build_system_override = match &args.build_system {
        Some(name) => match BuildSystem::from_name(name) {
            Some(system) => Some(system),
            None => {
                eprintln!(
                    "foundry: unknown --build-system '{name}' (expected one of: {})",
                    BuildSystem::NAMES.join(", ")
                );
                return Ok(2);
            }
        },
        None => None,
    };
    if let Some(local) = &args.local {
        if !std::path::Path::new(local).is_dir() {
            eprintln!("foundry: --local path '{local}' is not an existing directory");
            return Ok(2);
        }
    }
    let source_url = args
        .url
        .clone()
        .or_else(|| args.local.clone())
        .unwrap_or_default();
    // CLI wins over [port] config; config wins over spec defaults.
    // An explicit --no-qemu suppresses the config's smoke tests,
    // while an explicit --smoke-test is passed through so the
    // validation conflict can fire.
    let smoke_test = args.smoke_test || (ctx.config.port.run_smoke_tests && !args.no_qemu);
    let options = PortOptions {
        url: source_url,
        strategy: args
            .fix_strategy
            .map(Strategy::from)
            .unwrap_or(ctx.config.port.strategy),
        max_iterations: args
            .max_iterations
            .unwrap_or(ctx.config.port.max_iterations),
        arch: ctx.config.qnx.arch,
        no_qemu: args.no_qemu,
        smoke_test,
        report: true,
        yes: args.yes,
        full_clone: args.full_clone,
        submodules: !args.no_submodules,
    };

    let paths = Paths::platform();
    let runner = SystemRunner;

    let progress: Box<dyn ProgressReporter> = if ctx.json || ctx.quiet {
        Box::new(PlainProgress::new(false))
    } else if std::io::stdout().is_terminal() {
        Box::new(IndicatifProgress::new())
    } else {
        Box::new(PlainProgress::new(true))
    };

    // Existing-workspace decision (§5.3.2): --yes means fresh; a
    // terminal gets the reuse/fresh/abort prompt; anything else
    // decides nothing and the pipeline errors rather than deleting.
    let fresh = |_: &std::path::Path| WorkspaceChoice::Fresh;
    let prompter: Option<&dyn Fn(&std::path::Path) -> WorkspaceChoice> = if args.yes {
        Some(&fresh)
    } else if std::io::stdin().is_terminal() {
        Some(&prompt_workspace_choice)
    } else {
        None
    };

    let services = PipelineServices {
        config: &ctx.config,
        paths: &paths,
        runner: &runner,
        progress: progress.as_ref(),
        prompter,
        preflight_override: None,
        toolchain_override: None,
        clone_source_override: args.local.clone(),
        deployer: None,
        smoke_runner: None,
        dashboard_state_dir: None,
        build_system_override,
    };
    let mut state = PortState::new(options);
    let outcome = pipeline::run_pipeline(&mut state, &services).await;

    Ok(match outcome {
        pipeline::PipelineOutcome::Completed {
            workspace,
            report_dir,
            verdict,
            note,
        } => {
            if ctx.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "status": "completed",
                        "verdict": verdict.as_str(),
                        "repo": state.repo_name,
                        "strategy": state.options.strategy.to_string(),
                        "workspace": workspace.display().to_string(),
                        "clone_sha": state.clone_sha,
                        "port_branch": state.port_branch,
                        "build_system": state.detection.as_ref().map(|d| d.system().as_str().to_string()),
                        "first_build": state.first_build.as_ref().map(|b| b.as_str()),
                        "loop_exit": state.loop_exit.as_ref().map(|e| e.as_str()),
                        "unresolved_count": state.unresolved.len(),
                        "deployment": state.deployment.as_ref().map(|d| serde_json::json!({
                            "instance": d.instance,
                            "remote_dir": d.remote_dir,
                            "artifacts": d.artifacts,
                        })),
                        "smoke": state.smoke.as_ref().map(|s| serde_json::json!({
                            "binary": s.binary,
                            "strategy": s.strategy.map(|st| st.label()),
                            "verdict": s.verdict.label(),
                            "detail": s.detail,
                        })),
                        "report_dir": report_dir.as_ref().map(|d| d.display().to_string()),
                        "note": note,
                    })
                );
            } else if !ctx.quiet {
                eprintln!(
                    "Port complete ({}). Workspace: {}",
                    verdict.as_str(),
                    workspace.display()
                );
                if let Some(dir) = &report_dir {
                    eprintln!("Report: {}", dir.join("port-report.md").display());
                }
            }
            0
        }
        pipeline::PipelineOutcome::Stopped {
            last_completed,
            workspace,
            note,
        } => {
            if ctx.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "status": "stopped_after_stage",
                        "last_completed_stage": last_completed.label(),
                        "last_completed_spec_section": last_completed.spec_section(),
                        "repo": state.repo_name,
                        "strategy": state.options.strategy.to_string(),
                        "workspace": workspace.display().to_string(),
                        "clone_sha": state.clone_sha,
                        "port_branch": state.port_branch,
                        "build_system": state.detection.as_ref().map(|d| d.system().as_str().to_string()),
                        "first_build": state.first_build.as_ref().map(|b| b.as_str()),
                        "loop_exit": state.loop_exit.as_ref().map(|e| e.as_str()),
                        "unresolved_count": state.unresolved.len(),
                        "deployment": state.deployment.as_ref().map(|d| serde_json::json!({
                            "instance": d.instance,
                            "remote_dir": d.remote_dir,
                            "artifacts": d.artifacts,
                        })),
                        "verdict": state.verdict.as_ref().map(|v| v.as_str()),
                        "smoke": state.smoke.as_ref().map(|s| serde_json::json!({
                            "binary": s.binary,
                            "strategy": s.strategy.map(|st| st.label()),
                            "verdict": s.verdict.label(),
                            "detail": s.detail,
                        })),
                        "report_dir": state.report_dir.as_ref().map(|d| d.display().to_string()),
                        "note": note,
                    })
                );
            } else if !ctx.quiet {
                eprintln!(
                    "Stopped after stage {} ({}). Workspace: {}",
                    last_completed.number(),
                    last_completed,
                    workspace.display()
                );
            }
            3
        }
        pipeline::PipelineOutcome::Failed {
            stage,
            kind,
            message,
        } => {
            if ctx.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "status": "failed",
                        "stage": stage.label(),
                        "spec_section": stage.spec_section(),
                        "error": message,
                    })
                );
            } else {
                eprintln!("foundry port failed at stage {stage}: {message}");
            }
            match kind {
                FailureKind::Validation => 2,
                _ => 1,
            }
        }
    })
}

/// Interactive reuse/fresh/abort prompt (§5.3.2). EOF counts as
/// abort: an unattended stdin must never become a deletion.
fn prompt_workspace_choice(dir: &std::path::Path) -> WorkspaceChoice {
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    loop {
        eprint!(
            "Workspace {} already exists.\n  [r]euse it, [f]resh (delete and start over), [a]bort: ",
            dir.display()
        );
        let _ = std::io::stderr().flush();
        match lines.next() {
            None => return WorkspaceChoice::Abort,
            Some(Err(_)) => return WorkspaceChoice::Abort,
            Some(Ok(line)) => match line.trim().to_ascii_lowercase().as_str() {
                "r" | "reuse" => return WorkspaceChoice::Reuse,
                "f" | "fresh" => return WorkspaceChoice::Fresh,
                "a" | "abort" => return WorkspaceChoice::Abort,
                _ => eprintln!("Please answer r, f, or a."),
            },
        }
    }
}
