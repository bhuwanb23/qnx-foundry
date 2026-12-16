//! Stage 10 — QEMU deployment (§5.12).
//!
//! Runs only after the auto-fix loop exits with success (§5.12.1):
//! identify the built artifacts in the build directory (§5.12.2),
//! validate they are QNX ELFs (§5.12.3), then deploy over SSH to
//! `/tmp/foundry-port/<repo>/` on the running QNX instance
//! (§5.12.4). The actual transport sits behind the [`Deployer`]
//! trait — [`SshDeployer`] in production (core `SshExecutor`), a
//! recording fake in tests. A header-only port with no binary is a
//! partial success, not a failure (§5.12.2).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context;
use foundry_core::config::{Arch, Config};
use foundry_core::proc::SystemRunner;
use foundry_core::qemu::InstanceState;
use foundry_core::ssh::SshExecutor;
use serde::{Deserialize, Serialize};

/// Record of a completed deployment (§5.12.4 step 6), stored in state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeploymentReport {
    /// QEMU instance name deployed to.
    pub instance: String,
    /// Remote directory on the guest.
    pub remote_dir: String,
    /// Artifact file names deployed.
    pub artifacts: Vec<String>,
}

/// Why deployment failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeployError {
    /// SSH/SCP to the guest failed.
    Connection(String),
    /// An artifact is not a valid QNX ELF (§5.12.3).
    Validation(String),
}

impl std::fmt::Display for DeployError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeployError::Connection(msg) => write!(f, "deployment connection failed: {msg}"),
            DeployError::Validation(msg) => write!(f, "binary validation failed: {msg}"),
        }
    }
}

impl std::error::Error for DeployError {}

/// Transport seam for Stage 10 (§5.12.4).
#[async_trait::async_trait]
pub trait Deployer: Send + Sync {
    /// Deploys `artifacts` to `instance` under `remote_dir`.
    async fn deploy(
        &self,
        instance: &InstanceState,
        artifacts: &[PathBuf],
        remote_dir: &str,
    ) -> Result<DeploymentReport, DeployError>;
}

/// Production deployer over core SSH/SCP (§5.12.4).
pub struct SshDeployer {
    config: Config,
}

impl SshDeployer {
    /// Binds the deployer to a resolved configuration.
    pub fn new(config: Config) -> Self {
        Self { config }
    }
}

#[async_trait::async_trait]
impl Deployer for SshDeployer {
    async fn deploy(
        &self,
        instance: &InstanceState,
        artifacts: &[PathBuf],
        remote_dir: &str,
    ) -> Result<DeploymentReport, DeployError> {
        let executor = SshExecutor::new(
            &self.config,
            instance.ssh_port,
            Arc::new(SystemRunner),
        )
        .map_err(|e| DeployError::Connection(format!("{e:#}")))?;
        if !executor
            .health()
            .await
            .map_err(|e| DeployError::Connection(format!("{e:#}")))?
        {
            return Err(DeployError::Connection(format!(
                "QEMU instance '{}' is not responding over SSH on port {}",
                instance.name, instance.ssh_port
            )));
        }
        // §8.11: the mkdir/upload/chmod steps are the shared core guest
        // helpers (`foundry_core::guest`); this deployer keeps its health
        // pre-check and per-artifact loop because its semantics (arrival-
        // verified upload, `upload()`'s own retry) differ from
        // `qemu deploy`'s spec-shaped transfer loop.
        foundry_core::guest::mkdir_p(&executor, remote_dir)
            .await
            .map_err(|e| DeployError::Connection(format!("{e:#}")))?;
        let mut names = Vec::new();
        for artifact in artifacts {
            let file_name = artifact
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "artifact".into());
            let remote = format!("{remote_dir}/{file_name}");
            foundry_core::guest::upload_and_chmod(&executor, artifact, &remote)
                .await
                .map_err(|e| DeployError::Connection(format!("{e:#}")))?;
            names.push(file_name);
        }
        Ok(DeploymentReport {
            instance: instance.name.clone(),
            remote_dir: remote_dir.to_string(),
            artifacts: names,
        })
    }
}

