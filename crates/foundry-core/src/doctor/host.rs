//! Host facts that the doctor checks read.
//!
//! Everything goes through this struct so a test can describe a machine
//! without one: set `env`, `home`, and `runner`, then run the checks.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::config::Config;
use crate::proc::{CommandSpec, ProcessOutput, Runner, SystemRunner};

/// Operating system family, as far as the checks care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    /// Linux.
    Linux,
    /// macOS.
    MacOs,
    /// Windows.
    Windows,
    /// Anything else.
    Other,
}

impl Os {
    /// Detects the host OS at compile time.
    pub fn current() -> Self {
        if cfg!(target_os = "linux") {
            Os::Linux
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(windows) {
            Os::Windows
        } else {
            Os::Other
        }
    }

    /// Human name used in reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Os::Linux => "linux",
            Os::MacOs => "macos",
            Os::Windows => "windows",
            Os::Other => "other",
        }
    }
}

/// Minimum Rust version QNX Foundry builds with (`rust-toolchain.toml`).
pub const MIN_RUST: (u64, u64, u64) = (1, 94, 0);
/// Minimum QEMU version that behaves well with QNX guests.
pub const MIN_QEMU: (u64, u64, u64) = (7, 0, 0);
/// Minimum git version for the commands the git service uses.
pub const MIN_GIT: (u64, u64, u64) = (2, 40, 0);
/// Minimum CMake version with usable QNX support.
pub const MIN_CMAKE: (u64, u64, u64) = (3, 21, 0);
/// Minimum Python for helper scripts.
pub const MIN_PYTHON: (u64, u64, u64) = (3, 10, 0);
/// A QNX image smaller than this cannot boot.
pub const MIN_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

/// A machine description the checks can ask questions of.
pub struct Host {
    /// Host operating system.
    pub os: Os,
    /// Host CPU architecture, `x86_64` or `aarch64`.
    pub arch: String,
    /// Home directory; the disk check measures the volume that holds it.
    pub home: PathBuf,
    /// Environment snapshot: the checks read this, not the live process.
    pub env: BTreeMap<String, String>,
    /// `PATH` entries, already split.
    pub path_dirs: Vec<PathBuf>,
    /// Runs version commands.
    pub runner: Arc<dyn Runner>,
    /// Configured QNX image, if any.
    pub image: Option<PathBuf>,
    /// KVM device path; `/dev/kvm` on Linux. Tests point this at a temp file.
    pub kvm_device: PathBuf,
    /// Measured free disk bytes when a test sets them. `None` reads the real volume.
    pub free_disk: Option<u64>,
    /// Measured total RAM bytes when a test sets them. `None` reads the real machine.
    pub total_ram: Option<u64>,
    /// Probe result for the QNX license server when a test sets it.
    /// `None` makes a real TCP connection.
    pub qnx_license_reachable: Option<bool>,
    /// Probe result for github.com when a test sets it.
    /// `None` makes a real TCP connection.
    pub github_reachable: Option<bool>,
    /// Run the two network checks. Set false with `--offline`.
    pub network: bool,
}

impl Host {
    /// Reads the real machine.
    pub fn system(config: &Config) -> Self {
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let home = crate::paths::home_dir().unwrap_or_else(|| PathBuf::from("."));
        Self {
            os: Os::current(),
            arch: std::env::consts::ARCH.to_string(),
            home,
            path_dirs: split_path(env.get("PATH").map(String::as_str).unwrap_or("")),
            env,
            runner: Arc::new(SystemRunner),
            image: config.qemu.image.clone(),
            kvm_device: PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: true,
        }
    }

    /// One environment variable, if set and not empty.
    pub fn var(&self, name: &str) -> Option<&str> {
        self.env
            .get(name)
            .map(String::as_str)
            .filter(|value| !value.trim().is_empty())
    }

    /// `QNX_HOST` as a path.
    pub fn qnx_host(&self) -> Option<PathBuf> {
        self.var("QNX_HOST").map(PathBuf::from)
    }

