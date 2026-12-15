//! Category 8: system resources (checks 36-37).
//!
//! Phase 2.10: disk space on the home volume and total RAM.
//! Reads facts from [`Host`]; `super::super` (doctor) handles skipping and timing.

use super::super::host::Host;
use super::super::{Category, CheckResult, Severity};
use super::common::check;

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// Category 8: system resources (checks 36-37).
pub async fn resources(host: &Host) -> Vec<CheckResult> {
    let mut out = Vec::new();

    let name = "Free disk space";
    let disk_started = std::time::Instant::now();
    let result = match host.free_disk_bytes().await {
        Some(bytes) => {
            let gb = bytes as f64 / GIB;
            if gb < 2.0 {
                check(36, name, Category::Resources, Severity::Recommended)
                    .fail(
                        format!(
                            "Only {gb:.1}GB of disk space is free. QNX builds, QEMU images, and porting workspaces require at least 5GB. Free up disk space before proceeding."
                        ),
                        "A single QNX compilation can easily use 1GB in temp files.",
                        "Free up disk space before proceeding.",
                    )
                    .with_value(format!("{gb:.1}"))
            } else if gb <= 5.0 {
                check(36, name, Category::Resources, Severity::Recommended)
                    .warn(
                        format!("{gb:.1} GB free"),
                        "Enough for basic use but tight for heavy porting work.",
                        "Aim for more than 5 GB free.",
                    )
                    .with_value(format!("{gb:.1}"))
            } else {
                check(36, name, Category::Resources, Severity::Recommended)
                    .pass(format!("{gb:.1} GB free"))
                    .with_value(format!("{gb:.1}"))
            }
        }
        None => check(36, name, Category::Resources, Severity::Recommended).warn(
            "Could not read free disk space",
            "The home volume could not be measured on this OS.",
            "Check quotas or run df by hand.",
        ),
    };
    out.push(result.took(disk_started));

    // Check 37 is a note only: RAM is not something the user can easily change.
    let name = "System memory";
    let ram_started = std::time::Instant::now();
    let result = match host.total_ram_bytes().await {
        Some(bytes) => {
            let gb = bytes as f64 / GIB;
            check(37, name, Category::Resources, Severity::Optional)
                .info(format!(
                    "System RAM: {gb:.0}GB — QEMU will be allocated 2GB (configurable)"
                ))
                .with_value(format!("{gb:.0}"))
        }
        None => check(37, name, Category::Resources, Severity::Optional)
            .info("Memory size could not be read on this OS"),
    };
    out.push(result.took(ram_started));

    out
}
