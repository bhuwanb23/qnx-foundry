//! Ephemeral SSH and SCP to a local QEMU guest.
//!
//! One connection per command. That is simpler than multiplexing and
//! matches how scripted tools behave. `StrictHostKeyChecking=no` is used
//! because a QEMU guest gets a new host key on every boot.
//!
//! Safety rule: this module refuses any host that is not the local machine.
//! Turning off host key checks is acceptable for localhost only.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};

use crate::compiler::Toolchain;
use crate::config::{Config, SshConfig};
use crate::proc::{CommandSpec, ProcessOutput, Runner};

/// Hosts that are accepted without further checks.
const LOCAL_HOSTS: [&str; 4] = ["localhost", "127.0.0.1", "::1", "[::1]"];

/// Result of one remote command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteResult {
    /// Command that ran on the guest.
    pub command: String,
    /// Exit code from the remote shell.
    pub exit_code: Option<i32>,
    /// Remote standard output.
    pub stdout: String,
    /// Remote standard error.
    pub stderr: String,
    /// Milliseconds spent, including retries.
    pub duration_ms: u64,
    /// How many attempts were made.
    pub attempts: u32,
}

impl RemoteResult {
    /// True when the remote command exited with 0.
    pub fn success(&self) -> bool {
        self.exit_code == Some(0)
    }
}

/// Retry behaviour for connection failures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Total attempts, including the first.
    pub attempts: u32,
    /// Sleep before each retry. The last value repeats.
    pub delays: Vec<Duration>,
}

impl RetryPolicy {
    /// Builds a policy from the config, using 1s, 2s, 4s backoff.
    pub fn from_config(config: &SshConfig) -> Self {
        Self {
            attempts: config.retries.saturating_add(1),
            delays: vec![
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(4),
            ],
        }
    }

    fn delay_for(&self, retry_index: usize) -> Duration {
        self.delays
            .get(retry_index)
            .or_else(|| self.delays.last())
            .copied()
            .unwrap_or_else(|| Duration::from_secs(1))
    }
}

/// When to strip debug symbols before upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StripMode {
    /// Never strip.
    Never,
    /// Always strip.
    Always,
    /// Strip only for release builds (the default).
    ReleaseOnly,
}

impl StripMode {
    /// Decides for one build.
    pub fn applies(self, release: bool) -> bool {
        match self {
            StripMode::Never => false,
            StripMode::Always => true,
            StripMode::ReleaseOnly => release,
        }
    }
}

/// SSH client bound to one guest port.
pub struct SshExecutor {
    config: SshConfig,
    host: String,
    port: u16,
    runner: Arc<dyn Runner>,
    retry: RetryPolicy,
}

impl SshExecutor {
    /// Connects to the local guest on `port`.
    pub fn new(config: &Config, port: u16, runner: Arc<dyn Runner>) -> Result<Self> {
        Self::for_host(config, "127.0.0.1", port, runner)
    }

    /// Connects to `host`, which must be the local machine.
    pub fn for_host(
        config: &Config,
        host: &str,
        port: u16,
        runner: Arc<dyn Runner>,
    ) -> Result<Self> {
        if !LOCAL_HOSTS.contains(&host) {
            bail!(
                "SSH is limited to localhost QEMU guests; refusing host '{host}'. \
                 Foundry disables host key checks, so remote hosts are not safe."
            );
        }
        if port == 0 {
            bail!("SSH port must not be 0");
        }
        Ok(Self {
            config: config.ssh.clone(),
            host: host.to_string(),
            port,
            runner,
            retry: RetryPolicy::from_config(&config.ssh),
        })
    }

    /// Replaces the retry policy (tests use zero delays).
    pub fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// Asks the guest to power off. Tries `shutdown`, then `slay procnto`.
    ///
    /// This is the graceful path of spec 1.3.5: it runs before any signal so
    /// the disk image stays consistent.
    pub async fn shutdown_guest(&self) -> Result<()> {
        let shutdown = self.run("shutdown").await?;
        if shutdown.success() {
            return Ok(());
        }
        tracing::debug!(
            exit = shutdown
                .exit_code
                .map(|c| c.to_string())
                .unwrap_or_default(),
            "guest 'shutdown' failed; trying 'slay procnto'"
        );
        self.run_checked("slay procnto")
            .await
            .map(|_| ())
            .with_context(|| "could not shut the guest down with 'shutdown' or 'slay procnto'")
    }

