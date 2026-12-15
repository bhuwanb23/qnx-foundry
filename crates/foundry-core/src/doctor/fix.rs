//! `foundry doctor --fix` — the three automatable repairs (spec 2.15).
//!
//! Safety rules: print the plan first, back up any file before editing,
//! never touch system files. Everything else stays a printed instruction.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::proc::CommandSpec;

use super::host::Host;
use super::{DoctorReport, Status};

/// One repair the tool can carry out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixAction {
    /// Append a `PATH` line to the user's shell profile.
    AddPathToProfile {
        /// Directory to add (`$QNX_HOST/usr/bin`).
        dir: PathBuf,
    },
    /// `rustup target add <target>`.
    RustupTarget(String),
    /// `rustup component add <name>`.
    RustupComponent(String),
}

/// A repair tied to the check that asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFix {
    /// Check id that failed.
    pub check_id: u32,
    /// What the fix does, in one sentence.
    pub description: String,
    /// The action itself.
    pub action: FixAction,
}

/// Collects automatable fixes from a finished report.
pub fn plan(report: &DoctorReport, host: &Host) -> Vec<PlannedFix> {
    let mut fixes = Vec::new();

    let failed = |id: u32| {
        report
            .checks
            .iter()
            .find(|check| check.id == id)
            .map(|check| matches!(check.status, Status::Fail | Status::Warn))
            .unwrap_or(false)
    };

    if failed(5) {
        if let Some(bin) = host.qnx_host().map(|root| root.join("usr").join("bin")) {
            fixes.push(PlannedFix {
                check_id: 5,
                description: format!("Add {} to PATH in your shell profile", bin.display()),
                action: FixAction::AddPathToProfile { dir: bin },
            });
        }
    }

    // A broken rustup cannot install anything; it needs `rustup self update`.
    let rustup_unusable = report
        .checks
        .iter()
        .any(|check| check.message.contains("could not list"));

    for (id, target) in [
        (23, "x86_64-pc-nto-qnx800"),
        (24, "aarch64-unknown-nto-qnx800"),
    ] {
        if failed(id) && !rustup_unusable {
            fixes.push(PlannedFix {
                check_id: id,
                description: format!("Install the Rust target {target}"),
                action: FixAction::RustupTarget(target.to_string()),
            });
        }
    }

    if failed(25) && !rustup_unusable {
        let status = report
            .checks
            .iter()
            .find(|check| check.id == 25)
            .map(|check| check.message.clone())
            .unwrap_or_default();
        for component in ["clippy", "rustfmt"] {
            if status.contains(component) || status.is_empty() {
                fixes.push(PlannedFix {
                    check_id: 25,
                    description: format!("Install the rustup component {component}"),
                    action: FixAction::RustupComponent(component.to_string()),
                });
            }
        }
    }

    fixes
}

/// Runs one planned fix and returns a line describing what happened.
pub async fn apply(one: &PlannedFix, host: &Host) -> Result<String> {
    match &one.action {
        FixAction::AddPathToProfile { dir } => add_path_to_profile(dir, &host.home),
        FixAction::RustupTarget(target) => {
            run_rustup(host, &["target", "add", target]).await?;
            Ok(format!("installed Rust target {target}"))
        }
        FixAction::RustupComponent(component) => {
            run_rustup(host, &["component", "add", component]).await?;
            Ok(format!("installed rustup component {component}"))
        }
    }
}

async fn run_rustup(host: &Host, args: &[&str]) -> Result<()> {
    let rustup = host
        .find("rustup")
        .context("rustup not found, so the target cannot be installed")?;
    let spec = CommandSpec::new(rustup)
        .args(args.iter().copied())
        .timeout_secs(300);
    let output = host.runner.run(&spec).await?;
    if !output.success() {
        bail!(
            "rustup {} failed (exit {}): {}",
            args.join(" "),
            output.exit_label(),
            output.stderr.trim()
        );
    }
    Ok(())
}

