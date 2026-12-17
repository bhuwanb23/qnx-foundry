//! Category 6: QEMU (checks 26-29).
//!
//! Reads facts from [`Host`]; `super::super` (doctor) handles skipping and timing.

use super::super::host::{version_at_least, version_text, Host, Os, MIN_IMAGE_BYTES, MIN_QEMU};
use super::super::{Category, CheckResult, Severity};
use super::common::check;
use std::path::{Path, PathBuf};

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
                let parsed = super::super::host::parse_version(text);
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
        Os::MacOs => {
            // Spec 16.4.3: substitute an HVF availability probe for
            // the Linux KVM check. `sysctl kern.hv_support` prints
            // `kern.hv_support: 1` when Hypervisor.framework is
            // usable on this Mac. Probe failure (no sysctl, odd
            // output) degrades to the historical info note.
            let probe = match host.find("sysctl") {
                Some(sysctl) => host
                    .command_output(&sysctl, &["kern.hv_support"])
                    .await
                    .ok(),
                None => None,
            };
            let supported = match &probe {
                Some(out) if out.success() => parse_hv_support(&out.stdout),
                _ => None,
            };
            match supported {
                Some(true) => check(28, name, Category::Qemu, Severity::Optional)
                    .pass("Hypervisor.framework (HVF) is available (kern.hv_support = 1)"),
                Some(false) => check(28, name, Category::Qemu, Severity::Optional).warn(
                    "HVF is not available on this Mac (kern.hv_support = 0). QEMU will run without hardware acceleration \u{2014} QNX boot times may be very slow (5+ minutes).",
                    "Without HVF, QEMU falls back to slow emulation.",
                    "Use a Mac with Apple Silicon, or an Intel Mac with virtualization (VT-x) enabled.",
                ),
                None => check(28, name, Category::Qemu, Severity::Optional)
                    .info("macOS uses Hypervisor.framework automatically; could not probe kern.hv_support here"),
            }
        }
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

/// Parses `sysctl kern.hv_support` output (`kern.hv_support: 1`).
/// `None` when the value cannot be read.
pub fn parse_hv_support(stdout: &str) -> Option<bool> {
    let value = stdout.split('=').nth(1).or_else(|| stdout.split(':').nth(1))?;
    match value.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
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