/// What Stage 10 produced (or deliberately skipped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeploymentOutcome {
    /// Artifacts deployed and recorded.
    Deployed(DeploymentReport),
    /// Build succeeded but produced no ELF (header-only library).
    NoBinary,
}

/// Finds ELF artifacts under `build_dir` (§5.12.2): recursive walk
/// skipping hidden directories, keeping files with ELF magic —
/// executables and shared libraries alike.
pub fn find_artifacts(build_dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    scan_dir(build_dir, &mut found);
    found.sort();
    found
}

fn scan_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            scan_dir(&path, out);
        } else if path.is_file() && has_elf_magic(&path) {
            out.push(path);
        }
    }
}

fn has_elf_magic(path: &Path) -> bool {
    use std::io::Read;
    let mut magic = [0u8; 4];
    match std::fs::File::open(path) {
        Ok(mut file) => file.read_exact(&mut magic).is_ok() && magic == [0x7f, b'E', b'L', b'F'],
        Err(_) => false,
    }
}

/// Validates a QNX ELF before deployment (§5.12.3): magic, OS/ABI
/// byte (0x0A QNX; 0x09 also produced by some qcc versions), machine
/// type for the target arch, and a scan for Linux loader markers
/// that betray a host-linked binary.
pub fn validate_qnx_elf(path: &Path, arch: Arch) -> Result<(), String> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("could not read {}", path.display()))
        .map_err(|e| format!("{e:#}"))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "artifact".into());
    if bytes.len() < 20 || bytes[0..4] != [0x7f, b'E', b'L', b'F'] {
        return Err(format!("{name} is not an ELF binary"));
    }
    let osabi = bytes[7];
    if !matches!(osabi, 0x00 | 0x03 | 0x09 | 0x0A) {
        return Err(format!(
            "{name} has OS/ABI byte 0x{osabi:02X}; expected 0x0A (QNX) \
             (0x09 is also produced by some qcc versions)"
        ));
    }
    let machine = u16::from_le_bytes([bytes[18], bytes[19]]);
    let expected = match arch {
        Arch::X86_64 => 0x3E,
        Arch::Aarch64 => 0xB7,
    };
    if machine != expected {
        return Err(format!(
            "{name} is built for machine 0x{machine:02X}; expected 0x{expected:02X} for {arch}"
        ));
    }
    let haystack = String::from_utf8_lossy(&bytes);
    if haystack.contains("ld-linux") || haystack.contains("libc.so.6") {
        return Err(format!(
            "{name} appears to be linked against Linux libc — the toolchain \
             file may not have been applied correctly"
        ));
    }
    Ok(())
}

