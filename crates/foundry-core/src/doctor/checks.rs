//! The 39 checks of `foundry doctor`.
//!
//! Each check reads facts from [`Host`] and returns one [`CheckResult`].
//! Order and grouping follow `docs/plan/phase_2.md`; the orchestrator in
//! [`super`] handles skipping and timing.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::proc::CommandSpec;

use super::host::{
    version_at_least, version_text, Host, Os, MIN_CMAKE, MIN_GIT, MIN_IMAGE_BYTES, MIN_PYTHON,
    MIN_QEMU, MIN_RUST,
};
use super::{Category, CheckResult, Severity};

/// QNX headers that every SDP 8.0 sysroot has.
pub const QNX_HEADERS: [&str; 4] = ["sys/neutrino.h", "sys/slog2.h", "hw/inout.h", "sys/iomsg.h"];

/// Libraries checked per architecture.
pub const QNX_LIBS: [&str; 3] = ["libc.so", "libsocket.so", "libm.so"];

fn check(id: u32, name: &'static str, category: Category, severity: Severity) -> CheckResult {
    CheckResult::new(id, name, category, severity)
}

fn qcc_path(host: &Host) -> Option<PathBuf> {
    host.qnx_host()
        .map(|root| root.join("usr").join("bin").join(executable("qcc")))
}

fn qpp_path(host: &Host) -> Option<PathBuf> {
    host.qnx_host()
        .map(|root| root.join("usr").join("bin").join(executable("q++")))
}

fn qnx_tool(host: &Host, tool: &str) -> Option<PathBuf> {
    let named = executable(tool);
    let local = host
        .qnx_host()
        .map(|root| root.join("usr").join("bin").join(&named));
    match local {
        Some(path) if host.is_executable(&path) => Some(path),
        _ => host.find(tool),
    }
}

fn executable(tool: &str) -> String {
    if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_string()
    }
}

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
        super::host::parse_version(&text).map(version_text)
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

/// Rustup writes repair notices to stderr; show them when stdout is empty.
fn prefer_stdout(stdout: String, stderr: String) -> String {
    if stdout.trim().is_empty() {
        stderr
    } else {
        stdout
    }
}

/// True when rustup printed a real list, not repair or sync messages.
fn rustup_list_usable(text: &str) -> bool {
    let lowered = text.to_lowercase();
    !text.trim().is_empty()
        && !lowered.contains("recovering")
        && !lowered.contains("syncing channel")
        && !lowered.contains("downloading")
}

fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("(no output)")
        .chars()
        .take(120)
        .collect()
}

