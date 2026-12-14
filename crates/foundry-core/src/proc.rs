//! Process execution with timeouts and separate output capture.
//!
//! Every component that starts a child process (`qcc`, `cmake`, `ssh`,
//! `qemu`) goes through a [`Runner`]. Tests inject
//! [`crate::testing::ScriptedRunner`] instead of starting real programs.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;

/// Default timeout for one child process, in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 300;

/// A fully described child process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandSpec {
    /// Program to start (absolute path or a name found on `PATH`).
    pub program: PathBuf,
    /// Arguments, already ordered.
    #[serde(default)]
    pub args: Vec<String>,
    /// Working directory. Defaults to the current directory.
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    /// Extra environment variables for the child only.
    #[serde(default)]
    pub env: Vec<(String, String)>,
    /// Kill the child after this many seconds.
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
}

fn default_timeout_secs() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

impl CommandSpec {
    /// Starts a spec for `program` with the default timeout.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            cwd: None,
            env: Vec::new(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        }
    }

    /// Adds one argument.
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    /// Adds one argument taken from a filesystem path.
    pub fn arg_path(mut self, path: impl AsRef<std::path::Path>) -> Self {
        self.args.push(path.as_ref().to_string_lossy().into_owned());
        self
    }

    /// Adds many arguments in order.
    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Sets the working directory.
    pub fn cwd(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cwd = Some(dir.into());
        self
    }

    /// Adds one environment variable.
    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// Overrides the timeout.
    pub fn timeout_secs(mut self, secs: u64) -> Self {
        self.timeout_secs = secs.max(1);
        self
    }

    /// One-line rendering for logs and reports.
    pub fn display(&self) -> String {
        let mut out = self.program.display().to_string();
        for arg in &self.args {
            out.push(' ');
            if arg.contains(' ') {
                out.push('"');
                out.push_str(arg);
                out.push('"');
            } else {
                out.push_str(arg);
            }
        }
        out
    }
}

/// Captured result of one child process.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessOutput {
    /// Exit code, or `None` when the process was killed or never started.
    pub exit_code: Option<i32>,
    /// Captured standard output.
    pub stdout: String,
    /// Captured standard error.
    pub stderr: String,
    /// Wall-clock duration in milliseconds.
    pub duration_ms: u64,
    /// True when the timeout fired and the process was killed.
    pub timed_out: bool,
}

impl ProcessOutput {
    /// A successful run exits with 0 and did not time out.
    pub fn success(&self) -> bool {
        !self.timed_out && self.exit_code == Some(0)
    }

    /// Exit code rendered for humans (`timeout`, `killed`, or the number).
    pub fn exit_label(&self) -> String {
        match (self.timed_out, self.exit_code) {
            (true, _) => "timeout".to_string(),
            (false, Some(code)) => code.to_string(),
            (false, None) => "killed".to_string(),
        }
    }
}

/// Runs child processes. The single seam for all external programs.
#[async_trait]
pub trait Runner: Send + Sync {
    /// Runs `spec` to completion or until its timeout.
    async fn run(&self, spec: &CommandSpec) -> Result<ProcessOutput>;
}

/// Real runner: starts the program and captures stdout and stderr.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemRunner;

impl SystemRunner {
    /// Creates a runner.
    pub fn new() -> Self {
        Self
    }
}

async fn read_pipe<R>(pipe: Option<R>) -> Vec<u8>
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut buf = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.read_to_end(&mut buf).await;
    }
    buf
}

#[async_trait]
impl Runner for SystemRunner {
    async fn run(&self, spec: &CommandSpec) -> Result<ProcessOutput> {
        let mut cmd = tokio::process::Command::new(&spec.program);
        cmd.args(&spec.args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        if let Some(cwd) = &spec.cwd {
            cmd.current_dir(cwd);
        }
        for (key, value) in &spec.env {
            cmd.env(key, value);
        }

        let started = Instant::now();
        let mut child = cmd.spawn().with_context(|| {
            format!(
                "could not start {} (check the path or install the package)",
                spec.program.display()
            )
        })?;

        let stdout_task = tokio::spawn(read_pipe(child.stdout.take()));
        let stderr_task = tokio::spawn(read_pipe(child.stderr.take()));

        let wait = tokio::time::timeout(Duration::from_secs(spec.timeout_secs), child.wait()).await;
        let (exit_code, timed_out) = match wait {
            Ok(status) => (status.ok().and_then(|s| s.code()), false),
            Err(_) => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                (None, true)
            }
        };

        let stdout = String::from_utf8_lossy(&stdout_task.await.unwrap_or_default()).into_owned();
        let stderr = String::from_utf8_lossy(&stderr_task.await.unwrap_or_default()).into_owned();

        Ok(ProcessOutput {
            exit_code,
            stdout,
            stderr,
            duration_ms: started.elapsed().as_millis() as u64,
            timed_out,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str) -> CommandSpec {
        if cfg!(windows) {
            CommandSpec::new("cmd").args(["/C", script])
        } else {
            CommandSpec::new("sh").args(["-c", script])
        }
    }

    #[tokio::test]
    async fn captures_stdout_and_exit_code() {
        let out = SystemRunner::new().run(&shell("echo hello")).await.unwrap();
        assert!(out.success(), "stderr: {}", out.stderr);
        assert!(out.stdout.contains("hello"));
        assert_eq!(out.exit_code, Some(0));
    }

    #[tokio::test]
    async fn failure_keeps_exit_code_and_stderr() {
        let out = SystemRunner::new()
            .run(&shell("echo bad 1>&2 & exit 3"))
            .await
            .unwrap();
        assert!(!out.success());
        assert!(out.exit_code.is_some());
        assert!(!out.stderr.trim().is_empty());
    }

    #[tokio::test]
    async fn timeout_kills_the_child() {
        let spec = if cfg!(windows) {
            CommandSpec::new("cmd")
                .args(["/C", "ping -n 6 127.0.0.1 > NUL"])
                .timeout_secs(1)
        } else {
            CommandSpec::new("sh")
                .args(["-c", "sleep 5"])
                .timeout_secs(1)
        };
        let out = SystemRunner::new().run(&spec).await.unwrap();
        assert!(out.timed_out);
        assert!(!out.success());
        assert_eq!(out.exit_label(), "timeout");
    }

    #[tokio::test]
    async fn missing_program_is_a_clear_error() {
        let err = SystemRunner::new()
            .run(&CommandSpec::new("foundry-no-such-program-xyz"))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("could not start"));
    }

    #[test]
    fn display_quotes_arguments_with_spaces() {
        let spec = CommandSpec::new("/usr/bin/qcc").arg("-o").arg("my out");
        assert_eq!(spec.display(), "/usr/bin/qcc -o \"my out\"");
    }
}
