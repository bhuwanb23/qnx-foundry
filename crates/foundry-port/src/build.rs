//! Stage 5 — the initial build attempt (§5.7).
//!
//! Executes the Stage 3/4 result through the shared
//! `foundry_core::buildsys::plan`: configure (when the system has
//! one) then build, both streamed so the user sees live progress
//! while the complete output is buffered for Stage 6 analysis
//! (§5.7.2 — the stream display is feedback only; the authoritative
//! analysis happens on the captured output later).
//!
//! Failures are classified before any error analysis (§5.7.3):
//! configure failure, compile errors, linker errors, missing tool,
//! out of disk. A successful first build is the §5.7.4 clean-port
//! case: later phases skip straight to deployment.

use std::path::Path;

use foundry_core::buildsys::{self, BuildSystem};
use foundry_core::compiler::Toolchain;
use foundry_core::paths::find_in_path;
use foundry_core::proc::{CommandSpec, ProcessOutput, Runner};

use crate::detect::DetectionReport;
use crate::progress::ProgressReporter;
use crate::state::FirstBuildOutcome;
use crate::toolchain::BuildEnvironment;

/// What Stage 5 produced: the §5.7.3 classification and the complete
/// captured output (configure + build) for Stage 6 (§5.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildExecution {
    /// Failure classification (§5.7.3).
    pub outcome: FirstBuildOutcome,
    /// Complete build output.
    pub output: String,
}

/// Hard failures that stop the pipeline (as opposed to classified
/// build outcomes, which are data for the next stage).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    /// A required tool could not be spawned (§5.7.3 class 4).
    ToolNotFound {
        /// Program that could not be spawned.
        tool: String,
    },
    /// The runner itself failed for another reason.
    Failed(String),
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BuildError::ToolNotFound { tool } => write!(
                f,
                "required tool '{tool}' was not found; run `foundry doctor` for the full diagnosis"
            ),
            BuildError::Failed(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for BuildError {}

/// Runs the initial build for the detected system (§5.7.1).
pub async fn run_initial_build(
    repo: &Path,
    detection: &DetectionReport,
    toolchain: &Toolchain,
    build_dir: &Path,
    environment: &BuildEnvironment,
    runner: &dyn Runner,
    progress: &dyn ProgressReporter,
) -> Result<BuildExecution, BuildError> {
    let system = detection.system();
    let jobs = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let plan = buildsys::plan(system, toolchain, repo, build_dir, jobs);
    let buildsys::BuildPlan {
        configure,
        build: plan_build,
        ..
    } = plan;
    let plan_build = if system == BuildSystem::Direct {
        direct_command(repo, detection, toolchain, build_dir)
    } else {
        plan_build
    };

    // Autotools: `configure` usually ships generated; regenerate it
    // before configuring when the clone only brought configure.ac
    // (§5.7.1 Autotools step 1).
    if system == BuildSystem::Autotools && !repo.join("configure").is_file() {
        let spec = environment.apply(
            CommandSpec::new("autoreconf")
                .arg("-fi")
                .cwd(repo)
                .timeout_secs(300),
        );
        let output = run_streamed(&spec, runner, progress).await?;
        if !output.success() {
            let combined = join_output(&output);
            return Ok(BuildExecution {
                outcome: FirstBuildOutcome::ConfigureFailed {
                    tail: tail(&combined, 20),
                },
                output: combined,
            });
        }
    }

    if let Some(configure) = configure {
        let mut configure = environment.apply(configure);
        // Autotools flags from Stage 4 ride along as extra configure
        // arguments; the plan's own --host/CC= args stay, ours append.
        if system == BuildSystem::Autotools {
            for flag in &environment.configure_flags {
                if !configure.args.iter().any(|a| a == flag) {
                    configure.args.push(flag.clone());
                }
            }
        }
        let output = run_streamed(&configure, runner, progress).await?;
        let combined = join_output(&output);
        if !output.success() {
            return Ok(BuildExecution {
                outcome: FirstBuildOutcome::ConfigureFailed {
                    tail: tail(&combined, 20),
                },
                output: combined,
            });
        }
    }

    let build = environment.apply(plan_build);
    let output = run_streamed(&build, runner, progress).await?;
    let combined = join_output(&output);
    Ok(BuildExecution {
        outcome: classify_build(output.success(), &combined),
        output: combined,
    })
}

/// The Direct-system command (§5.5.2 priority 5): `qcc` over the
/// loose top-level sources with an explicit `-lsocket`.
fn direct_command(
    repo: &Path,
    detection: &DetectionReport,
    toolchain: &Toolchain,
    build_dir: &Path,
) -> CommandSpec {
    let repo_name = repo
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "program".into());
    let mut args: Vec<String> = detection
        .primary
        .sources
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    args.push("-o".into());
    args.push(build_dir.join(repo_name).display().to_string());
    args.push("-lsocket".into());
    toolchain.command(&args).cwd(repo)
}

