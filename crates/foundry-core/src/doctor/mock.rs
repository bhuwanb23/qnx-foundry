//! `FOUNDRY_MOCK_ENV` seam (§12.1.5/§12.2): build a [`Host`] from a
//! JSON descriptor instead of probing the real machine, so the full
//! 39-check doctor suite runs deterministically in CI without an SDP
//! install. The descriptor supplies the env snapshot, `PATH` dirs,
//! canned command output (via [`MockRunner`]), and the disk/RAM/
//! network overrides [`Host`] already supports. Filesystem facts
//! (fake SDP tree, stub tools, licence, disk image) are real files
//! the test materializes next to the descriptor; `{DESCRIPTOR_DIR}`
//! in any descriptor string is replaced with the descriptor's
//! directory. Production behaviour is unchanged when the env var is
//! absent — the CLI only calls this when `FOUNDRY_MOCK_ENV` is set.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use serde::Deserialize;

use super::host::{Host, Os};
use crate::proc::{CommandSpec, ProcessOutput, Runner};

/// One canned command outcome, matched by program stem and an
/// optional substring that must appear in the joined arguments.
#[derive(Debug, Clone, Deserialize)]
pub struct MockCommand {
    /// Program file stem, e.g. `qcc` (a trailing `.exe` is ignored).
    pub program: String,
    /// Required substring of the joined argument list.
    #[serde(default)]
    pub args_contains: Option<String>,
    #[serde(default)]
    pub stdout: String,
    #[serde(default)]
    pub stderr: String,
    #[serde(default)]
    pub exit_code: i32,
    /// On success, create the file named after `-o` in the args
    /// (the qcc compile checks require the output binary to exist).
    #[serde(default)]
    pub create_output_file: bool,
}

/// The `FOUNDRY_MOCK_ENV` descriptor document.
#[derive(Debug, Clone, Deserialize)]
pub struct MockDescriptor {
    #[serde(default)]
    #[allow(dead_code)] // documentation carried in fixture files
    pub about: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub path_dirs: Vec<String>,
    #[serde(default)]
    pub home: Option<String>,
    /// `windows` | `linux` | `macos`; defaults to the current OS.
    #[serde(default)]
    pub os: Option<String>,
    #[serde(default)]
    pub arch: Option<String>,
    #[serde(default)]
    pub kvm_device: Option<String>,
    #[serde(default)]
    pub free_disk_bytes: Option<u64>,
    #[serde(default)]
    pub total_ram_bytes: Option<u64>,
    #[serde(default)]
    pub qnx_license_reachable: Option<bool>,
    #[serde(default)]
    pub github_reachable: Option<bool>,
    #[serde(default)]
    pub network: Option<bool>,
    #[serde(default)]
    pub commands: Vec<MockCommand>,
}

/// A [`Runner`] answering from descriptor rules. Unmatched commands
/// fail with exit 1 (checks report that as "did not run"), never by
/// touching the real machine.
#[derive(Debug, Clone, Default)]
pub struct MockRunner {
    commands: Vec<MockCommand>,
}

impl MockRunner {
    pub fn new(commands: Vec<MockCommand>) -> Self {
        Self { commands }
    }

    fn find(&self, spec: &CommandSpec) -> Option<&MockCommand> {
        let stem = spec
            .program
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let joined = spec.args.join(" ");
        self.commands.iter().find(|rule| {
            rule.program.eq_ignore_ascii_case(&stem)
                && rule
                    .args_contains
                    .as_ref()
                    .is_none_or(|needle| joined.contains(needle.as_str()))
        })
    }
}

#[async_trait::async_trait]
impl Runner for MockRunner {
    async fn run(&self, spec: &CommandSpec) -> Result<ProcessOutput> {
        let rule = self.find(spec);
        match rule {
            Some(rule) => {
                if rule.create_output_file && rule.exit_code == 0 {
                    if let Some(pos) = spec.args.iter().position(|a| a == "-o") {
                        if let Some(out) = spec.args.get(pos + 1) {
                            let path = PathBuf::from(out);
                            if let Some(parent) = path.parent() {
                                std::fs::create_dir_all(parent).ok();
                            }
                            std::fs::write(&path, b"mock-qcc-output").ok();
                        }
                    }
                }
                Ok(ProcessOutput {
                    exit_code: Some(rule.exit_code),
                    stdout: rule.stdout.clone(),
                    stderr: rule.stderr.clone(),
                    duration_ms: 1,
                    timed_out: false,
                })
            }
            None => Ok(ProcessOutput {
                exit_code: Some(1),
                stdout: String::new(),
                stderr: format!(
                    "mock runner: no canned output for {} {}",
                    spec.program.display(),
                    spec.args.join(" ")
                ),
                duration_ms: 0,
                timed_out: false,
            }),
        }
    }
}

fn substitute(value: &str, dir: &Path) -> String {
    value.replace("{DESCRIPTOR_DIR}", &dir.to_string_lossy())
}

