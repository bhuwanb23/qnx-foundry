//! Stage 1 environment pre-flight (§5.3.1).
//!
//! A targeted subset of `foundry doctor`, not the full suite: the
//! porter cannot proceed without a working `qcc` and `git`
//! (critical), and degrades with clear warnings for the rest
//! (recommended). Probing produces a plain [`PreflightEnv`] value
//! and [`evaluate`] classifies it — pure logic, injectable in tests,
//! so a machine without an SDP can still test every branch.
//!
//! On any critical failure the pipeline stops, prints the failures,
//! and points at `foundry doctor` for the full diagnosis (§5.3.1).

use foundry_core::compiler::Toolchain;
use foundry_core::config::Config;
use foundry_core::doctor::{self, Host, Status};
use foundry_core::paths::{Paths, find_in_path};
use foundry_core::proc::{CommandSpec, Runner};
use foundry_core::qemu::{InstanceStatus, InstanceStore};

/// Facts probed from the host before the pipeline starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreflightEnv {
    /// First line of `qcc --version`, or `None` if `qcc` is missing
    /// or does not answer.
    pub qcc_version: Option<String>,
    /// First line of `git --version`, or `None` if unavailable.
    pub git_version: Option<String>,
    /// First line of `cmake --version`, or `None` if unavailable.
    pub cmake_version: Option<String>,
    /// True when a QEMU instance state file says a VM is booting or
    /// ready on this machine.
    pub qemu_running: bool,
    /// Warning text from the doctor disk-space check, when it failed.
    pub disk_warning: Option<String>,
}

/// Outcome of [`evaluate`]: what blocks the pipeline, and what
/// merely degrades it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreflightReport {
    /// Failures that stop the pipeline before anything is created.
    pub critical_failures: Vec<String>,
    /// Problems the user should know about; the pipeline continues.
    pub warnings: Vec<String>,
}

impl PreflightReport {
    /// True when nothing critical failed.
    pub fn is_ok(&self) -> bool {
        self.critical_failures.is_empty()
    }
}

/// Classifies a probed environment (§5.3.1).
///
/// `need_qemu` is false when `--no-qemu` was given; then a missing
/// QEMU is not even a warning.
pub fn evaluate(env: &PreflightEnv, need_qemu: bool) -> PreflightReport {
    let mut report = PreflightReport::default();
    if env.qcc_version.is_none() {
        report.critical_failures.push(
            "qcc is not accessible or not working; without it nothing compiles. \
             Source the QNX SDP environment (qnx-env) and try again."
                .into(),
        );
    }
    if env.git_version.is_none() {
        report.critical_failures.push(
            "git is not available; it is needed to clone the repository and \
             generate the patch set. Install git and add it to PATH."
                .into(),
        );
    }
    if env.cmake_version.is_none() {
        report.warnings.push(
            "cmake was not found; CMake projects cannot be configured \
             (install cmake, or port a Makefile/Autotools project)."
                .into(),
        );
    }
    if need_qemu && !env.qemu_running {
        report.warnings.push(
            "no QEMU instance is running; deployment and smoke-test stages \
             will be skipped until one is (see `foundry qemu`)."
                .into(),
        );
    }
    if let Some(warning) = &env.disk_warning {
        report.warnings.push(warning.clone());
    }
    report
}

/// Probes the real machine. Each fact degrades to `None`/`false`
/// independently — probing never fails the pipeline by itself;
/// [`evaluate`] turns missing critical facts into failures.
pub async fn probe_system(config: &Config, paths: &Paths, runner: &dyn Runner) -> PreflightEnv {
    let qcc_version = match Toolchain::from_config(config) {
        Ok(toolchain) => toolchain.version(runner).await.ok(),
        Err(_) => None,
    };
    let git_version = probe_tool_version(runner, "git").await;
    let cmake_version = probe_tool_version(runner, "cmake").await;
    let qemu_running = InstanceStore::new(paths.instances_dir())
        .list()
        .map(|states| {
            states
                .iter()
                .any(|s| matches!(s.status, InstanceStatus::Ready | InstanceStatus::Starting))
        })
        .unwrap_or(false);
    let disk_warning = disk_warning(config).await;

    PreflightEnv {
        qcc_version,
        git_version,
        cmake_version,
        qemu_running,
        disk_warning,
    }
}

/// First line of `<tool> --version`, when the tool exists and answers.
async fn probe_tool_version(runner: &dyn Runner, program: &str) -> Option<String> {
    let path = find_in_path(program)?;
    let spec = CommandSpec::new(path).arg("--version").timeout_secs(10);
    let output = runner.run(&spec).await.ok()?;
    if !output.success() {
        return None;
    }
    output
        .stdout
        .lines()
        .chain(output.stderr.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_string)
}

/// Reuses the doctor resources check for the disk figures; only its
/// failure becomes a porter warning.
async fn disk_warning(config: &Config) -> Option<String> {
    let host = Host::system(config);
    let results = doctor::checks::resources(&host).await;
    results
        .iter()
        .find(|r| r.name == "Free disk space" && r.status == Status::Fail)
        .map(|r| format!("disk space: {}", r.message))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healthy_env() -> PreflightEnv {
        PreflightEnv {
            qcc_version: Some("qcc (QNX8) 8.0.0".into()),
            git_version: Some("git version 2.44.0".into()),
            cmake_version: Some("cmake version 3.29.0".into()),
            qemu_running: true,
            disk_warning: None,
        }
    }

    #[test]
    fn healthy_env_passes_clean() {
        let report = evaluate(&healthy_env(), true);
        assert!(report.is_ok());
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    }

    #[test]
    fn missing_qcc_is_critical() {
        let mut env = healthy_env();
        env.qcc_version = None;
        let report = evaluate(&env, true);
        assert!(!report.is_ok());
        assert_eq!(report.critical_failures.len(), 1);
        assert!(report.critical_failures[0].contains("qcc"));
    }

    #[test]
    fn missing_git_is_critical() {
        let mut env = healthy_env();
        env.git_version = None;
        let report = evaluate(&env, true);
        assert!(!report.is_ok());
        assert!(report.critical_failures[0].contains("git"));
    }

    #[test]
    fn missing_both_criticals_reports_both() {
        let env = PreflightEnv::default();
        let report = evaluate(&env, false);
        assert_eq!(report.critical_failures.len(), 2);
    }

    #[test]
    fn missing_cmake_only_warns() {
        let mut env = healthy_env();
        env.cmake_version = None;
        let report = evaluate(&env, true);
        assert!(report.is_ok());
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("cmake"));
    }

    #[test]
    fn qemu_absent_warns_only_when_needed() {
        let mut env = healthy_env();
        env.qemu_running = false;
        let needed = evaluate(&env, true);
        assert!(needed.is_ok());
        assert_eq!(needed.warnings.len(), 1);
        assert!(needed.warnings[0].contains("QEMU"));

        let unneeded = evaluate(&env, false);
        assert!(unneeded.warnings.is_empty(), "{:?}", unneeded.warnings);
    }

    #[test]
    fn disk_warning_surfaces() {
        let mut env = healthy_env();
        env.disk_warning = Some("Only 1.0GB free".into());
        let report = evaluate(&env, true);
        assert!(report.warnings.iter().any(|w| w.contains("1.0GB")));
    }
}
