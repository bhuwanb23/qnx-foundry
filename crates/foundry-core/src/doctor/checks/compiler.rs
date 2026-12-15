//! Category 3: the QNX compiler (checks 11-15).
//!
//! Reads facts from [`Host`]; `super::super` (doctor) handles skipping and timing.

use std::path::Path;

use super::super::host::Host;
use crate::proc::CommandSpec;

use super::super::host::version_text;
use super::super::{Category, CheckResult, Severity};
use super::common::{check, prefer_stdout, qcc_path, qpp_path, summarize, temp_workspace};

/// Category 3: the QNX compiler (checks 11-15).
pub async fn compiler(host: &Host) -> Vec<CheckResult> {
    let mut out = Vec::new();
    let qcc = qcc_path(host);
    let found = qcc
        .as_ref()
        .filter(|path| host.is_executable(path))
        .cloned();

    out.push(match &found {
        Some(path) => check(
            11,
            "qcc binary exists",
            Category::Compiler,
            Severity::Required,
        )
        .pass(path.display().to_string()),
        None => check(
            11,
            "qcc binary exists",
            Category::Compiler,
            Severity::Required,
        )
        .fail(
            format!(
                "qcc not found at $QNX_HOST/usr/bin/qcc ({})",
                qcc.map(|p| p.display().to_string())
                    .unwrap_or_else(|| "QNX_HOST is not set".into())
            ),
            "The QNX C compiler ships with SDP 8.0; without it nothing compiles.",
            "Verify SDP 8.0 is installed and $QNX_HOST points at its host tree.",
        ),
    });

    let version_started = std::time::Instant::now();
    let version_output = match &found {
        Some(qcc) => host.command_output(qcc, &["--version"]).await.ok(),
        None => None,
    };
    // Check 12 passes only on exit code 0 and a readable version
    // number (spec 2.5.3). Checks 13 and 14 may run only then.
    let qcc_version: Option<String> = version_output.as_ref().and_then(|out| {
        if !out.success() {
            return None;
        }
        let text = prefer_stdout(out.stdout.clone(), out.stderr.clone());
        super::super::host::parse_version(&text).map(version_text)
    });
    let result = match (&found, &version_output) {
        (Some(_), Some(out)) if out.success() => match qcc_version.clone() {
            Some(shown) => check(
                12,
                "qcc --version works",
                Category::Compiler,
                Severity::Required,
            )
            .pass(format!("qcc {shown}"))
            .with_value(&shown),
            None => check(
                12,
                "qcc --version works",
                Category::Compiler,
                Severity::Required,
            )
            .fail(
                "qcc --version printed no readable version number",
                format!(
                    "The output was: {}",
                    summarize(&prefer_stdout(out.stdout.clone(), out.stderr.clone()))
                ),
                "Run qcc --version by hand. If it fails, reinstall SDP 8.0.",
            ),
        },
        (Some(qcc), Some(out)) => check(
            12,
            "qcc --version works",
            Category::Compiler,
            Severity::Required,
        )
        .fail(
            format!(
                "qcc --version failed (exit {}) - {}",
                out.exit_label(),
                qcc.display()
            ),
            "A broken qcc usually means a corrupted SDP or a missing shared library. This may indicate a corrupted SDP installation or a missing shared library dependency.",
            "Run qcc --version by hand and reinstall SDP 8.0 if it fails.",
        ),
        (Some(qcc), None) => check(
            12,
            "qcc --version works",
            Category::Compiler,
            Severity::Required,
        )
        .fail(
            format!("{} exists but did not run", qcc.display()),
            "A broken qcc usually means a corrupted SDP or a missing shared library.",
            "Run qcc --version by hand and reinstall SDP 8.0 if it fails.",
        ),
        (None, _) => check(
            12,
            "qcc --version works",
            Category::Compiler,
            Severity::Required,
        )
        .skip("requires the qcc binary"),
    };
    out.push(result.took(version_started));

    out.push(match (&found, &qcc_version) {
        (Some(qcc), Some(_)) => {
            compile_check(host, qcc, "x86_64", "-Vgcc_ntox86_64", 13, true).await
        }
        _ => check(
            13,
            "qcc compiles a C program (x86_64)",
            Category::Compiler,
            Severity::Required,
        )
        .skip("requires a working qcc"),
    });

    out.push(match (&found, &qcc_version) {
        (Some(qcc), Some(_)) => {
            compile_check(host, qcc, "aarch64le", "-Vgcc_ntoaarch64le", 14, false).await
        }
        _ => check(
            14,
            "qcc compiles a C program (aarch64)",
            Category::Compiler,
            Severity::Recommended,
        )
        .skip("requires a working qcc"),
    });

    // Spec 2.5.6: q++ at $QNX_HOST/usr/bin/q++ only, exit code 0.
    let qpp_expected = qpp_path(host);
    let qpp = qpp_expected
        .as_ref()
        .filter(|path| host.is_executable(path))
        .cloned();
    let qpp_started = std::time::Instant::now();
    let result = match qpp {
        Some(path) => {
            let out = host.command_output(&path, &["--version"]).await.ok();
            let name = "q++ (C++ compiler) is available";
            match out {
                Some(out) if out.success() => {
                    check(15, name, Category::Compiler, Severity::Recommended)
                        .pass(path.display().to_string())
                }
                Some(out) => check(15, name, Category::Compiler, Severity::Recommended).warn(
                    format!("q++ --version failed (exit {})", out.exit_label()),
                    "C++ projects cannot be ported without a working q++.",
                    "Reinstall SDP 8.0 with the C++ component.",
                ),
                None => check(15, name, Category::Compiler, Severity::Recommended).warn(
                    format!("{} did not answer --version", path.display()),
                    "C++ projects cannot be ported without a working q++.",
                    "Reinstall SDP 8.0 with the C++ component.",
                ),
            }
        }
        None => check(
            15,
            "q++ (C++ compiler) is available",
            Category::Compiler,
            Severity::Recommended,
        )
        .fail(
            format!(
                "q++ not found at $QNX_HOST/usr/bin/q++ ({})",
                qpp_expected
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "QNX_HOST is not set".into())
            ),
            "Most Linux projects to port are C++; without q++ the porter cannot handle them.",
            "Install SDP 8.0 with the C++ component, then source the environment script.",
        ),
    };
    out.push(result.took(qpp_started));

    out
}