    /// Builds the `ssh` command for a remote command string.
    pub fn ssh_command(&self, remote_command: &str) -> CommandSpec {
        let mut spec = CommandSpec::new("ssh");
        if let Some(key) = &self.config.key {
            spec = spec.arg("-i").arg_path(key);
        }
        spec.arg("-p")
            .arg(self.port.to_string())
            .arg("-o")
            .arg("StrictHostKeyChecking=no")
            .arg("-o")
            .arg("UserKnownHostsFile=/dev/null")
            .arg("-o")
            .arg("LogLevel=ERROR")
            .arg("-o")
            .arg(format!(
                "ConnectTimeout={}",
                self.config.connect_timeout_secs
            ))
            .arg(format!("{}@{}", self.config.user, self.host))
            .arg(remote_command)
    }

    /// Builds the interactive `ssh` command (no remote command; the guest
    /// shell attaches to the terminal, spec 8.7).
    pub fn shell_command(&self) -> CommandSpec {
        let mut spec = CommandSpec::new("ssh");
        if let Some(key) = &self.config.key {
            spec = spec.arg("-i").arg_path(key);
        }
        spec.arg("-p")
            .arg(self.port.to_string())
            .arg("-o")
            .arg("StrictHostKeyChecking=no")
            .arg("-o")
            .arg("UserKnownHostsFile=/dev/null")
            .arg("-o")
            .arg("LogLevel=ERROR")
            .arg("-o")
            .arg(format!(
                "ConnectTimeout={}",
                self.config.connect_timeout_secs
            ))
            .arg(format!("{}@{}", self.config.user, self.host))
    }

    /// Builds the `scp` command that uploads one file.
    pub fn upload_command(&self, local: &Path, remote: &str) -> CommandSpec {
        let mut spec = CommandSpec::new("scp");
        if let Some(key) = &self.config.key {
            spec = spec.arg("-i").arg_path(key);
        }
        spec.arg("-P")
            .arg(self.port.to_string())
            .arg("-o")
            .arg("StrictHostKeyChecking=no")
            .arg("-o")
            .arg("UserKnownHostsFile=/dev/null")
            .arg("-o")
            .arg("LogLevel=ERROR")
            .arg_path(local)
            .arg(format!("{}@{}:{remote}", self.config.user, self.host))
    }

    /// Builds the recursive `scp` command that uploads a directory tree
    /// (spec 8.5 `--recursive`).
    pub fn upload_recursive_command(&self, local: &Path, remote: &str) -> CommandSpec {
        let mut spec = CommandSpec::new("scp").arg("-r");
        if let Some(key) = &self.config.key {
            spec = spec.arg("-i").arg_path(key);
        }
        spec.arg("-P")
            .arg(self.port.to_string())
            .arg("-o")
            .arg("StrictHostKeyChecking=no")
            .arg("-o")
            .arg("UserKnownHostsFile=/dev/null")
            .arg("-o")
            .arg("LogLevel=ERROR")
            .arg_path(local)
            .arg(format!("{}@{}:{remote}", self.config.user, self.host))
    }

    /// Builds the `scp` command that downloads one file.
    pub fn download_command(&self, remote: &str, local: &Path) -> CommandSpec {
        let mut spec = CommandSpec::new("scp");
        if let Some(key) = &self.config.key {
            spec = spec.arg("-i").arg_path(key);
        }
        spec.arg("-P")
            .arg(self.port.to_string())
            .arg("-o")
            .arg("StrictHostKeyChecking=no")
            .arg("-o")
            .arg("UserKnownHostsFile=/dev/null")
            .arg("-o")
            .arg("LogLevel=ERROR")
            .arg(format!("{}@{}:{remote}", self.config.user, self.host))
            .arg_path(local)
    }