fn summarize(text: &str) -> String {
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

fn temp_workspace(tag: &str) -> std::io::Result<PathBuf> {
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
                .and_then(super::host::parse_version)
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
        Some(text) => match super::host::parse_version(text) {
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

/// Category 6: QEMU (checks 26-29).
pub async fn qemu(host: &Host, configured_image: Option<&Path>) -> Vec<CheckResult> {
    let mut out = Vec::new();

    for (id, binary, arch) in [
        (26, "qemu-system-x86_64", "x86_64"),
        (27, "qemu-system-aarch64", "aarch64"),
    ] {
        let name: &'static str = if id == 26 {
            "QEMU x86_64 is installed"
        } else {
            "QEMU aarch64 is installed"
        };
        let started = std::time::Instant::now();
        let found = host.find(binary);
        let run = match &found {
            // Spec 2.8.2: `qemu-system-* --version`, 5s timeout (in
            // command_output). Need the exit code, so do not use
            // version_output here.
            Some(path) => host.command_output(path, &["--version"]).await.ok(),
            None => None,
        };
        let ok = run.as_ref().is_some_and(|o| o.success());
        let text: Option<String> = if ok {
            run.map(|o| {
                if o.stdout.trim().is_empty() {
                    o.stderr
                } else {
                    o.stdout
                }
            })
        } else {
            None
        };
        let install_package = if id == 26 {
            "qemu-system-x86"
        } else {
            "qemu-system-arm"
        };
        let result = match (&found, &text) {
            (Some(path), Some(text)) => {
                let parsed = super::host::parse_version(text);
                match parsed {
                    Some(found_version) if version_at_least(found_version, MIN_QEMU) => {
                        check(id, name, Category::Qemu, Severity::Recommended)
                            .pass(format!("{} {}", path.display(), version_text(found_version)))
                            .with_value(version_text(found_version))
                    }
                    Some(found_version) => check(id, name, Category::Qemu, Severity::Recommended)
                        .fail(
                            format!(
                                "QEMU {} is installed but QNX Foundry requires QEMU 7.0+. Upgrade QEMU.",
                                version_text(found_version)
                            ),
                            "Older QEMU versions miss options the manager uses.",
                            "Upgrade QEMU: Ubuntu: sudo apt install qemu-system-x86 qemu-system-arm | macOS: brew upgrade qemu",
                        ),
                    None => check(id, name, Category::Qemu, Severity::Recommended).warn(
                        format!("{} did not print a version", path.display()),
                        "The binary ran but the version could not be read.",
                        "Run it by hand with --version.",
                    ),
                }
            }
            (Some(path), None) => check(id, name, Category::Qemu, Severity::Recommended).fail(
                format!("{} --version did not exit 0", binary),
                format!("{} is on PATH but does not run:", path.display()),
                "Reinstall QEMU and test it by hand with --version.",
            ),
            _ => check(id, name, Category::Qemu, Severity::Recommended).fail(
                format!(
                    "QEMU {arch} not installed. Install it: Ubuntu: sudo apt install {install_package}, macOS: brew install qemu"
                ),
                format!("The qemu feature and the port auto-test need {arch} emulation."),
                format!("Ubuntu: sudo apt install {install_package} | macOS: brew install qemu"),
            ),
        };
        out.push(result.took(started));
    }

    let name = "KVM acceleration";
    out.push(match host.os {
        Os::Linux => {
            let dev = host.kvm_device.as_path();
            if !dev.exists() {
                check(28, name, Category::Qemu, Severity::Optional).warn(
                    "KVM is not available on this machine. QEMU will run without hardware acceleration \u{2014} QNX boot times may be very slow (5+ minutes). Enable KVM in BIOS/UEFI settings.",
                    "QEMU will run without hardware acceleration, so QNX boots can take minutes.",
                    "Enable KVM in BIOS/UEFI settings.",
                )
            } else {
                match std::fs::OpenOptions::new().read(true).write(true).open(dev) {
                    Ok(_) => check(28, name, Category::Qemu, Severity::Optional)
                        .pass("/dev/kvm is readable and writable"),
                    Err(_) => check(28, name, Category::Qemu, Severity::Optional).warn(
                        "/dev/kvm exists but you don't have permission. Add yourself to the kvm group: sudo usermod -aG kvm $USER (requires logout/login)",
                        "Without access, QEMU falls back to slow emulation.",
                        "Add yourself to the kvm group: sudo usermod -aG kvm $USER (requires logout/login)",
                    ),
                }
            }
        }
        Os::MacOs => check(28, name, Category::Qemu, Severity::Optional)
            .info("macOS uses Hypervisor.framework automatically; nothing to configure"),
        _ => check(28, name, Category::Qemu, Severity::Optional)
            .info("KVM is a Linux feature; this host uses software emulation"),
    });

    let name = "QNX disk image is available";
    out.push(match find_image(host, configured_image) {
        Some(path) => {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            if size >= MIN_IMAGE_BYTES {
                check(29, name, Category::Qemu, Severity::Optional).pass(format!(
                    "{} ({} MB)",
                    path.display(),
                    size / (1024 * 1024)
                ))
            } else {
                check(29, name, Category::Qemu, Severity::Optional).warn(
                    format!("{} is only {} bytes", path.display(), size),
                    "A bootable QNX image is several MB; this file is too small.",
                    "Set qemu.image in the config to a real QNX 8.0 image.",
                )
            }
        }
        None => check(29, name, Category::Qemu, Severity::Optional).info(
            "No QNX disk image found. The foundry qemu feature requires a QNX 8.0 bootable image. Configure its path with: foundry config set qemu.image_path <path>",
        ),
    });

    out
}

fn find_image(host: &Host, configured: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = configured {
        if path.is_file() {
            return Some(path.to_path_buf());
        }
    }
    let defaults = [
        host.home.join("qnx.img"),
        host.home.join("qnx").join("qnx800.qcow2"),
    ];
    if let Some(found) = defaults.iter().find(|path| path.is_file()) {
        return Some(found.clone());
    }
    let images = host.home.join(".qnx").join("images");
    let entries = std::fs::read_dir(images).ok()?;
    entries.flatten().map(|entry| entry.path()).find(|path| {
        path.is_file()
            && path
                .extension()
                .map(|ext| ext == "img" || ext == "qcow2")
                .unwrap_or(false)
    })
}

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
        (Some(_), Some(text), _) => match super::host::parse_version(text) {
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
        (Some(_), Some(text), _) => match super::host::parse_version(text) {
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
        (Some(_), Some(text), _) => match super::host::parse_version(text) {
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

/// Category 8: system resources (checks 36-37).
pub async fn resources(host: &Host) -> Vec<CheckResult> {
    let mut out = Vec::new();
    let name = "Free disk space";
    let disk_started = std::time::Instant::now();
    let result = match host.free_disk_bytes().await {
        Some(bytes) => {
            let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
            if gb < 2.0 {
                check(36, name, Category::Resources, Severity::Recommended).fail(
                    format!("Only {gb:.1} GB free"),
                    "Builds, QEMU images and porting workspaces need several GB.",
                    "Free disk space before porting large projects.",
                )
            } else if gb < 5.0 {
                check(36, name, Category::Resources, Severity::Recommended).warn(
                    format!("{gb:.1} GB free"),
                    "This is enough for basic use but tight for heavy porting work.",
                    "Aim for at least 5 GB free.",
                )
            } else {
                check(36, name, Category::Resources, Severity::Recommended)
                    .pass(format!("{gb:.1} GB free"))
            }
        }
        None => check(36, name, Category::Resources, Severity::Recommended).warn(
            "Could not read free disk space",
            "",
            "Check quotas or run df by hand.",
        ),
    };
    out.push(result.took(disk_started));

    let name = "System memory";
    let ram_started = std::time::Instant::now();
    let result = match host.total_ram_bytes().await {
        Some(bytes) => {
            let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
            check(37, name, Category::Resources, Severity::Optional)
                .info(format!("{gb:.0} GB total"))
        }
        None => check(37, name, Category::Resources, Severity::Optional)
            .info("Memory size could not be read on this OS"),
    };
    out.push(result.took(ram_started));

    out
}

/// Category 9: network (checks 38-39).
pub async fn network(host: &Host) -> Vec<CheckResult> {
    let mut out = Vec::new();
    if !host.network {
        for (id, name, category, severity) in [
            (
                38,
                "QNX licence server is reachable",
                Category::Network,
                Severity::Recommended,
            ),
            (
                39,
                "GitHub is reachable",
                Category::Network,
                Severity::Optional,
            ),
        ] {
            out.push(check(id, name, category, severity).skip("network checks were turned off"));
        }
        return out;
    }

    let timeout = Duration::from_secs(3);
    let licence_started = std::time::Instant::now();
    let reachable = host.tcp_reachable("licensing.qnx.com", 443, timeout).await
        || host.tcp_reachable("qnx.com", 443, timeout).await;
    let name = "QNX licence server is reachable";
    let result = if reachable {
        check(38, name, Category::Network, Severity::Recommended).pass("TCP 443 answered")
    } else {
        check(38, name, Category::Network, Severity::Recommended).warn(
            "The QNX licence server did not answer within 3s",
            "qcc may fail to start when it cannot reach the licence server.",
            "Check the network or firewall; corporate networks must allow outbound reach to QNX.",
        )
    };
    out.push(result.took(licence_started));

    let name = "GitHub is reachable";
    let github_started = std::time::Instant::now();
    let github = host.tcp_reachable("github.com", 443, timeout).await;
    let result = if github {
        check(39, name, Category::Network, Severity::Optional).pass("TCP 443 answered")
    } else {
        check(39, name, Category::Network, Severity::Optional).info(
            "GitHub is not reachable; foundry port cannot clone (expected in air-gapped setups)",
        )
    };
    out.push(result.took(github_started));

    out
}