/// Appends a `PATH` export to the user's shell profile.
///
/// Backs the file up first. Windows has no shell profile to edit, so it
/// returns a clear error instead of guessing.
pub fn add_path_to_profile(dir: &Path, home: &Path) -> Result<String> {
    if cfg!(windows) {
        bail!(
            "automatic PATH editing is not supported on Windows; add {} to PATH by hand",
            dir.display()
        );
    }
    let profile = shell_profile(home);
    let is_fish = profile.ends_with("config.fish");
    let line = if is_fish {
        format!("set -gx PATH {} $PATH", dir.display())
    } else {
        format!("export PATH={}:$PATH", dir.display())
    };

    let existing = std::fs::read_to_string(&profile).unwrap_or_default();
    if existing.lines().any(|row| row.trim() == line) {
        return Ok(format!(
            "{} already contains the PATH line; nothing to do",
            profile.display()
        ));
    }

    if profile.exists() {
        let backup = PathBuf::from(format!("{}.foundry-backup", profile.display()));
        std::fs::copy(&profile, &backup)
            .with_context(|| format!("could not back up {}", profile.display()))?;
    }
    if let Some(parent) = profile.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut text = existing;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str("# Added by foundry doctor --fix\n");
    text.push_str(&line);
    text.push('\n');
    std::fs::write(&profile, text)
        .with_context(|| format!("could not write {}", profile.display()))?;
    Ok(format!("added the PATH line to {}", profile.display()))
}

/// Picks the profile file for the user's shell.
pub fn shell_profile(home: &Path) -> PathBuf {
    let shell = std::env::var("SHELL").unwrap_or_default();
    if shell.ends_with("zsh") {
        home.join(".zshrc")
    } else if shell.ends_with("fish") {
        home.join(".config").join("fish").join("config.fish")
    } else {
        home.join(".bashrc")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doctor::{Category, CheckResult, Environment, Severity};

    fn report_with(checks: Vec<CheckResult>) -> DoctorReport {
        DoctorReport::new(checks, Environment::default())
    }

    #[test]
    fn plan_includes_path_and_rust_fixes() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = Host::system(&crate::config::Config::default());
        host.home = dir.path().to_path_buf();
        host.env
            .insert("QNX_HOST".into(), "/opt/qnx800/host/qnx8/x86_64".into());

        let report = report_with(vec![
            CheckResult::new(5, "PATH", Category::Environment, Severity::Required)
                .fail("missing", "d", "f"),
            CheckResult::new(23, "target", Category::Rust, Severity::Recommended)
                .warn("missing", "d", "f"),
            CheckResult::new(25, "components", Category::Rust, Severity::Optional).warn(
                "missing: clippy",
                "d",
                "f",
            ),
        ]);
        let planned = plan(&report, &host);
        assert_eq!(planned.len(), 3);
        assert_eq!(planned[0].check_id, 5);
        assert!(matches!(planned[1].action, FixAction::RustupTarget(_)));
        assert_eq!(
            planned[2].action,
            FixAction::RustupComponent("clippy".to_string())
        );
    }

    #[test]
    fn nothing_is_planned_for_a_clean_report() {
        let host = Host::system(&crate::config::Config::default());
        let report = report_with(vec![CheckResult::new(
            1,
            "ok",
            Category::Environment,
            Severity::Required,
        )
        .pass("fine")]);
        assert!(plan(&report, &host).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn fish_profile_gets_fish_syntax_not_bash() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let profile = home.join(".config").join("fish").join("config.fish");
        std::fs::create_dir_all(profile.parent().unwrap()).unwrap();
        std::fs::write(&profile, "# my fish config\n").unwrap();
        // Force fish selection regardless of the test runner's SHELL.
        let saved = std::env::var("SHELL").ok();
        std::env::set_var("SHELL", "/usr/bin/fish");
        let result = add_path_to_profile(Path::new("/opt/qnx800/host/usr/bin"), home);
        match saved {
            Some(v) => std::env::set_var("SHELL", v),
            None => std::env::remove_var("SHELL"),
        }
        result.unwrap();
        let text = std::fs::read_to_string(&profile).unwrap();
        assert!(
            text.contains("set -gx PATH /opt/qnx800/host/usr/bin $PATH"),
            "{text}"
        );
        assert!(!text.contains("export PATH="), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn profile_path_fix_backs_up_and_does_not_duplicate() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let profile = shell_profile(home);
        std::fs::write(&profile, "# my profile\n").unwrap();

        let first = add_path_to_profile(Path::new("/opt/qnx800/host/usr/bin"), home).unwrap();
        assert!(first.contains("added the PATH line"));
        let text = std::fs::read_to_string(&profile).unwrap();
        assert!(text.contains("export PATH=/opt/qnx800/host/usr/bin:$PATH"));
        assert!(Path::new(&format!("{}.foundry-backup", profile.display())).is_file());

        let second = add_path_to_profile(Path::new("/opt/qnx800/host/usr/bin"), home).unwrap();
        assert!(second.contains("nothing to do"));
        assert_eq!(std::fs::read_to_string(&profile).unwrap(), text);
    }
}