async fn compile_check(
    host: &Host,
    qcc: &Path,
    arch: &str,
    target_flag: &str,
    id: u32,
    required: bool,
) -> CheckResult {
    let name = if required {
        "qcc compiles a C program (x86_64)"
    } else {
        "qcc compiles a C program (aarch64)"
    };
    let severity = if required {
        Severity::Required
    } else {
        Severity::Recommended
    };
    let started = std::time::Instant::now();
    let dir = match temp_workspace(arch) {
        Ok(dir) => dir,
        Err(err) => {
            return check(id, name, Category::Compiler, severity).warn(
                format!("could not create a temp directory: {err}"),
                "",
                "",
            )
        }
    };
    let source = dir.join("main.c");
    let binary = dir.join("hello");
    std::fs::write(&source, "int main(void){return 0;}\n").ok();

    let spec = CommandSpec::new(qcc)
        .arg(target_flag)
        .arg("-o")
        .arg_path(&binary)
        .arg_path(&source)
        .timeout_secs(15);
    let output = host.runner.run(&spec).await;
    let result = match output {
        Ok(out) if out.success() && binary.is_file() => {
            check(id, name, Category::Compiler, severity)
                .pass(format!("compiled for {arch} in {}ms", out.duration_ms))
        }
        Ok(out) => check(id, name, Category::Compiler, severity).fail(
            format!("qcc failed for {arch} (exit {})", out.exit_label()),
            format!(
                "The compiler ran but produced no binary. Captured stderr: {}",
                summarize(&out.stderr)
            ),
            "Check that the licence is valid and the sysroot is complete, then run the same command by hand.",
        ),
        Err(err) => check(id, name, Category::Compiler, severity).fail(
            format!("could not run qcc for {arch}: {err}"),
            "The compiler could not be started.",
            "Check the file permissions and reinstall SDP 8.0 if needed.",
        ),
    };
    let _ = std::fs::remove_dir_all(&dir);
    result.took(started)
}