    /// Runs a command on the guest, retrying connection failures only.
    ///
    /// A non-zero exit code means the command ran and failed, so it is
    /// returned at once. OpenSSH uses exit code 255 for connection errors.
    pub async fn run(&self, command: &str) -> Result<RemoteResult> {
        let spec = self.ssh_command(command);
        let mut attempts = 0u32;
        let mut total_ms = 0u64;

        loop {
            attempts += 1;
            let output = self.runner.run(&spec).await?;
            total_ms += output.duration_ms;

            let connection_failed = output.timed_out || output.exit_code == Some(255);
            let result = RemoteResult {
                command: command.to_string(),
                exit_code: output.exit_code,
                stdout: output.stdout,
                stderr: output.stderr,
                duration_ms: total_ms,
                attempts,
            };

            if !connection_failed || attempts >= self.retry.attempts {
                return Ok(result);
            }

            tracing::debug!(
                attempt = attempts,
                command,
                "SSH connection failed; retrying"
            );
            tokio::time::sleep(self.retry.delay_for(attempts as usize - 1)).await;
        }
    }

    /// Runs a command and fails when it does not exit with 0.
    pub async fn run_checked(&self, command: &str) -> Result<RemoteResult> {
        let result = self.run(command).await?;
        if !result.success() {
            bail!(
                "remote command failed (exit {}): {command}\n{}",
                result
                    .exit_code
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "none".into()),
                result.stderr.trim()
            );
        }
        Ok(result)
    }

    /// True when the guest answers SSH.
    pub async fn health(&self) -> Result<bool> {
        // `true` from PATH rather than /bin/true: QNX path layout differs by
        // version and PATH always resolves.
        let result = self.run("true").await?;
        Ok(result.success())
    }

    /// Uploads a file and verifies it arrived intact (spec 16.4.4).
    ///
    /// After each transfer the remote size is read back (`wc -c`)
    /// and compared with the local file; a mismatch or a failed
    /// transfer is retried with a fresh connection up to the retry
    /// policy's attempt count (default: 3 attempts). Authentication
    /// failures are never retried — they bail immediately.
    pub async fn upload(&self, local: &Path, remote: &str) -> Result<()> {
        if !local.is_file() {
            bail!("local file not found: {}", local.display());
        }
        let expected = std::fs::metadata(local)?.len();
        let attempts = self.retry.attempts.max(1);
        let mut last_error = None;
        for attempt in 0..attempts {
            if attempt > 0 {
                tokio::time::sleep(self.retry.delay_for((attempt - 1) as usize)).await;
            }
            let output = self.runner.run(&self.upload_command(local, remote)).await?;
            if !output.success() {
                if is_authentication_failure(&output) {
                    bail!(
                        "scp authentication failed (exit {}): {} — not retrying",
                        output.exit_label(),
                        output.stderr.trim()
                    );
                }
                last_error = Some(format!(
                    "scp failed (exit {}): {}",
                    output.exit_label(),
                    output.stderr.trim()
                ));
                continue;
            }
            // Post-transfer size verification: catches silent
            // mid-transfer drops that still exit 0.
            let check = self
                .run(&format!("wc -c < {}", shell_quote(remote)))
                .await?;
            if check.success() {
                match parse_remote_size(&check.stdout) {
                    Some(size) if size == expected => return Ok(()),
                    Some(size) => {
                        last_error = Some(format!(
                            "size mismatch for {remote}: local {expected} bytes, remote {size} bytes"
                        ));
                    }
                    None => {
                        last_error = Some(format!("could not read back size of {remote}"));
                    }
                }
            } else {
                last_error = Some(format!("uploaded file not found on target: {remote}"));
            }
        }
        bail!(
            "could not upload {} after {attempts} attempt(s): {}",
            local.display(),
            last_error.unwrap_or_else(|| "unknown error".into())
        )
    }

    /// Downloads a file and checks that it is not empty.
    pub async fn download(&self, remote: &str, local: &Path) -> Result<()> {
        if let Some(parent) = local.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("could not create {}", parent.display()))?;
            }
        }
        let output = self
            .runner
            .run(&self.download_command(remote, local))
            .await?;
        if !output.success() {
            bail!(
                "could not download {remote} (exit {}): {}",
                output.exit_label(),
                output.stderr.trim()
            );
        }
        match std::fs::metadata(local) {
            Ok(meta) if meta.len() > 0 => Ok(()),
            Ok(_) => bail!("downloaded file {} is empty", local.display()),
            Err(_) => bail!(
                "download reported success but {} is missing",
                local.display()
            ),
        }
    }

    /// Strips a copy of `binary` and uploads it.
    ///
    /// Falls back to an unstripped upload when the strip tool is missing,
    /// and says so instead of failing the deploy.
    pub async fn deploy_binary(
        &self,
        binary: &Path,
        remote: &str,
        toolchain: &Toolchain,
        strip: StripMode,
        release: bool,
    ) -> Result<()> {
        if !strip.applies(release) {
            return self.upload(binary, remote).await;
        }
        let stripped = std::env::temp_dir().join(format!(
            "{}-stripped",
            binary
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "binary".into())
        ));
        let spec = CommandSpec::new(toolchain.strip_tool())
            .arg_path(binary)
            .arg("-o")
            .arg_path(&stripped);
        match self.runner.run(&spec).await {
            Ok(out) if out.success() => {
                let result = self.upload(&stripped, remote).await;
                let _ = std::fs::remove_file(&stripped);
                result
            }
            _ => {
                tracing::warn!(
                    tool = %toolchain.strip_tool(),
                    "strip tool unavailable; uploading the unstripped binary"
                );
                self.upload(binary, remote).await
            }
        }
    }

    /// Port this executor talks to.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Guest user this executor logs in as.
    pub fn user(&self) -> &str {
        &self.config.user
    }

    /// Host this executor talks to (always localhost; see `for_host`).
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The process runner behind this executor (for spec-driven runs that
    /// need direct timeout/streaming control, e.g. Phase 8 test exec).
    pub fn runner(&self) -> &Arc<dyn Runner> {
        &self.runner
    }
}

