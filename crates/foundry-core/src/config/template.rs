//! The commented config template written by `foundry config init`.
//!
//! Every field is shown with its default value, commented out, so the
//! generated file is valid TOML that parses back to the defaults.

use std::path::Path;

use anyhow::{bail, Context, Result};

/// Commented TOML template. A test asserts that it parses to the defaults.
pub const CONFIG_TEMPLATE: &str = r#"# QNX Foundry configuration
# Every value below is optional. Delete the leading '# ' to set a value.
# Precedence: built-in defaults < this file < FOUNDRY_* environment
# variables < command line flags.
# Paths accept ~ and $VARIABLE expansion.

[qnx]
# Path to the QNX SDP 8.0 installation root.
# sdp_root = "/opt/qnx/800"
# Path to the QNX host tools (defaults to $QNX_HOST from your SDP env script).
# host_dir = "$QNX_HOST"
# Path to the QNX target sysroot (defaults to $QNX_TARGET).
# target_dir = "$QNX_TARGET"
# Path to your QNX licence file. Never commit this file.
# license_file = "~/.qnx/license"
# Default target architecture: "x86_64" or "aarch64".
# arch = "x86_64"
# Target variant; QNX 8.0 uses little-endian only.
# variant = "le"

[qemu]
# QEMU binaries, by name or absolute path.
# qemu_x86_64 = "qemu-system-x86_64"
# qemu_aarch64 = "qemu-system-aarch64"
# Default QNX disk image to boot.
# image = "~/qnx/images/qnx800.qcow2"
# RAM given to each instance, in MB.
# memory_mb = 2048
# Base SSH port. The manager picks the next free port from here.
# ssh_port = 2222
# Run without a graphical window.
# headless = true

[ssh]
# User account on the QNX guest.
# user = "root"
# Private key for SSH. Leave unset to use the default agent or key.
# key = "~/.ssh/id_ed25519"
# Connection timeout in seconds.
# connect_timeout_secs = 10
# Connection retries before giving up (command failures are never retried).
# retries = 3

[port]
# Maximum auto-fix iterations before the port loop stops.
# max_iterations = 8
# Fix strategy: "patch" (rewrite source) or "shim" (link libqnxcompat).
# strategy = "patch"
# Boot QEMU automatically after a successful build.
# boot_qemu_after = false
# Run smoke tests after deploying to QEMU.
# run_smoke_tests = true

[output]
# Output format: "human", "json", or "quiet".
# format = "human"
# Colour: "auto", "always", or "never". NO_COLOR also disables colour.
# color = "auto"
# Log level: "error", "warn", "info", "debug", or "trace".
# log_level = "warn"
# Directory for written reports.
# report_dir = "reports"

[git]
# Author for auto-generated commits. Defaults to your global git config.
# author_name = "Your Name"
# author_email = "you@example.com"
# Push generated patch branches to origin automatically.
# auto_push = false
# Clone with depth 1 unless full history is needed.
# shallow = true
"#;

/// Writes the template to `path`.
///
/// Returns `Ok(false)` when the file already exists and `force` is false.
pub fn write_template(path: &Path, force: bool) -> Result<bool> {
    if path.exists() && !force {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("could not create {}", parent.display()))?;
        }
    }
    std::fs::write(path, CONFIG_TEMPLATE)
        .with_context(|| format!("could not write {}", path.display()))?;
    Ok(true)
}

/// Returns an error when `path` is a directory, used by `config init`.
pub fn reject_directory(path: &Path) -> Result<()> {
    if path.is_dir() {
        bail!("config path {} is a directory, not a file", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_parses_to_defaults() {
        let parsed: super::super::ConfigFile = toml::from_str(CONFIG_TEMPLATE).unwrap();
        let config = super::super::Config::from_sections(parsed);
        let defaults = super::super::Config::default();
        assert_eq!(config.qnx.arch, defaults.qnx.arch);
        assert_eq!(config.qemu.memory_mb, 2048);
        assert_eq!(config.output.log_level, defaults.output.log_level);
    }

    #[test]
    fn write_template_refuses_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert!(write_template(&path, false).unwrap());
        assert!(!write_template(&path, false).unwrap());
        assert!(write_template(&path, true).unwrap());
    }
}
