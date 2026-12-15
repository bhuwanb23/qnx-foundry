//! Helpers shared by the check groups in this folder.

use std::path::PathBuf;

use super::super::host::Host;
use super::super::{Category, CheckResult, Severity};

pub(super) fn check(
    id: u32,
    name: &'static str,
    category: Category,
    severity: Severity,
) -> CheckResult {
    CheckResult::new(id, name, category, severity)
}

pub(super) fn qcc_path(host: &Host) -> Option<PathBuf> {
    host.qnx_host()
        .map(|root| root.join("usr").join("bin").join(executable("qcc")))
}

pub(super) fn qpp_path(host: &Host) -> Option<PathBuf> {
    host.qnx_host()
        .map(|root| root.join("usr").join("bin").join(executable("q++")))
}

pub(super) fn qnx_tool(host: &Host, tool: &str) -> Option<PathBuf> {
    let named = executable(tool);
    let local = host
        .qnx_host()
        .map(|root| root.join("usr").join("bin").join(&named));
    match local {
        Some(path) if host.is_executable(&path) => Some(path),
        _ => host.find(tool),
    }
}

pub(super) fn executable(tool: &str) -> String {
    if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_string()
    }
}

/// Rustup writes repair notices to stderr; show them when stdout is empty.
pub(super) fn prefer_stdout(stdout: String, stderr: String) -> String {
    if stdout.trim().is_empty() {
        stderr
    } else {
        stdout
    }
}

/// True when rustup printed a real list, not repair or sync messages.
pub(super) fn rustup_list_usable(text: &str) -> bool {
    let lowered = text.to_lowercase();
    !text.trim().is_empty()
        && !lowered.contains("recovering")
        && !lowered.contains("syncing channel")
        && !lowered.contains("downloading")
}

pub(super) fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("(no output)")
        .chars()
        .take(120)
        .collect()
}

pub(super) fn summarize(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        "(no output)".to_string()
    } else {
        let short: String = trimmed.chars().take(400).collect();
        if trimmed.chars().count() > 400 {
            format!("{short}...")
        } else {
            short
        }
    }
}

pub(super) fn temp_workspace(tag: &str) -> std::io::Result<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "foundry-doctor-{tag}-{}-{stamp}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}