/// True when a subprocess failure is a transient connection problem worth
/// retrying (spec 8.5): the subprocess timed out, or ssh exited 255
/// without an authentication/host-key rejection in stderr.
pub fn is_connection_failure(out: &ProcessOutput) -> bool {
    if out.timed_out {
        return true;
    }
    if out.exit_code != Some(255) {
        return false;
    }
    let err = out.stderr.to_lowercase();
    !(err.contains("permission denied") || err.contains("host key verification failed"))
}

/// True when a subprocess failure is an authentication/host-key
/// rejection (spec 16.4.4): retrying with a fresh connection cannot
/// help, so callers must not retry these.
pub fn is_authentication_failure(out: &ProcessOutput) -> bool {
    let err = out.stderr.to_lowercase();
    err.contains("permission denied")
        || err.contains("authentication failed")
        || err.contains("host key verification failed")
}

/// Parses the byte count printed by a remote `wc -c` (leading
/// whitespace and padding vary by wc implementation).
pub fn parse_remote_size(stdout: &str) -> Option<u64> {
    stdout.split_whitespace().next()?.parse().ok()
}

#[async_trait::async_trait]
impl crate::qemu::GuestControl for SshExecutor {
    async fn shutdown_guest(&self) -> Result<()> {
        SshExecutor::shutdown_guest(self).await
    }
}

