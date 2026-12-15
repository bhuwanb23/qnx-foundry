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

    let found = sdp_version_file(host);
    out.push(match found {
        Some((root, version)) if is_sdp_8(&version) => check(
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

/// Finds the SDP version file. The spec puts it in the SDP root, two
/// levels above `QNX_HOST` (and symmetrically above `QNX_TARGET`).
/// Some Windows installs place it one level up, or in the host or
/// target root itself, so every candidate root is probed; the first
/// directory that holds a version file wins.
fn sdp_version_file(host: &Host) -> Option<(PathBuf, String)> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push = |path: Option<PathBuf>| {
        if let Some(p) = path {
            if !roots.contains(&p) {
                roots.push(p);
            }
        }
    };
    for base in [host.qnx_host(), host.qnx_target()] {
        if let Some(base) = &base {
            push(
                base.parent()
                    .and_then(|p| p.parent())
                    .map(Path::to_path_buf),
            );
            push(base.parent().map(Path::to_path_buf));
            push(Some(base.clone()));
        }
    }
    for root in roots {
        if let Some(version) = read_sdp_version(&root) {
            return Some((root, version));
        }
    }
    None
}

/// Reads the first `version*` file in the SDP root.
fn read_sdp_version(root: &Path) -> Option<String> {
    let names = ["version.xml", "version.info", "version.txt", ".version"];
    for name in names {
        if let Ok(text) = std::fs::read_to_string(root.join(name)) {
            if let Some(version) = first_version(&text) {
                return Some(version);
            }
        }
    }
    None
}

fn first_version(text: &str) -> Option<String> {
    // An XML declaration starts with version="1.0"; that is the XML
    // version, not the SDP version. Remove it before we scan.
    let text = strip_xml_declaration(text);
    if let Some(version) = marked_version(text) {
        return Some(version);
    }
    text.split(|c: char| c == '"' || c == '\'' || c.is_whitespace() || c == '>' || c == '<')
        .map(str::trim)
        .find(|token| is_version_token(token))
        .map(str::to_string)
}

/// Removes a leading `<?xml ... ?>` declaration, if present.
fn strip_xml_declaration(text: &str) -> &str {
    let trimmed = text.trim_start();
    if trimmed.starts_with("<?xml") {
        if let Some(end) = trimmed.find(" ?>").or_else(|| trimmed.find("? >")) {
            return &trimmed[end + 3..];
        }
        if let Some(end) = trimmed.find("?>") {
            return &trimmed[end + 2..];
        }
    }
    text
}

/// Reads a version that sits next to an explicit `version` marker:
/// `<version>8.0.1</version>`, `version="8.0.1"`, `version: 8.0.1`.
fn marked_version(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    for marker in ["<version>", "version=", "version:", "version "] {
        if let Some(pos) = lower.find(marker) {
            let rest = &text[pos + marker.len()..];
            let token: String = rest
                .trim_start_matches(['"', '\'', ' ', '\t'])
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            let token = token.trim_end_matches('.');
            if is_version_token(token) {
                return Some(token.to_string());
            }
        }
    }
    None
}

/// A token such as `8`, `8.0` or `8.0.1`: digit groups, short.
fn is_version_token(token: &str) -> bool {
    let mut parts = token.split('.');
    let major = parts.next().unwrap_or("");
    let minor = parts.next().unwrap_or("");
    !major.is_empty()
        && major.chars().all(|c| c.is_ascii_digit())
        && !minor.is_empty()
        && minor.chars().all(|c| c.is_ascii_digit())
        && token.len() <= 12
}

/// Spec 2.4.2: major version 8 and minor version 0.
fn is_sdp_8(version: &str) -> bool {
    let mut parts = version.split('.');
    parts.next() == Some("8") && parts.next() == Some("0")
}
