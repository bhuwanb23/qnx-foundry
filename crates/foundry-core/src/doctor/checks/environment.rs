//! Layer 1: environment variables (checks 1-6), split from checks.rs.
//!
//! Reads facts from [`Host`]; `super::super` (doctor) handles skipping and timing.

use std::path::{Path, PathBuf};

use super::super::host::Host;
use super::super::{Category, CheckResult, Severity};
use super::common::check;

/// Layer 1: environment variables (checks 1-6).
pub async fn environment(host: &Host) -> Vec<CheckResult> {
    let mut out = Vec::new();

    let host_var = host.var("QNX_HOST").map(str::to_string);
    out.push(match &host_var {
        Some(value) => check(
            1,
            "QNX_HOST is set",
            Category::Environment,
            Severity::Required,
        )
        .pass(format!("QNX_HOST={value}")),
        None => check(
            1,
            "QNX_HOST is set",
            Category::Environment,
            Severity::Required,
        )
        .fail(
            "QNX_HOST is not set",
            "QNX_HOST points to the QNX host tools directory and is required for all compilation.",
            "Source the QNX environment script: source <sdp-install-path>/qnxsdp-env.sh",
        ),
    });

    let target_var = host.var("QNX_TARGET").map(str::to_string);
    out.push(match &target_var {
        Some(value) => check(
            2,
            "QNX_TARGET is set",
            Category::Environment,
            Severity::Required,
        )
        .pass(format!("QNX_TARGET={value}")),
        None => check(
            2,
            "QNX_TARGET is set",
            Category::Environment,
            Severity::Required,
        )
        .fail(
            "QNX_TARGET is not set",
            "QNX_TARGET points to the QNX target sysroot and is required to find headers and libraries.",
            "The same script sets both: source <sdp-install-path>/qnxsdp-env.sh",
        ),
    });

    out.push(match host.qnx_host() {
        Some(path) if path.is_dir() => check(
            3,
            "QNX_HOST points to a directory",
            Category::Environment,
            Severity::Required,
        )
        .pass(path.display().to_string()),
        Some(path) => check(
            3,
            "QNX_HOST points to a directory",
            Category::Environment,
            Severity::Required,
        )
        .fail(
            format!("QNX_HOST is set to {} but that directory does not exist", path.display()),
            "Either QNX SDP is not installed at that path, or the variable points to the wrong place.",
            "Reinstall SDP 8.0, then source its qnxsdp-env.sh again in a new shell.",
        ),
        None => check(
            3,
            "QNX_HOST points to a directory",
            Category::Environment,
            Severity::Required,
        )
        .skip("requires QNX_HOST to be set"),
    });

    out.push(match host.qnx_target() {
        Some(path) if path.is_dir() => check(
            4,
            "QNX_TARGET points to a directory",
            Category::Environment,
            Severity::Required,
        )
        .pass(path.display().to_string()),
        Some(path) => check(
            4,
            "QNX_TARGET points to a directory",
            Category::Environment,
            Severity::Required,
        )
        .fail(
            format!(
                "QNX_TARGET is set to {} but that directory does not exist",
                path.display()
            ),
            "The sysroot holds the QNX headers and libraries for the target.",
            "Check the value, or source the SDP environment script again.",
        ),
        None => check(
            4,
            "QNX_TARGET points to a directory",
            Category::Environment,
            Severity::Required,
        )
        .skip("requires QNX_TARGET to be set"),
    });

    let expected_bin = host.qnx_host().map(|host| host.join("usr").join("bin"));
    out.push(match expected_bin {
        Some(bin) if path_has(&host.path_dirs, &bin) => check(
            5,
            "PATH contains the QNX bin directory",
            Category::Environment,
            Severity::Required,
        )
        .pass(bin.display().to_string()),
        Some(bin) => check(
            5,
            "PATH contains the QNX bin directory",
            Category::Environment,
            Severity::Required,
        )
        .fail(
            format!("{} is not in PATH", bin.display()),
            "Without this directory, qcc, mkifs and the other QNX tools are not found.",
            format!(
                "Add it: export PATH={}:$PATH (add the line to ~/.bashrc to keep it)",
                bin.display()
            ),
        ),
        None => check(
            5,
            "PATH contains the QNX bin directory",
            Category::Environment,
            Severity::Required,
        )
        .skip("requires QNX_HOST to be set"),
    });

    out.push(license_check(host));
    out
}

fn path_has(dirs: &[PathBuf], wanted: &Path) -> bool {
    let wanted = normalize(wanted);
    dirs.iter().any(|dir| normalize(dir) == wanted)
}

fn normalize(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let trimmed = text.trim_end_matches('/').to_string();
    if cfg!(windows) {
        trimmed.to_lowercase()
    } else {
        trimmed
    }
}

fn license_check(host: &Host) -> CheckResult {
    let name = "QNX licence file is present";
    if let Some(value) = host.var("QNX_LICENSE") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return check(6, name, Category::Environment, Severity::Required)
                .pass(path.display().to_string());
        }
    }
    let mut candidates = vec![host.home.join(".qnx").join("license").join("licenses")];
    if let Some(value) = host.var("QNX_LICENSE") {
        candidates.push(PathBuf::from(value));
    }
    if let Some(found) = candidates.iter().find(|path| has_license_file(path)) {
        return check(6, name, Category::Environment, Severity::Required)
            .pass(found.display().to_string());
    }
    check(6, name, Category::Environment, Severity::Required).fail(
        "No QNX licence file found",
        "qcc needs a licence to compile. Checked QNX_LICENSE and ~/.qnx/license/licenses.",
        "Register for a free QNX Everywhere licence: https://blackberry.qnx.com/en/forms/sdp8-community",
    )
}

fn has_license_file(path: &Path) -> bool {
    if path.is_file() {
        return path.extension().map(|e| e == "lic").unwrap_or(false);
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return false;
    };
    // One level only. A symlink loop must not hang doctor.
    entries.flatten().any(|entry| {
        let path = entry.path();
        path.is_file() && path.extension().map(|e| e == "lic").unwrap_or(false)
    })
}