fn resolve(value: &str, dir: &Path) -> PathBuf {
    let text = substitute(value, dir);
    let path = PathBuf::from(&text);
    if path.is_absolute() {
        path
    } else {
        dir.join(path)
    }
}

/// Builds a mock [`Host`] from the descriptor at `path`.
pub fn host_from_mock_file(path: &Path) -> Result<Host> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading FOUNDRY_MOCK_ENV descriptor {}", path.display()))?;
    let descriptor: MockDescriptor = serde_json::from_str(&text)
        .with_context(|| format!("parsing FOUNDRY_MOCK_ENV descriptor {}", path.display()))?;
    let dir: PathBuf = path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));

    let os = match descriptor.os.as_deref() {
        Some("linux") => Os::Linux,
        Some("macos") => Os::MacOs,
        Some("windows") => Os::Windows,
        _ => Os::current(),
    };
    let env: BTreeMap<String, String> = descriptor
        .env
        .iter()
        .map(|(k, v)| (k.clone(), substitute(v, &dir)))
        .collect();
    Ok(Host {
        os,
        arch: descriptor
            .arch
            .clone()
            .unwrap_or_else(|| std::env::consts::ARCH.to_string()),
        home: descriptor
            .home
            .as_deref()
            .map(|h| resolve(h, &dir))
            .unwrap_or_else(|| dir.join("home")),
        env,
        path_dirs: descriptor.path_dirs.iter().map(|d| resolve(d, &dir)).collect(),
        runner: Arc::new(MockRunner::new(descriptor.commands)),
        image: None,
        kvm_device: descriptor
            .kvm_device
            .as_deref()
            .map(|k| resolve(k, &dir))
            .unwrap_or_else(|| PathBuf::from("/dev/kvm")),
        free_disk: descriptor.free_disk_bytes,
        total_ram: descriptor.total_ram_bytes,
        qnx_license_reachable: descriptor.qnx_license_reachable,
        github_reachable: descriptor.github_reachable,
        network: descriptor.network.unwrap_or(true),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proc::Runner as _;

    fn write_descriptor(dir: &Path, json: &str) -> PathBuf {
        let path = dir.join("mock.json");
        std::fs::write(&path, json).unwrap();
        path
    }

    #[test]
    fn descriptor_builds_host_with_substituted_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let path = write_descriptor(
            tmp.path(),
            r#"{
              "env": {"QNX_HOST": "{DESCRIPTOR_DIR}/sdp/host"},
              "path_dirs": ["{DESCRIPTOR_DIR}/tools", "rel-tools"],
              "home": "{DESCRIPTOR_DIR}/home",
              "free_disk_bytes": 12345,
              "qnx_license_reachable": true,
              "commands": [
                {"program": "qcc", "args_contains": "--version", "stdout": "12.2.0\n", "exit_code": 0},
                {"program": "qcc", "args_contains": "-Vgcc_ntox86_64", "exit_code": 0, "create_output_file": true}
              ]
            }"#,
        );
        let host = host_from_mock_file(&path).unwrap();
        assert_eq!(
            Path::new(host.var("QNX_HOST").unwrap()),
            tmp.path().join("sdp/host").as_path()
        );
        assert_eq!(host.path_dirs[0], tmp.path().join("tools"));
        assert_eq!(host.path_dirs[1], tmp.path().join("rel-tools"));
        assert_eq!(host.home, tmp.path().join("home"));
        assert_eq!(host.free_disk, Some(12345));
        assert_eq!(host.qnx_license_reachable, Some(true));
    }

    #[tokio::test]
    async fn mock_runner_matches_and_creates_output_file() {
        let runner = MockRunner::new(vec![
            MockCommand {
                program: "qcc".into(),
                args_contains: Some("--version".into()),
                stdout: "12.2.0\n".into(),
                stderr: String::new(),
                exit_code: 0,
                create_output_file: false,
            },
            MockCommand {
                program: "qcc".into(),
                args_contains: Some("-Vgcc_ntox86_64".into()),
                stdout: String::new(),
                stderr: String::new(),
                exit_code: 0,
                create_output_file: true,
            },
        ]);
        let tmp = tempfile::tempdir().unwrap();
        let out_path = tmp.path().join("hello");
        let spec = CommandSpec::new("qcc.exe")
            .arg("-Vgcc_ntox86_64")
            .arg("-o")
            .arg_path(&out_path)
            .arg("main.c");
        let out = runner.run(&spec).await.unwrap();
        assert!(out.success());
        assert!(out_path.is_file(), "compile mock must create -o file");

        let miss = runner
            .run(&CommandSpec::new("git").arg("--version"))
            .await
            .unwrap();
        assert!(!miss.success());
        assert!(miss.stderr.contains("no canned output"));
    }

    #[test]
    fn bad_descriptor_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let path = write_descriptor(tmp.path(), "{not json");
        assert!(host_from_mock_file(&path).is_err());
        assert!(host_from_mock_file(&tmp.path().join("absent.json")).is_err());
    }
}
