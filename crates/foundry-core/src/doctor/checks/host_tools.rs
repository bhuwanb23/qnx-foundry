//! Category 7: host tools (checks 30-35).
//!
//! Reads facts from [`Host`]; `super::super` (doctor) handles skipping and timing.

use super::super::host::{version_at_least, version_text, Host, MIN_CMAKE, MIN_GIT, MIN_PYTHON};
use super::super::{Category, CheckResult, Severity};
use super::common::{check, first_line, prefer_stdout};

/// Category 7: host tools (checks 30-35).
pub async fn host_tools(host: &Host) -> Vec<CheckResult> {
    let mut out = Vec::new();

    let name = "SSH client is available";
    let ssh_started = std::time::Instant::now();
    let ssh_found = host.find("ssh");
    let ssh_run = match &ssh_found {
        Some(path) => host.command_output(path, &["-V"]).await.ok(),
        None => None,
    };
    let ssh_ok = ssh_run.as_ref().is_some_and(|o| o.success());
    let ssh_text: Option<String> = if ssh_ok {
        ssh_run.map(|o| prefer_stdout(o.stdout, o.stderr))
    } else {
        None
    };
    let result = match (&ssh_found, &ssh_text) {
        (Some(path), Some(text)) if !first_line(text).is_empty() => {
            check(30, name, Category::HostTools, Severity::Recommended)
                .pass(format!("{} {}", path.display(), first_line(text)))
        }
        (Some(_), _) => check(30, name, Category::HostTools, Severity::Recommended).fail(
            "ssh -V did not exit 0",
            "ssh is on PATH but does not run.",
            "Reinstall OpenSSH and test it by hand with ssh -V.",
        ),
        _ => check(30, name, Category::HostTools, Severity::Recommended).fail(
            "SSH client not installed. Install OpenSSH: Ubuntu: sudo apt install openssh-client, macOS: included by default",
            "The qemu deploy, test and shell steps cannot run without it.",
            "Ubuntu: sudo apt install openssh-client | macOS: included by default",
        ),
    };
    out.push(result.took(ssh_started));

    let name = "SCP is available";
    out.push(match host.find("scp") {
        Some(path) => check(31, name, Category::HostTools, Severity::Recommended)
            .pass(path.display().to_string()),
        None => check(31, name, Category::HostTools, Severity::Recommended).fail(
            "scp not found",
            "File transfer to the QNX guest needs scp.",
            "Ubuntu: sudo apt install openssh-client",
        ),
    });

    let name = "Git is installed (2.40+)";
    let git = host.find("git");
    let git_started = std::time::Instant::now();
    let git_run = match &git {
        Some(path) => host.command_output(path, &["--version"]).await.ok(),
        None => None,
    };
    let git_text: Option<String> = match &git_run {
        Some(o) if o.success() => Some(prefer_stdout(o.stdout.clone(), o.stderr.clone())),
        _ => None,
    };
    let git_fail = "Git not found or version too old. Install git 2.40+: Ubuntu: sudo apt install git, macOS: brew install git";
    let result = match (&git, &git_text, &git_run) {
        (Some(_), Some(text), _) => match super::super::host::parse_version(text) {
            Some(found) if version_at_least(found, MIN_GIT) => {
                check(32, name, Category::HostTools, Severity::Required)
                    .pass(format!("git {}", version_text(found)))
                    .with_value(version_text(found))
            }
            Some(_) => check(32, name, Category::HostTools, Severity::Required).fail(
                git_fail,
                "The patch and branch commands need a current git.",
                "Ubuntu: sudo apt install git | macOS: brew install git",
            ),
            None => check(32, name, Category::HostTools, Severity::Required).warn(
                "Could not parse the git version",
                "The check cannot confirm the minimum version.",
                "Run git --version by hand.",
            ),
        },
        (Some(_), None, Some(_)) => check(32, name, Category::HostTools, Severity::Required).fail(
            "git --version did not exit 0",
            "git is on PATH but does not run.",
            "Reinstall git and test it by hand with --version.",
        ),
        _ => check(32, name, Category::HostTools, Severity::Required).fail(
            git_fail,
            "Clone, branch, commit and patch generation all need git.",
            "Ubuntu: sudo apt install git | macOS: brew install git",
        ),
    };
    out.push(result.took(git_started));

    let name = "CMake is available (3.21+)";
    let cmake = host.find("cmake");
    let cmake_started = std::time::Instant::now();
    let cmake_run = match &cmake {
        Some(path) => host.command_output(path, &["--version"]).await.ok(),
        None => None,
    };
    let cmake_text: Option<String> = match &cmake_run {
        Some(o) if o.success() => Some(prefer_stdout(o.stdout.clone(), o.stderr.clone())),
        _ => None,
    };
    let cmake_fail = "CMake not found or version too old. Install CMake 3.21+: pip install cmake or sudo apt install cmake";
    let result = match (&cmake, &cmake_text, &cmake_run) {
        (Some(_), Some(text), _) => match super::super::host::parse_version(text) {
            Some(found) if version_at_least(found, MIN_CMAKE) => {
                check(33, name, Category::HostTools, Severity::Recommended)
                    .pass(format!("cmake {}", version_text(found)))
                    .with_value(version_text(found))
            }
            Some(_) => check(33, name, Category::HostTools, Severity::Recommended).fail(
                cmake_fail,
                "CMake needs 3.21+ for reliable QNX toolchain files.",
                "pip install cmake or sudo apt install cmake",
            ),
            None => check(33, name, Category::HostTools, Severity::Recommended).warn(
                "Could not parse the CMake version",
                "The check cannot confirm the minimum version.",
                "Run cmake --version by hand.",
            ),
        },
        (Some(_), None, Some(_)) => check(33, name, Category::HostTools, Severity::Recommended)
            .fail(
                "cmake --version did not exit 0",
                "cmake is on PATH but does not run.",
                "Reinstall CMake and test it by hand with --version.",
            ),
        _ => check(33, name, Category::HostTools, Severity::Recommended).fail(
            cmake_fail,
            "Most Linux projects use CMake, so the porter cannot handle them without it.",
            "pip install cmake or sudo apt install cmake",
        ),
    };
    out.push(result.took(cmake_started));

    let name = "make is available";
    out.push(match host.find("make") {
        Some(path) => check(34, name, Category::HostTools, Severity::Recommended)
            .pass(path.display().to_string()),
        None => check(34, name, Category::HostTools, Severity::Recommended).warn(
            "make not found",
            "Plain Makefile projects cannot be built without it.",
            "Ubuntu: sudo apt install build-essential | macOS: xcode-select --install",
        ),
    });

    let name = "Python 3.10+ is available";
    let python = host.find("python3");
    // The Windows Store alias prints a notice instead of a version.
    let store_stub = python
        .as_ref()
        .map(|path| path.to_string_lossy().contains("WindowsApps"))
        .unwrap_or(false);
    let python_started = std::time::Instant::now();
    let python_run = match &python {
        Some(path) => host.command_output(path, &["--version"]).await.ok(),
        None => None,
    };
    let python_text: Option<String> = match &python_run {
        Some(o) if o.success() => Some(prefer_stdout(o.stdout.clone(), o.stderr.clone())),
        _ => None,
    };
    let result = match (&python, &python_text, &python_run) {
        _ if store_stub => check(35, name, Category::HostTools, Severity::Optional).info(
            "python3 is the Microsoft Store alias, not a real Python; only helper scripts need it",
        ),
        (Some(_), Some(text), _) => match super::super::host::parse_version(text) {
            Some(found) if version_at_least(found, MIN_PYTHON) => {
                check(35, name, Category::HostTools, Severity::Optional)
                    .pass(format!("python {}", version_text(found)))
                    .with_value(version_text(found))
            }
            Some(found) => check(35, name, Category::HostTools, Severity::Optional).warn(
                format!(
                    "python {} is older than {}",
                    version_text(found),
                    version_text(MIN_PYTHON)
                ),
                "Only helper scripts and the codelab use Python.",
                "Install Python 3.10+ if you want those scripts.",
            ),
            None => check(35, name, Category::HostTools, Severity::Optional).warn(
                "Could not parse the Python version",
                "Optional helper scripts only.",
                "Run python3 --version by hand.",
            ),
        },
        (Some(_), None, Some(_)) => check(35, name, Category::HostTools, Severity::Optional).warn(
            "python3 --version did not exit 0",
            "python3 is on PATH but does not run; only helper scripts need it.",
            "Run python3 --version by hand.",
        ),
        _ => check(35, name, Category::HostTools, Severity::Optional)
            .info("python3 not found; the core tool does not need Python"),
    };
    out.push(result.took(python_started));

    out
}