pub(crate) fn shell_quote(value: &str) -> String {
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
    {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proc::ProcessOutput;
    use crate::testing::ScriptedRunner;
    use std::path::PathBuf;

    fn config() -> Config {
        let mut config = Config::default();
        config.ssh.key = Some(PathBuf::from("/home/dev/.ssh/id_ed25519"));
        config
    }

    fn executor_with(runner: ScriptedRunner) -> SshExecutor {
        SshExecutor::new(&config(), 2222, Arc::new(runner))
            .unwrap()
            .with_retry(RetryPolicy {
                attempts: 3,
                delays: vec![Duration::ZERO],
            })
    }

    #[test]
    fn non_local_hosts_are_refused() {
        // Result is not Debug when Ok, so match instead of unwrap_err.
        match SshExecutor::for_host(
            &config(),
            "example.com",
            22,
            Arc::new(ScriptedRunner::empty()),
        ) {
            Ok(_) => panic!("non-local host was accepted"),
            Err(err) => assert!(err.to_string().contains("limited to localhost")),
        }
    }

    #[test]
    fn ssh_command_has_safe_options() {
        let exec = executor_with(ScriptedRunner::empty());
        let line = exec.ssh_command("uname -a").display();
        assert!(line.contains("-p 2222"));
        assert!(line.contains("StrictHostKeyChecking=no"));
        assert!(line.contains("UserKnownHostsFile=/dev/null"));
        assert!(line.contains("ConnectTimeout=10"));
        assert!(line.contains("root@127.0.0.1"));
        assert!(line.contains("/home/dev/.ssh/id_ed25519"));
    }

    #[test]
    fn upload_command_uses_capital_p_for_port() {
        let exec = executor_with(ScriptedRunner::empty());
        let line = exec
            .upload_command(Path::new("/tmp/app"), "/tmp/app")
            .display();
        assert!(line.contains("-P 2222"));
        assert!(line.contains("root@127.0.0.1:/tmp/app"));
    }

    #[tokio::test]
    async fn command_failure_is_not_retried() {
        let runner = ScriptedRunner::new(vec![ProcessOutput {
            exit_code: Some(1),
            stderr: "no such file".into(),
            ..Default::default()
        }]);
        // Runner is moved into the executor; keep a handle via Arc instead.
        let runner = Arc::new(runner);
        let exec = SshExecutor::new(&config(), 2222, runner.clone())
            .unwrap()
            .with_retry(RetryPolicy {
                attempts: 3,
                delays: vec![Duration::ZERO],
            });
        let result = exec.run("ls /nope").await.unwrap();
        assert_eq!(result.attempts, 1);
        assert!(!result.success());
        assert_eq!(runner.call_count(), 1);
    }

    #[tokio::test]
    async fn connection_failure_is_retried() {
        let runner = Arc::new(ScriptedRunner::new(vec![
            ProcessOutput {
                exit_code: Some(255),
                stderr: "Connection refused".into(),
                ..Default::default()
            },
            ProcessOutput {
                exit_code: Some(255),
                stderr: "Connection refused".into(),
                ..Default::default()
            },
            ProcessOutput {
                exit_code: Some(0),
                stdout: "ok".into(),
                ..Default::default()
            },
        ]));
        let exec = SshExecutor::new(&config(), 2222, runner.clone())
            .unwrap()
            .with_retry(RetryPolicy {
                attempts: 3,
                delays: vec![Duration::ZERO],
            });
        let result = exec.run("true").await.unwrap();
        assert_eq!(result.attempts, 3);
        assert!(result.success());
        assert_eq!(runner.call_count(), 3);
    }

    #[tokio::test]
    async fn retries_stop_at_the_configured_limit() {
        let runner = Arc::new(ScriptedRunner::new(vec![
            ProcessOutput {
                exit_code: Some(255),
                ..Default::default()
            };
            2
        ]));
        let exec = SshExecutor::new(&config(), 2222, runner.clone())
            .unwrap()
            .with_retry(RetryPolicy {
                attempts: 2,
                delays: vec![Duration::ZERO],
            });
        let result = exec.run("true").await.unwrap();
        assert_eq!(result.attempts, 2);
        assert!(!result.success());
    }

    #[tokio::test]
    async fn health_check_runs_true() {
        let runner = Arc::new(ScriptedRunner::new(vec![ProcessOutput {
            exit_code: Some(0),
            ..Default::default()
        }]));
        let exec = SshExecutor::new(&config(), 2222, runner.clone()).unwrap();
        assert!(exec.health().await.unwrap());
        assert_eq!(runner.calls()[0].args.last().unwrap(), "true");
    }

    #[tokio::test]
    async fn upload_verifies_the_size_on_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("app");
        std::fs::write(&local, b"binary").unwrap();
        let runner = Arc::new(ScriptedRunner::new(vec![
            ProcessOutput {
                exit_code: Some(0),
                ..Default::default()
            },
            ProcessOutput {
                exit_code: Some(0),
                stdout: "6\n".into(),
                ..Default::default()
            },
        ]));
        let exec = SshExecutor::new(&config(), 2222, runner.clone()).unwrap();
        exec.upload(&local, "/tmp/app").await.unwrap();
        let calls = runner.calls();
        assert_eq!(calls.len(), 2);
        assert!(calls[1].display().contains("wc -c < /tmp/app"));
    }

    #[tokio::test]
    async fn upload_retries_size_mismatch_then_fails() {
        // Spec 16.4.4: truncated transfer (5 of 6 bytes) retries with
        // a fresh connection up to the policy's 3 attempts.
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("app");
        std::fs::write(&local, b"binary").unwrap();
        let runner = Arc::new(ScriptedRunner::new(vec![
            ProcessOutput {
                exit_code: Some(0),
                ..Default::default()
            },
            ProcessOutput {
                exit_code: Some(1),
                ..Default::default()
            },
            ProcessOutput {
                exit_code: Some(0),
                ..Default::default()
            },
            ProcessOutput {
                exit_code: Some(0),
                stdout: "5\n".into(),
                ..Default::default()
            },
            ProcessOutput {
                exit_code: Some(0),
                ..Default::default()
            },
            ProcessOutput {
                exit_code: Some(1),
                ..Default::default()
            },
        ]));
        let exec = SshExecutor::new(&config(), 2222, runner.clone())
            .unwrap()
            .with_retry(RetryPolicy {
                attempts: 3,
                delays: vec![Duration::ZERO],
            });
        let err = exec.upload(&local, "/tmp/app").await.unwrap_err();
        assert!(err.to_string().contains("could not upload"));
        assert!(err.to_string().contains("3 attempt"));
        assert_eq!(runner.call_count(), 6);
    }

    #[tokio::test]
    async fn upload_retries_after_size_mismatch_then_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("app");
        std::fs::write(&local, b"binary").unwrap();
        let runner = Arc::new(ScriptedRunner::new(vec![
            ProcessOutput {
                exit_code: Some(0),
                ..Default::default()
            },
            ProcessOutput {
                exit_code: Some(0),
                stdout: "3\n".into(),
                ..Default::default()
            },
            ProcessOutput {
                exit_code: Some(0),
                ..Default::default()
            },
            ProcessOutput {
                exit_code: Some(0),
                stdout: "6\n".into(),
                ..Default::default()
            },
        ]));
        let exec = SshExecutor::new(&config(), 2222, runner.clone())
            .unwrap()
            .with_retry(RetryPolicy {
                attempts: 3,
                delays: vec![Duration::ZERO],
            });
        exec.upload(&local, "/tmp/app").await.unwrap();
        assert_eq!(runner.call_count(), 4);
    }

    #[tokio::test]
    async fn upload_does_not_retry_authentication_failure() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("app");
        std::fs::write(&local, b"binary").unwrap();
        let runner = Arc::new(ScriptedRunner::new(vec![ProcessOutput {
            exit_code: Some(255),
            stderr: "Permission denied (publickey,password).".into(),
            ..Default::default()
        }]));
        let exec = SshExecutor::new(&config(), 2222, runner.clone())
            .unwrap()
            .with_retry(RetryPolicy {
                attempts: 3,
                delays: vec![Duration::ZERO],
            });
        let err = exec.upload(&local, "/tmp/app").await.unwrap_err();
        assert!(err.to_string().contains("authentication failed"), "{err}");
        assert_eq!(runner.call_count(), 1);
    }

    #[test]
    fn remote_size_parsing_tolerates_wc_padding() {
        assert_eq!(parse_remote_size("6\n"), Some(6));
        assert_eq!(parse_remote_size("   12345 \n"), Some(12345));
        assert_eq!(parse_remote_size("garbage"), None);
        assert_eq!(parse_remote_size(""), None);
    }

    #[tokio::test]
    async fn upload_rejects_a_missing_local_file() {
        let exec = executor_with(ScriptedRunner::empty());
        let err = exec
            .upload(Path::new("/definitely/missing"), "/tmp/x")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("local file not found"));
    }

    #[test]
    fn strip_mode_rules() {
        assert!(!StripMode::Never.applies(true));
        assert!(StripMode::Always.applies(false));
        assert!(!StripMode::ReleaseOnly.applies(false));
        assert!(StripMode::ReleaseOnly.applies(true));
    }

    #[test]
    fn shell_quote_is_minimal() {
        assert_eq!(shell_quote("/tmp/a-b_c.1"), "/tmp/a-b_c.1");
        assert_eq!(shell_quote("/tmp/a b"), "'/tmp/a b'");
    }
}