    /// `QNX_TARGET` as a path.
    pub fn qnx_target(&self) -> Option<PathBuf> {
        self.var("QNX_TARGET").map(PathBuf::from)
    }

    /// Locates a program on the captured `PATH`, honouring `.exe` on Windows.
    pub fn find(&self, program: &str) -> Option<PathBuf> {
        self.path_dirs
            .iter()
            .flat_map(|dir| {
                let plain = dir.join(program);
                let exe = dir.join(format!("{program}.exe"));
                [plain, exe]
            })
            .find(|candidate| candidate.is_file())
    }

    /// True when the file exists and is executable (or is a program on this OS).
    pub fn is_executable(&self, path: &Path) -> bool {
        if !path.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            match std::fs::metadata(path) {
                Ok(meta) => meta.permissions().mode() & 0o111 != 0,
                Err(_) => false,
            }
        }
        #[cfg(not(unix))]
        {
            // Windows has no execute bit; existence is the best signal.
            true
        }
    }

    /// Runs a version command and returns its first non-empty line.
    pub async fn version_output(&self, program: &Path, args: &[&str]) -> Result<String> {
        let output = self.command_output(program, args).await?;
        let text = if output.stdout.trim().is_empty() {
            output.stderr
        } else {
            output.stdout
        };
        text.lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_string)
            .with_context(|| format!("{} printed nothing", program.display()))
    }

    /// Runs one command with a 5-second timeout and returns all output.
    ///
    /// Unlike [`version_output`](Self::version_output), the caller sees
    /// the exit code, so checks 12 and 15 can fail a bad exit code.
    pub async fn command_output(&self, program: &Path, args: &[&str]) -> Result<ProcessOutput> {
        let spec = CommandSpec::new(program)
            .args(args.iter().copied())
            .timeout_secs(5);
        self.runner.run(&spec).await
    }

    /// Free bytes on the volume that holds `home`.
    pub async fn free_disk_bytes(&self) -> Option<u64> {
        if let Some(bytes) = self.free_disk {
            return Some(bytes);
        }
        match self.os {
            Os::Windows => {
                let letter = self
                    .home
                    .components()
                    .next()
                    .map(|c| c.as_os_str().to_string_lossy().replace('\\', ""))
                    .filter(|s| s.len() == 2)?;
                let script = format!("(Get-PSDrive -Name {}).Free", &letter[..1]);
                let text = self
                    .version_output(
                        Path::new("powershell"),
                        &["-NoProfile", "-Command", &script],
                    )
                    .await
                    .ok()?;
                text.trim().parse::<u64>().ok()
            }
            _ => {
                let out = self
                    .command_output(Path::new("df"), &["-Pk", &self.home.display().to_string()])
                    .await
                    .ok()?;
                if !out.success() {
                    return None;
                }
                let line = out.stdout.lines().nth(1)?;
                let kb: u64 = line.split_whitespace().nth(3)?.parse().ok()?;
                Some(kb * 1024)
            }
        }
    }

    /// Total physical memory in bytes.
    pub async fn total_ram_bytes(&self) -> Option<u64> {
        if let Some(bytes) = self.total_ram {
            return Some(bytes);
        }
        match self.os {
            Os::Linux => {
                let text = std::fs::read_to_string("/proc/meminfo").ok()?;
                let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
                let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
                Some(kb * 1024)
            }
            Os::MacOs => {
                let text = self
                    .version_output(Path::new("sysctl"), &["-n", "hw.memsize"])
                    .await
                    .ok()?;
                text.trim().parse().ok()
            }
            Os::Windows => {
                let script = "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory";
                let text = self
                    .version_output(Path::new("powershell"), &["-NoProfile", "-Command", script])
                    .await
                    .ok()?;
                text.trim().parse().ok()
            }
            Os::Other => None,
        }
    }

    /// True when a TCP connection to `host:port` opens within `timeout`.
    ///
    /// Connect only: no HTTP request and no data is sent. A test can set
    /// `qnx_license_reachable` or `github_reachable` to skip the real probe.
    pub async fn tcp_reachable(&self, host: &str, port: u16, timeout: Duration) -> bool {
        if host == "licensing.qnx.com" && port == 443 {
            if let Some(reachable) = self.qnx_license_reachable {
                return reachable;
            }
        }
        if host == "github.com" && port == 443 {
            if let Some(reachable) = self.github_reachable {
                return reachable;
            }
        }
        let target = format!("{host}:{port}");
        matches!(
            tokio::time::timeout(timeout, tokio::net::TcpStream::connect(&target)).await,
            Ok(Ok(_))
        )
    }

    /// Times an async check, returning its result and duration.
    pub async fn timed<F, T>(&self, future: F) -> (T, u64)
    where
        F: std::future::Future<Output = T>,
    {
        let started = Instant::now();
        let value = future.await;
        (value, started.elapsed().as_millis() as u64)
    }
}

