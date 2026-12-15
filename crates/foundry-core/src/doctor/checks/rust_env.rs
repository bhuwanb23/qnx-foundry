//! Category 5: Rust toolchain (checks 20-25).
//!
//! Reads facts from [`Host`]; `super::super` (doctor) handles skipping and timing.

use super::super::host::Host;
use crate::proc::CommandSpec;

use super::super::host::{version_at_least, version_text, MIN_RUST};
use super::super::{Category, CheckResult, Severity};
use super::common::{check, first_line, prefer_stdout, rustup_list_usable};

/// Category 5: Rust toolchain (checks 20-25).
pub async fn rust(host: &Host) -> Vec<CheckResult> {
    let mut out = Vec::new();
    let rustc = host.find("rustc");
    let cargo = host.find("cargo");
    let rustc_started = std::time::Instant::now();
    // Spec 2.7.2: both rustc --version and cargo --version must exit 0.
    // version_output hides exit codes, so use command_output here.
    let rustc_out = match &rustc {
        Some(path) => host.command_output(path, &["--version"]).await.ok(),
        None => None,
    };
    let cargo_out = match &cargo {
        Some(path) => host.command_output(path, &["--version"]).await.ok(),
        None => None,
    };
    let rustc_ok = rustc_out.as_ref().is_some_and(|o| o.success());
    let cargo_ok = cargo_out.as_ref().is_some_and(|o| o.success());
    let rustc_text: Option<String> = rustc_out.and_then(|o| {
        let text = if o.stdout.trim().is_empty() {
            o.stderr
        } else {
            o.stdout
        };
        text.lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_string)
    });
    let rustc_version: Option<String> = if rustc_ok { rustc_text.clone() } else { None };

    let name = "Rust is installed";
    let result = match (&rustc, &cargo) {
        (Some(_), Some(_)) if rustc_ok && cargo_ok => {
            let shown = rustc_text
                .as_deref()
                .and_then(super::super::host::parse_version)
                .map(version_text)
                .unwrap_or_else(|| rustc_text.clone().unwrap_or_default());
            check(20, name, Category::Rust, Severity::Required)
                .pass(format!("rustc {shown}"))
                .with_value(&shown)
        }
        (Some(_), Some(_)) => {
            let bad = if !rustc_ok && !cargo_ok {
                "rustc and cargo"
            } else if !rustc_ok {
                "rustc"
            } else {
                "cargo"
            };
            check(20, name, Category::Rust, Severity::Required).fail(
                format!("{bad} --version did not exit 0"),
                "QNX Foundry is a Rust program, so both are needed.",
                "Install Rust: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh",
            )
        }
        _ => check(20, name, Category::Rust, Severity::Required).fail(
            "Rust is not installed",
            "QNX Foundry is a Rust program, so rustc and cargo are needed.",
            "Install it via rustup: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh",
        ),
    };
    out.push(result.took(rustc_started));

    let name = "Rust version meets the minimum";
    out.push(match &rustc_version {
        Some(text) => match super::super::host::parse_version(text) {
            Some(found) if version_at_least(found, MIN_RUST) => {
                check(21, name, Category::Rust, Severity::Required).pass(format!(
                    "{} >= {}",
                    version_text(found),
                    version_text(MIN_RUST)
                ))
            }
            Some(found) => check(21, name, Category::Rust, Severity::Required).fail(
                format!(
                    "Rust {} is older than the minimum required version {}",
                    version_text(found),
                    version_text(MIN_RUST)
                ),
                "The workspace does not build with an older compiler.",
                "Run rustup update stable to upgrade.",
            ),
            None => check(21, name, Category::Rust, Severity::Required).warn(
                "Could not parse the rustc version",
                "The check cannot confirm the minimum version.",
                "Run rustc --version by hand.",
            ),
        },
        None => check(21, name, Category::Rust, Severity::Required)
            .skip("requires Rust to be installed"),
    });

    let rustup = host.find("rustup");
    let rustup_started = std::time::Instant::now();
    let rustup_ok = match &rustup {
        Some(path) => host.version_output(path, &["--version"]).await.is_ok(),
        None => false,
    };
    let name = "rustup is available";
    let result = if rustup_ok {
        check(22, name, Category::Rust, Severity::Recommended).pass(
            rustup
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
        )
    } else {
        check(22, name, Category::Rust, Severity::Recommended).warn(
            "rustup not found",
            "QNX Rust targets are installed with rustup; without it cross-compilation cannot be set up.",
            "Install rustup, then add the QNX targets.",
        )
    };
    out.push(result.took(rustup_started));

    let targets_started = std::time::Instant::now();
    let targets = match &rustup {
        Some(path) if rustup_ok => host
            .runner
            .run(
                &CommandSpec::new(path)
                    .args(["target", "list", "--installed"])
                    .timeout_secs(10),
            )
            .await
            .ok()
            .map(|out| prefer_stdout(out.stdout, out.stderr)),
        _ => None,
    };

    for (id, target, arch) in [
        (23, "x86_64-pc-nto-qnx800", "x86_64"),
        (24, "aarch64-unknown-nto-qnx800", "aarch64"),
    ] {
        let name: &'static str = match id {
            23 => "QNX x86_64 Rust target is installed",
            _ => "QNX aarch64 Rust target is installed",
        };
        let result = match &targets {
            Some(text) if text.contains(target) => {
                check(id, name, Category::Rust, Severity::Recommended).pass(target)
            }
            Some(text) if rustup_list_usable(text) => {
                check(id, name, Category::Rust, Severity::Recommended).warn(
                    format!("{target} is not installed"),
                    format!("Rust code for {arch} QNX needs this target."),
                    format!("Run: rustup target add {target}"),
                )
            }
            Some(text) => check(id, name, Category::Rust, Severity::Recommended).warn(
                "rustup could not list installed targets",
                format!(
                    "rustup printed repair messages instead of a list: {}",
                    first_line(text)
                ),
                "Repair the toolchain: rustup self update, then rustup update stable",
            ),
            None => check(id, name, Category::Rust, Severity::Recommended).skip("requires rustup"),
        };
        out.push(result.took(targets_started));
    }

    let components_started = std::time::Instant::now();
    let components = match &rustup {
        Some(path) if rustup_ok => host
            .runner
            .run(
                &CommandSpec::new(path)
                    .args(["component", "list", "--installed"])
                    .timeout_secs(10),
            )
            .await
            .ok()
            .map(|out| prefer_stdout(out.stdout, out.stderr)),
        _ => None,
    };
    let name = "clippy and rustfmt are installed";
    let result = match &components {
        Some(text) if !rustup_list_usable(text) => {
            check(25, name, Category::Rust, Severity::Optional).warn(
                "rustup could not list installed components",
                format!(
                    "rustup printed repair messages instead of a list: {}",
                    first_line(text)
                ),
                "Repair the toolchain: rustup self update, then rustup update stable",
            )
        }
        Some(text) => {
            let has_clippy = text.contains("clippy");
            let has_fmt = text.contains("rustfmt");
            if has_clippy && has_fmt {
                check(25, name, Category::Rust, Severity::Optional).pass("clippy and rustfmt")
            } else {
                check(25, name, Category::Rust, Severity::Optional).warn(
                    format!(
                        "missing: {}",
                        [
                            (!has_clippy).then_some("clippy"),
                            (!has_fmt).then_some("rustfmt")
                        ]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(", ")
                    ),
                    "Only needed to contribute to QNX Foundry itself.",
                    "Run: rustup component add clippy rustfmt",
                )
            }
        }
        None => check(25, name, Category::Rust, Severity::Optional).skip("requires rustup"),
    };
    out.push(result.took(components_started));

    out
}