/// Runs one spec with streaming, counting `error:` lines into the
/// progress display as they arrive (§5.7.2).
async fn run_streamed(
    spec: &CommandSpec,
    runner: &dyn Runner,
    progress: &dyn ProgressReporter,
) -> Result<ProcessOutput, BuildError> {
    let program = spec.program.clone();
    let counter = std::sync::Mutex::new(0usize);
    let mut sink = |line: &str| {
        if line.contains("error:") {
            let mut count = counter.lock().unwrap();
            *count += 1;
            progress.set_error_count(*count);
        }
    };
    runner
        .run_streaming(spec, &mut sink)
        .await
        .map_err(|e| classify_spawn_error(&program, e))
}

fn classify_spawn_error(program: &Path, err: anyhow::Error) -> BuildError {
    let tool = program
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| program.display().to_string());
    let message = err.to_string();
    if find_in_path(&tool).is_none() || message.contains("No such file") {
        BuildError::ToolNotFound { tool }
    } else {
        BuildError::Failed(message)
    }
}

fn join_output(output: &ProcessOutput) -> String {
    let mut combined = output.stdout.clone();
    if !output.stderr.is_empty() {
        if !combined.is_empty() && !combined.ends_with('\n') {
            combined.push('\n');
        }
        combined.push_str(&output.stderr);
    }
    combined
}

fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    let skip = all.len().saturating_sub(lines);
    all[skip..].join("\n")
}

fn is_linker_line(line: &str) -> bool {
    line.contains("undefined reference")
        || line.contains("ld returned")
        || line.contains("ld.lld")
        || line.contains(":ld:")
        || line.contains("cannot find -l")
}

/// Classifies a finished build step (§5.7.3). Configure failures are
/// classified by the caller before the build step runs.
pub fn classify_build(success: bool, output: &str) -> FirstBuildOutcome {
    if output.contains("No space left on device") {
        return FirstBuildOutcome::OutOfDisk;
    }
    if success {
        return FirstBuildOutcome::Success;
    }
    let linker_errors = output.lines().filter(|l| is_linker_line(l)).count();
    if linker_errors > 0 {
        return FirstBuildOutcome::LinkerErrors { count: linker_errors };
    }
    let compile_errors = output
        .lines()
        .filter(|l| l.contains("error:"))
        .count()
        .max(1);
    FirstBuildOutcome::CompileErrors { count: compile_errors }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn success_is_clean_port() {
        assert_eq!(
            classify_build(true, "cc main.c\n"),
            FirstBuildOutcome::Success
        );
    }

    #[test]
    fn compile_errors_counted() {
        let out = "main.c:42:13: error: 'epoll_create1' was not declared\n\
                   util.c:7:5: error: implicit declaration\n\
                   warning: something else\n";
        assert_eq!(
            classify_build(false, out),
            FirstBuildOutcome::CompileErrors { count: 2 }
        );
    }

    #[test]
    fn failures_without_error_lines_still_count_one() {
        assert_eq!(
            classify_build(false, "make: *** [all] Error 2\n"),
            FirstBuildOutcome::CompileErrors { count: 1 }
        );
    }

    #[test]
    fn linker_errors_detected() {
        let out = "/opt/qcc -o app main.o\n\
                   main.o: undefined reference to `epoll_create1'\n\
                   collect2: error: ld returned 1 exit status\n";
        assert_eq!(
            classify_build(false, out),
            FirstBuildOutcome::LinkerErrors { count: 2 }
        );
    }

    #[test]
    fn disk_full_wins_over_other_markers() {
        let out = "error: writing output: No space left on device\n\
                   undefined reference to `x'\n";
        assert_eq!(classify_build(false, out), FirstBuildOutcome::OutOfDisk);
    }

    #[test]
    fn tail_keeps_last_lines() {
        let text = (0..30).map(|i| format!("line{i}")).collect::<Vec<_>>().join("\n");
        let tail = tail(&text, 3);
        assert_eq!(tail, "line27\nline28\nline29");
    }

    #[test]
    fn outcome_labels() {
        assert!(FirstBuildOutcome::Success.as_str().contains("clean port"));
        assert!(FirstBuildOutcome::CompileErrors { count: 3 }
            .as_str()
            .contains('3'));
        assert!(FirstBuildOutcome::ToolNotFound {
            tool: "cmake".into()
        }
        .as_str()
        .contains("cmake"));
    }
}
