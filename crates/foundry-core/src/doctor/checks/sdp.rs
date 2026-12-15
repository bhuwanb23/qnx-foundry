//! Category 2: QNX SDP 8.0 installation (checks 7-10).
//!
//! Reads facts from [`Host`]; `super::super` (doctor) handles skipping and timing.

use super::super::host::Host;
use super::super::{Category, CheckResult, Severity};
use super::common::check;
use super::{QNX_HEADERS, QNX_LIBS};
use std::path::{Path, PathBuf};

/// Category 2: SDP 8.0 installation (checks 7-10).
pub async fn sdp(host: &Host) -> Vec<CheckResult> {
    let mut out = Vec::new();

    let found =
        crate::sdp::find_sdp_version(host.qnx_host().as_deref(), host.qnx_target().as_deref());
    out.push(match found {
        Some((root, version)) if crate::sdp::is_sdp_8(&version) => check(
            7,
            "QNX SDP version is 8.0",
            Category::Sdp,
            Severity::Required,
        )
        .pass(format!("SDP {version} at {}", root.display()))
        .with_value(&version),
        Some((root, version)) => check(
            7,
            "QNX SDP version is 8.0",
            Category::Sdp,
            Severity::Required,
        )
        .fail(
            format!("QNX SDP version {version} is installed at {}", root.display()),
            "QNX Foundry requires SDP 8.0: earlier versions have different headers, libraries and binary formats.",
            "Install SDP 8.0 from the QNX developer portal and source its environment script.",
        ),
        None => {
            let name = "QNX SDP version is 8.0";
            match host.qnx_host() {
                Some(_) => check(7, name, Category::Sdp, Severity::Required).fail(
                    "No SDP version file found",
                    "The SDP installer writes version.xml or version.info in the SDP root. Without it the version cannot be confirmed as 8.0, and 7.x and 6.x are not supported.",
                    "Reinstall QNX SDP 8.0, then source its qnxsdp-env.sh in a new shell.",
                ),
                None => check(7, name, Category::Sdp, Severity::Required)
                    .skip("requires QNX_HOST to be set"),
            }
        }
    });

    out.push(match host.qnx_target() {
        Some(target) => {
            let missing: Vec<&str> = QNX_HEADERS
                .iter()
                .copied()
                .filter(|header| !header_exists(&target, header))
                .collect();
            if missing.is_empty() {
                check(
                    8,
                    "QNX target headers are present",
                    Category::Sdp,
                    Severity::Required,
                )
                .pass(format!("{} headers found", QNX_HEADERS.len()))
            } else {
                check(
                    8,
                    "QNX target headers are present",
                    Category::Sdp,
                    Severity::Required,
                )
                .fail(
                    format!("Missing headers: {}", missing.join(", ")),
                    "The target sysroot appears incomplete, so compilation will fail.",
                    "Reinstall QNX SDP 8.0 with the target component selected.",
                )
            }
        }
        None => check(
            8,
            "QNX target headers are present",
            Category::Sdp,
            Severity::Required,
        )
        .skip("requires QNX_TARGET"),
    });

    out.push(match host.qnx_target() {
        Some(target) => {
            let arches = arch_dirs(&target);
            if arches.is_empty() {
                check(
                    9,
                    "QNX target libraries are present",
                    Category::Sdp,
                    Severity::Required,
                )
                .fail(
                    "No x86_64 or aarch64le directory under QNX_TARGET",
                    "The sysroot has no target architecture directory.",
                    "Reinstall SDP 8.0 and select at least one target.",
                )
            } else {
                let mut missing = Vec::new();
                for (arch, dir) in &arches {
                    for lib in QNX_LIBS {
                        if !lib_file_exists(dir, lib) {
                            missing.push(format!("{arch}/lib/{lib}"));
                        }
                    }
                }
                if missing.is_empty() {
                    check(
                        9,
                        "QNX target libraries are present",
                        Category::Sdp,
                        Severity::Required,
                    )
                    .pass(format!(
                        "{} found in {} target(s)",
                        QNX_LIBS.len(),
                        arches.len()
                    ))
                } else {
                    check(
                        9,
                        "QNX target libraries are present",
                        Category::Sdp,
                        Severity::Required,
                    )
                    .fail(
                        format!("Missing: {}", missing.join(", ")),
                        "Linking will fail without libc, libsocket and libm for the target.",
                        "Reinstall SDP 8.0; the installation looks incomplete.",
                    )
                }
            }
        }
        None => check(
            9,
            "QNX target libraries are present",
            Category::Sdp,
            Severity::Required,
        )
        .skip("requires QNX_TARGET"),
    });

    out.push(match host.qnx_target() {
        Some(target) => {
            let have_x86 = target.join("x86_64").is_dir();
            let have_arm = target.join("aarch64le").is_dir();
            let name = "Both SDP targets are installed";
            match (have_x86, have_arm) {
                (true, true) => check(10, name, Category::Sdp, Severity::Recommended)
                    .pass("x86_64 and aarch64le"),
                (false, true) => check(10, name, Category::Sdp, Severity::Recommended).warn(
                    "Only the aarch64le target is installed",
                    "x86_64 QEMU images cannot be built without the x86_64 target.",
                    "Add the x86_64 target in the SDP installer.",
                ),
                (true, false) => check(10, name, Category::Sdp, Severity::Recommended).warn(
                    "Only the x86_64 target is installed",
                    "aarch64 builds and QEMU tests need the aarch64le target.",
                    "Add the aarch64le target in the SDP installer.",
                ),
                (false, false) => check(10, name, Category::Sdp, Severity::Recommended).warn(
                    "Neither target directory exists",
                    "Expected QNX_TARGET/x86_64 and QNX_TARGET/aarch64le.",
                    "Check that QNX_TARGET points at the sysroot, not the SDP root.",
                ),
            }
        }
        None => check(
            10,
            "Both SDP targets are installed",
            Category::Sdp,
            Severity::Recommended,
        )
        .skip("requires QNX_TARGET"),
    });

    out
}

/// A library lives at `$QNX_TARGET/<arch>/lib/<name>` (spec 2.4.4).
/// Some installs also mirror it at the `<arch>` root, so accept both.
fn lib_file_exists(arch_dir: &Path, lib: &str) -> bool {
    arch_dir.join("lib").join(lib).is_file() || arch_dir.join(lib).is_file()
}

fn arch_dirs(target: &Path) -> Vec<(String, PathBuf)> {
    ["x86_64", "aarch64le"]
        .iter()
        .filter_map(|arch| {
            let dir = target.join(arch);
            dir.is_dir().then(|| (arch.to_string(), dir))
        })
        .collect()
}

fn header_exists(target: &Path, header: &str) -> bool {
    let candidates = [
        target.join("usr/include"),
        target.join("x86_64").join("usr/include"),
        target.join("aarch64le").join("usr/include"),
    ];
    candidates.iter().any(|dir| dir.join(header).is_file())
}