/// Splits a `PATH` value into entries.
pub fn split_path(value: &str) -> Vec<PathBuf> {
    let separator = if cfg!(windows) { ';' } else { ':' };
    value
        .split(separator)
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// First `major.minor.patch` found in `text`.
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let bytes: Vec<char> = text.chars().collect();
    let mut start = None;
    for (i, c) in bytes.iter().enumerate() {
        if c.is_ascii_digit() {
            start = Some(i);
            break;
        }
    }
    let start = start?;
    let mut parts = Vec::new();
    let mut current = String::new();
    for c in &bytes[start..] {
        if c.is_ascii_digit() {
            current.push(*c);
        } else if *c == '.' && !current.is_empty() && parts.len() < 2 {
            parts.push(current.clone());
            current.clear();
        } else {
            break;
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    if parts.is_empty() {
        return None;
    }
    let major = parts[0].parse().ok()?;
    let minor = parts.get(1).and_then(|p| p.parse().ok()).unwrap_or(0);
    let patch = parts.get(2).and_then(|p| p.parse().ok()).unwrap_or(0);
    Some((major, minor, patch))
}

/// True when `found` is at least `minimum`.
pub fn version_at_least(found: (u64, u64, u64), minimum: (u64, u64, u64)) -> bool {
    found >= minimum
}

/// Renders a version tuple as `x.y.z`.
pub fn version_text(version: (u64, u64, u64)) -> String {
    format!("{}.{}.{}", version.0, version.1, version.2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versions_from_tool_output() {
        assert_eq!(
            parse_version("rustc 1.94.0 (abc 2026-01-01)"),
            Some((1, 94, 0))
        );
        assert_eq!(parse_version("git version 2.50.1"), Some((2, 50, 1)));
        assert_eq!(
            parse_version("QEMU emulator version 8.2.0"),
            Some((8, 2, 0))
        );
        assert_eq!(parse_version("no digits here"), None);
        assert_eq!(parse_version("7"), Some((7, 0, 0)));
    }

    #[test]
    fn compares_versions_in_order() {
        assert!(version_at_least((2, 50, 1), MIN_GIT));
        assert!(!version_at_least((2, 39, 9), MIN_GIT));
        assert!(version_at_least((1, 94, 0), (1, 94, 0)));
        assert!(!version_at_least((1, 93, 99), (1, 94, 0)));
    }

    #[test]
    fn splits_path_on_the_platform_separator() {
        let value = if cfg!(windows) { "a;b" } else { "a:b" };
        let dirs = split_path(value);
        assert_eq!(dirs, vec![PathBuf::from("a"), PathBuf::from("b")]);
    }

    #[test]
    fn finds_a_program_on_the_captured_path() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir
            .path()
            .join(if cfg!(windows) { "qcc.exe" } else { "qcc" });
        std::fs::write(&exe, b"#!/bin/sh\n").unwrap();
        let host = Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home: dir.path().to_path_buf(),
            env: BTreeMap::new(),
            path_dirs: vec![dir.path().to_path_buf()],
            runner: Arc::new(SystemRunner),
            image: None,
            kvm_device: PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        };
        assert!(host.find("qcc").is_some());
        assert!(host.find("not-a-real-tool").is_none());
    }
}
