//! Category 4: QNX build utilities (checks 16-19).
//!
//! Reads facts from [`Host`]; `super::super` (doctor) handles skipping and timing.

use super::super::host::Host;
use super::super::{Category, CheckResult, Severity};
use super::common::{check, qnx_tool};

/// Category 4: QNX build utilities (checks 16-19).
pub async fn utilities(host: &Host) -> Vec<CheckResult> {
    let mut out = Vec::new();
    let name = "mkifs is available";
    let mkifs_started = std::time::Instant::now();
    let mkifs_result = match qnx_tool(host, "mkifs") {
        Some(path) => {
            // Spec 2.6.2: mkifs must answer --help or --version without crashing.
            let help = host.command_output(&path, &["--help"]).await.ok();
            let help_ok = help.as_ref().is_some_and(|out| out.success());
            if help_ok {
                check(16, name, Category::Utilities, Severity::Recommended)
                    .pass(path.display().to_string())
            } else {
                let version = host.command_output(&path, &["--version"]).await.ok();
                let version_ok = version.as_ref().is_some_and(|out| out.success());
                if version_ok {
                    check(16, name, Category::Utilities, Severity::Recommended)
                        .pass(path.display().to_string())
                } else {
                    check(16, name, Category::Utilities, Severity::Recommended).fail(
                        format!(
                            "mkifs at {} did not answer --help or --version",
                            path.display()
                        ),
                        "The buildfile linter and image analysis features require mkifs. It should be installed as part of QNX SDP 8.0.",
                        "Reinstall SDP 8.0, then source its environment script.",
                    )
                }
            }
        }
        None => check(16, name, Category::Utilities, Severity::Recommended).fail(
            "mkifs not found. The buildfile linter and image analysis features require mkifs",
            "It should be installed as part of QNX SDP 8.0.",
            "Install SDP 8.0, then check that $QNX_HOST/usr/bin is in PATH.",
        ),
    };
    out.push(mkifs_result.took(mkifs_started));

    let tools = ["ar", "objdump"];
    let mut missing = Vec::new();
    for prefix in ["ntox86_64", "ntoaarch64le"] {
        for tool in tools {
            let name = format!("{prefix}-{tool}");
            if qnx_tool(host, &name).is_none() {
                missing.push(name);
            }
        }
    }
    let name = "QNX binutils are available";
    out.push(if missing.is_empty() {
        check(17, name, Category::Utilities, Severity::Recommended)
            .pass("ntox86_64 and ntoaarch64le ar/objdump")
    } else {
        // Spec 2.6.3: fail, and name the missing tools. Severity stays
        // RECOMMENDED, so the verdict only drops to PARTIAL.
        check(17, name, Category::Utilities, Severity::Recommended).fail(
            format!("QNX binutils not found: {}", missing.join(", ")),
            "Static library builds require the QNX archiver.",
            "These tools should be in $QNX_HOST/usr/bin/. Reinstall SDP 8.0 if they are missing.",
        )
    });

    let name = "usemsg is available";
    out.push(match qnx_tool(host, "usemsg") {
        Some(path) => check(18, name, Category::Utilities, Severity::Optional)
            .pass(path.display().to_string()),
        None => check(18, name, Category::Utilities, Severity::Optional).warn(
            "usemsg not found",
            "Only the resmgr scaffold template uses it to embed usage messages.",
            "Optional; install the full SDP tool set if you want it.",
        ),
    });

    out.push(
        check(
            19,
            "QNX runtime tools are target-side only",
            Category::Utilities,
            Severity::Optional,
        )
        .info("pidin and other QNX runtime utilities are target-side tools — they run on QNX, not on the host"),
    );

    out
}