/// Runs Stage 10's identify → validate → deploy sequence (§5.12.2–5.12.4).
pub async fn deploy_artifacts(
    build_dir: &Path,
    arch: Arch,
    instance: &InstanceState,
    deployer: &dyn Deployer,
    repo_name: &str,
) -> Result<DeploymentOutcome, DeployError> {
    let artifacts = find_artifacts(build_dir);
    if artifacts.is_empty() {
        return Ok(DeploymentOutcome::NoBinary);
    }
    for artifact in &artifacts {
        validate_qnx_elf(artifact, arch).map_err(DeployError::Validation)?;
    }
    let remote_dir = format!("/tmp/foundry-port/{repo_name}");
    let report = deployer.deploy(instance, &artifacts, &remote_dir).await?;
    Ok(DeploymentOutcome::Deployed(report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Fabricates an ELF header + payload for validation tests.
    fn elf_bytes(osabi: u8, machine: u16, extra: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0x7f, b'E', b'L', b'F', 2, 1, 1, osabi];
        bytes.extend_from_slice(&[0u8; 10]); // padding to offset 18
        bytes.extend_from_slice(&machine.to_le_bytes());
        bytes.extend_from_slice(extra);
        bytes
    }

    fn write_elf(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(bytes).unwrap();
        path
    }

    #[test]
    fn validates_qnx_x86_64_and_aarch64() {
        let tmp = tempfile::tempdir().unwrap();
        let x86 = write_elf(tmp.path(), "demo", &elf_bytes(0x0A, 0x3E, b"QNXCODE"));
        assert!(validate_qnx_elf(&x86, Arch::X86_64).is_ok());
        let arm = write_elf(tmp.path(), "demo-arm", &elf_bytes(0x09, 0xB7, b"QNXCODE"));
        assert!(validate_qnx_elf(&arm, Arch::Aarch64).is_ok());
    }

    #[test]
    fn rejects_wrong_machine_and_linux_linkage() {
        let tmp = tempfile::tempdir().unwrap();
        let wrong = write_elf(tmp.path(), "demo", &elf_bytes(0x0A, 0xB7, b"code"));
        let err = validate_qnx_elf(&wrong, Arch::X86_64).unwrap_err();
        assert!(err.contains("machine"), "{err}");

        let linux = write_elf(
            tmp.path(),
            "demo2",
            &elf_bytes(0x0A, 0x3E, b"/lib64/ld-linux-x86-64.so.2 libc.so.6"),
        );
        let err = validate_qnx_elf(&linux, Arch::X86_64).unwrap_err();
        assert!(err.contains("Linux libc"), "{err}");
    }

    #[test]
    fn rejects_non_elf_and_foreign_osabi() {
        let tmp = tempfile::tempdir().unwrap();
        let text = write_elf(tmp.path(), "readme", b"not an elf at all...");
        let err = validate_qnx_elf(&text, Arch::X86_64).unwrap_err();
        assert!(err.contains("not an ELF"), "{err}");

        let foreign = write_elf(tmp.path(), "demo", &elf_bytes(0xFF, 0x3E, b"code"));
        let err = validate_qnx_elf(&foreign, Arch::X86_64).unwrap_err();
        assert!(err.contains("OS/ABI"), "{err}");
    }

    #[test]
    fn find_artifacts_scans_recursively_skips_hidden() {
        let tmp = tempfile::tempdir().unwrap();
        write_elf(tmp.path(), "demo", &elf_bytes(0x0A, 0x3E, b"x"));
        write_elf(tmp.path(), "libx.so", &elf_bytes(0x0A, 0x3E, b"x"));
        write_elf(tmp.path(), "sub/inner", &elf_bytes(0x0A, 0x3E, b"x"));
        write_elf(tmp.path(), ".hidden/secret", &elf_bytes(0x0A, 0x3E, b"x"));
        std::fs::write(tmp.path().join("notes.txt"), "hello").unwrap();
        let found = find_artifacts(tmp.path());
        let names: Vec<String> = found
            .iter()
            .map(|p| p.strip_prefix(tmp.path()).unwrap().display().to_string())
            .collect();
        assert_eq!(names.len(), 3, "{names:?}");
        assert!(names.iter().any(|n| n.ends_with("demo")));
        assert!(names.iter().any(|n| n.ends_with("libx.so")));
        assert!(names.iter().any(|n| n.replace('\\', "/").ends_with("sub/inner")));
    }

    #[tokio::test]
    async fn empty_build_dir_is_no_binary() {
        let tmp = tempfile::tempdir().unwrap();
        struct NeverDeployer;
        #[async_trait::async_trait]
        impl Deployer for NeverDeployer {
            async fn deploy(
                &self,
                _instance: &InstanceState,
                _artifacts: &[PathBuf],
                _remote_dir: &str,
            ) -> Result<DeploymentReport, DeployError> {
                panic!("must not be called for empty builds");
            }
        }
        let instance = InstanceState {
            name: "test".into(),
            status: foundry_core::qemu::InstanceStatus::Ready,
            pid: Some(1),
            ssh_port: 2222,
            qmp_port: None,
            arch: Arch::X86_64,
            image_path: PathBuf::from("x.qcow2"),
            boot_time_utc: String::new(),
            last_active_utc: String::new(),
            kvm_enabled: false,
            memory_mb: 512,
            extra_flags: Vec::new(),
            foundry_version: String::new(),
        };
        let outcome = deploy_artifacts(
            tmp.path(),
            Arch::X86_64,
            &instance,
            &NeverDeployer,
            "demo",
        )
        .await
        .unwrap();
        assert_eq!(outcome, DeploymentOutcome::NoBinary);
    }
}
