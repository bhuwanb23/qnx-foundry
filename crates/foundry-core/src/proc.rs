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

/// Receives output lines while a process still runs.
pub type LineSink<'a> = &'a mut (dyn FnMut(&str) + Send);

/// Receives output lines tagged by stream (`true` = stderr, `false` =
/// stdout) while a process still runs.
pub type TaggedLineSink<'a> = &'a mut (dyn FnMut(bool, &str) + Send);

/// Runs child processes. The single seam for all external programs.
#[async_trait]
pub trait Runner: Send + Sync {
    /// Runs `spec` to completion or until its timeout.
    async fn run(&self, spec: &CommandSpec) -> Result<ProcessOutput>;

    /// Runs `spec` and passes each output line to `sink` as it arrives.
    ///
    /// The default implementation cannot stream, so it sends the captured
    /// output to the sink at the end. That keeps test doubles simple.
    async fn run_streaming(&self, spec: &CommandSpec, sink: LineSink<'_>) -> Result<ProcessOutput> {
        let output = self.run(spec).await?;
        for line in output.stdout.lines().chain(output.stderr.lines()) {
            sink(line);
        }
        Ok(output)
    }

    /// Runs `spec`, passing each line to `sink` tagged with its stream.
    ///
    /// The default implementation replays captured output after the run
    /// (stdout lines first, then stderr); real runners override to stream
    /// live with correct tagging and interleaving.
    async fn run_streaming_tagged(
        &self,
        spec: &CommandSpec,
        sink: TaggedLineSink<'_>,
    ) -> Result<ProcessOutput> {
        let output = self.run(spec).await?;
        for line in output.stdout.lines() {
            sink(false, line);
        }
        for line in output.stderr.lines() {
            sink(true, line);
        }
        Ok(output)
    }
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

/// Reads whole lines, sends each one to `tx` tagged with its stream, and
/// returns the full text.
async fn read_lines<R>(
    pipe: Option<R>,
    is_stderr: bool,
    tx: tokio::sync::mpsc::UnboundedSender<(bool, String)>,
) -> String
where
    R: tokio::io::AsyncRead + Unpin,
{
    use tokio::io::AsyncBufReadExt;

    let mut all = String::new();
    let Some(pipe) = pipe else {
        return all;
    };
    let mut lines = tokio::io::BufReader::new(pipe).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        all.push_str(&line);
        all.push('\n');
        let _ = tx.send((is_stderr, line));
    }
    all
}

fn spawn_child(spec: &CommandSpec) -> Result<tokio::process::Child> {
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
    cmd.spawn().with_context(|| {
        format!(
            "could not start {} (check the path or install the package)",
            spec.program.display()
        )
    })
}

#[async_trait]
impl Runner for SystemRunner {
    async fn run(&self, spec: &CommandSpec) -> Result<ProcessOutput> {
        let started = Instant::now();
        let mut child = spawn_child(spec)?;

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

    async fn run_streaming(&self, spec: &CommandSpec, sink: LineSink<'_>) -> Result<ProcessOutput> {
        stream_child(spec, |_, line| sink(line)).await
    }

    async fn run_streaming_tagged(
        &self,
        spec: &CommandSpec,
        sink: TaggedLineSink<'_>,
    ) -> Result<ProcessOutput> {
        stream_child(spec, |is_stderr, line| sink(is_stderr, line)).await
    }
}

/// Runs a child, forwarding tagged lines to `sink` as they arrive and
/// enforcing `spec.timeout_secs` (kill on expiry, `timed_out` reported).
async fn stream_child<F>(spec: &CommandSpec, mut sink: F) -> Result<ProcessOutput>
where
    F: FnMut(bool, &str),
{
    let started = Instant::now();
    let mut child = spawn_child(spec)?;

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(bool, String)>();
    let stdout_task = tokio::spawn(read_lines(child.stdout.take(), false, tx.clone()));
    let stderr_task = tokio::spawn(read_lines(child.stderr.take(), true, tx.clone()));
    drop(tx);

    let deadline = Instant::now() + Duration::from_secs(spec.timeout_secs);
    let mut lines_open = true;
    let mut exited: Option<(Option<i32>, bool)> = None;
    loop {
        tokio::select! {
            line = rx.recv(), if lines_open => match line {
                Some((is_stderr, line)) => sink(is_stderr, &line),
                None => {
                    lines_open = false;
                    if exited.is_some() {
                        break;
                    }
                }
            },
            // Guarded so wait() is only polled until the exit is recorded.
            // After exit we keep draining `rx` until the reader tasks close
            // it: breaking on wait() alone would drop lines still queued in
            // the channel (the readers finish, but the sink never sees them).
            status = child.wait(), if exited.is_none() => {
                let code = status.ok().and_then(|s| s.code());
                exited = Some((code, false));
                if !lines_open {
                    break;
                }
            }
            _ = tokio::time::sleep_until(deadline.into()), if exited.is_none() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                exited = Some((None, true));
                if !lines_open {
                    break;
                }
            }
        }
    }
    let (exit_code, timed_out) = exited.unwrap_or((None, false));

    // The line readers return the full text as String.
    let stdout = stdout_task.await.unwrap_or_default();
    let stderr = stderr_task.await.unwrap_or_default();

    Ok(ProcessOutput {
        exit_code,
        stdout,
        stderr,
        duration_ms: started.elapsed().as_millis() as u64,
        timed_out,
    })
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
    async fn streaming_sees_lines_before_exit() {
        let mut seen = Vec::new();
        let mut sink = |line: &str| seen.push(line.to_string());
        let out = SystemRunner::new()
            .run_streaming(&shell("echo one && echo two 1>&2"), &mut sink)
            .await
            .unwrap();
        assert!(out.success(), "stderr: {}", out.stderr);
        let trimmed: Vec<&str> = seen.iter().map(|l| l.trim()).collect();
        assert!(trimmed.contains(&"one"), "lines: {seen:?}");
        assert!(trimmed.contains(&"two"), "lines: {seen:?}");
        assert!(out.stdout.contains("one"));
        assert!(out.stderr.contains("two"));
    }

    #[tokio::test]
    async fn streaming_delivers_all_lines_past_child_exit() {
        // Regression: the stream loop used to break on child.wait() without
        // draining the channel, dropping lines queued at exit. Emit far more
        // than a pipe buffer holds so lines are still in flight at exit.
        const N: u32 = 15_000;
        let script = if cfg!(windows) {
            format!("for /L %i in (1,1,{N}) do @echo line%i")
        } else {
            format!("seq 1 {N}")
        };
        let mut count = 0usize;
        let mut sink = |_is_stderr: bool, _line: &str| count += 1;
        let out = SystemRunner::new()
            .run_streaming_tagged(&shell(&script).timeout_secs(120), &mut sink)
            .await
            .unwrap();
        assert!(out.success(), "stderr: {}", out.stderr);
        assert_eq!(count, N as usize, "sink must see every streamed line");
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
