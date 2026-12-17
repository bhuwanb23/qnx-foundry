//! Guest operations over SSH/SCP: binary deployment (spec 8.5) and remote
//! test execution with pass/fail capture (spec 8.6).
//!
//! All process execution goes through [`crate::ssh::SshExecutor`] command
//! specs and the [`crate::proc::Runner`] seam, so tests script fake runners
//! instead of needing a live guest. Callers gate entry with
//! [`require_running_instance`], which enforces the shared pre-checks
//! (state READY, QEMU process alive) for deploy/test/shell.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde::Serialize;

use crate::proc::{ProcessOutput, TaggedLineSink};
use crate::qemu::{InstanceState, InstanceStatus, InstanceStore, PreflightError};
use crate::ssh::{is_connection_failure, shell_quote, SshExecutor};

/// Loads instance `name`, requiring READY status and a live QEMU process
/// (spec 8.5 pre-deployment checks, reused by 8.6/8.7). When the process
/// has died since boot, the state file is persisted as ERROR before failing.
/// Preflight failures carry [`PreflightError`] so callers map them to
/// exit code 2.
pub fn require_running_instance(
    store: &InstanceStore,
    name: &str,
    alive: impl Fn(u32) -> bool,
) -> Result<InstanceState> {
    let Some(mut state) = store.load(name)? else {
        return Err(PreflightError(format!(
            "Instance '{name}' is not running. Start it with: `foundry qemu boot {name}`"
        ))
        .into());
    };
    if state.status != InstanceStatus::Ready {
        return Err(PreflightError(format!(
            "Instance '{name}' is not running (status {}). Start it with: `foundry qemu boot {name}`",
            state.status.as_str()
        ))
        .into());
    }
    let pid = state.pid;
    let dead = match pid {
        Some(pid) => !alive(pid),
        None => true,
    };
    if dead {
        state.status = InstanceStatus::Error;
        state.pid = None;
        state.touch();
        store.save(&state)?;
        return Err(PreflightError(format!(
            "Instance '{name}' was running but the QEMU process (PID {}) has exited. The instance is no longer available.",
            pid.map(|p| p.to_string()).unwrap_or_else(|| "?".into())
        ))
        .into());
    }
    Ok(state)
}

/// Default guest destination for a deployed source: `/tmp/<basename>`
/// (spec 8.5; writable without root and always executable on QNX images).
pub fn default_dest(source: &Path) -> String {
    let base = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "binary".to_string());
    format!("/tmp/{base}")
}

/// Total size of a file, or of a directory tree (best effort: unreadable
/// entries count as zero; symlinks are not followed).
pub fn source_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let entry_path = entry.path();
            match std::fs::symlink_metadata(&entry_path) {
                Ok(m) if m.is_dir() => stack.push(entry_path),
                Ok(m) => total += m.len(),
                Err(_) => {}
            }
        }
    }
    total
}

/// Options for [`deploy`] (spec 8.5 flags, resolved by the caller).
#[derive(Debug, Clone)]
pub struct DeployOptions {
    /// Host-side file or directory to transfer.
    pub source: PathBuf,
    /// Guest destination; `None` resolves to `/tmp/<basename>`.
    pub dest: Option<String>,
    /// Deploy a directory tree with `scp -r`.
    pub recursive: bool,
    /// Run guest `strip` after transfer (best effort).
    pub strip: bool,
    /// Sleeps between connection-failure retries (tests pass zero delays;
    /// the CLI passes the spec's 2 s / 4 s).
    pub retry_delays: Vec<Duration>,
}

impl Default for DeployOptions {
    fn default() -> Self {
        Self {
            source: PathBuf::new(),
            dest: None,
            recursive: false,
            strip: false,
            retry_delays: vec![Duration::from_secs(2), Duration::from_secs(4)],
        }
    }
}

/// Outcome of a successful [`deploy`].
#[derive(Debug, Clone, Serialize)]
pub struct DeployReport {
    /// Instance the binary was deployed to.
    pub instance: String,
    /// Host source path, as given.
    pub source: String,
    /// Guest destination path.
    pub dest: String,
    /// Bytes transferred (file length, or tree total for directories).
    pub size_bytes: u64,
    /// Wall-clock transfer time including retries and chmod.
    pub duration_ms: u64,
    /// Host SSH port of the instance.
    pub port: u16,
    /// Guest user the transfer logged in as.
    pub user: String,
    /// Non-fatal notes (e.g. guest `strip` unavailable).
    pub warnings: Vec<String>,
}

fn auth_failed(stderr: &str) -> bool {
    stderr.to_lowercase().contains("permission denied")
}

/// Deploys `opts.source` to the running instance behind `executor`
/// (spec 8.5): SCP with connection-failure retries (3 attempts),
/// then `chmod +x` on the guest, optional best-effort `strip`, and a
/// `last_active_utc` touch. The caller must have passed
/// [`require_running_instance`] for the same instance first.
pub async fn deploy(
    executor: &SshExecutor,
    store: &InstanceStore,
    instance: &str,
    opts: &DeployOptions,
) -> Result<DeployReport> {
    let started = Instant::now();
    if !opts.source.exists() {
        return Err(PreflightError(format!(
            "source file not found: {}",
            opts.source.display()
        ))
        .into());
    }
    let is_dir = opts
        .source
        .metadata()
        .with_context(|| format!("could not read {}", opts.source.display()))?
        .is_dir();
    if is_dir && !opts.recursive {
        return Err(PreflightError(format!(
            "{} is a directory; pass --recursive to deploy the whole tree",
            opts.source.display()
        ))
        .into());
    }
    let dest = opts
        .dest
        .clone()
        .unwrap_or_else(|| default_dest(&opts.source));
    let mut spec = if is_dir {
        executor.upload_recursive_command(&opts.source, &dest)
    } else {
        executor.upload_command(&opts.source, &dest)
    };
    // Large transfers must not die at the generic 300 s subprocess cap.
    spec = spec.timeout_secs(3600);

    let runner = executor.runner();
    let mut attempt = 0u32;
    loop {
        attempt += 1;
        let out = runner.run(&spec).await?;
        if out.success() {
            break;
        }
        if auth_failed(&out.stderr) {
            bail!(
                "SSH authentication failed. Ensure the QNX image has root login enabled or specify --key <path>\n{}",
                out.stderr.trim()
            );
        }
        if is_connection_failure(&out) && attempt < 3 {
            let delay = opts
                .retry_delays
                .get((attempt - 1) as usize)
                .or_else(|| opts.retry_delays.last())
                .copied()
                .unwrap_or(Duration::from_secs(2));
            tracing::debug!(
                attempt,
                "scp connection failed; retrying after {delay:?}"
            );
            tokio::time::sleep(delay).await;
            continue;
        }
        bail!(
            "scp failed (exit {}): {}",
            out.exit_label(),
            out.stderr.trim()
        );
    }

    executor
        .run_checked(&format!("chmod +x {}", shell_quote(&dest)))
        .await
        .with_context(|| format!("deployed to {dest} but chmod +x failed"))?;

    let mut warnings = Vec::new();
    if opts.strip {
        let stripped = executor
            .run(&format!("strip {}", shell_quote(&dest)))
            .await?;
        if !stripped.success() {
            warnings.push(
                "strip is not available on the guest; binary was deployed unstripped".to_string(),
            );
        }
    }

    if let Some(mut state) = store.load(instance)? {
        state.touch();
        store.save(&state)?;
    }

    Ok(DeployReport {
        instance: instance.to_string(),
        source: opts.source.display().to_string(),
        dest,
        size_bytes: source_size(&opts.source),
        duration_ms: started.elapsed().as_millis() as u64,
        port: executor.port(),
        user: executor.user().to_string(),
        warnings,
    })
}

/// Creates a guest directory tree (`mkdir -p remote_dir`).
///
/// Shared with foundry-port's multi-artifact deployer (spec 8.11),
/// which needs the whole remote directory to exist before uploading;
/// [`deploy`] transfers to a single file path instead.
pub async fn mkdir_p(executor: &SshExecutor, remote_dir: &str) -> Result<()> {
    executor
        .run_checked(&format!("mkdir -p {remote_dir}"))
        .await?;
    Ok(())
}

/// Uploads one artifact and marks it executable: arrival-verified
/// [`SshExecutor::upload`] (one retry) then guest `chmod +x`.
///
/// Shared with foundry-port's deployer (spec 8.11). [`deploy`] does not
/// use this: `qemu deploy` needs its own spec-shaped 3-attempt retry
/// loop with attempt/duration reporting, while the port pipeline keeps
/// `upload()`'s verify semantics. Paths are interpolated unquoted,
/// matching the port pipeline's long-standing behavior.
pub async fn upload_and_chmod(executor: &SshExecutor, source: &Path, dest: &str) -> Result<()> {
    executor.upload(source, dest).await?;
    executor
        .run_checked(&format!("chmod +x {dest}"))
        .await?;
    Ok(())
}

/// Wraps a raw guest shell command with the guest `timeout` utility
/// (`timeout -s KILL <n>s <command>`), returning it unchanged when
/// `timeout_secs` is 0. Shared with foundry-port's smoke runner
/// (spec 8.11); [`build_remote_command`] builds the `qemu test`
/// equivalent inline because it also handles quoting and env prefixes.
pub fn wrap_with_timeout(command: &str, timeout_secs: u32) -> String {
    if timeout_secs > 0 {
        format!("timeout -s KILL {timeout_secs}s {command}")
    } else {
        command.to_string()
    }
}

/// Verdict of a remote test run (spec 8.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TestVerdict {
    /// Remote command exited 0 (or a `--pass-on-exit` code).
    Pass,
    /// Remote command exited non-zero.
    Fail,
    /// The timeout fired before the remote command exited.
    Timeout,
    /// SSH never connected (exit 255).
    ConnectError,
    /// The deploy step failed before execution.
    DeployError,
}

impl TestVerdict {
    /// Spec spelling (`PASS`, `CONNECT_ERROR`, ...).
    pub fn as_str(self) -> &'static str {
        match self {
            TestVerdict::Pass => "PASS",
            TestVerdict::Fail => "FAIL",
            TestVerdict::Timeout => "TIMEOUT",
            TestVerdict::ConnectError => "CONNECT_ERROR",
            TestVerdict::DeployError => "DEPLOY_ERROR",
        }
    }
}

/// Options for [`run_test`] (spec 8.6 flags, resolved by the caller).
#[derive(Debug, Clone)]
pub struct TestOptions {
    /// Host-side binary to deploy (unless `no_deploy`) and execute.
    pub source: PathBuf,
    /// Guest destination; `None` resolves to `/tmp/<basename>`.
    pub dest: Option<String>,
    /// Arguments passed to the remote binary.
    pub args: Vec<String>,
    /// Environment variables injected as `KEY=VALUE` prefixes.
    pub env: Vec<(String, String)>,
    /// Execution timeout in seconds (guest `timeout` + host deadline).
    pub timeout_secs: u64,
    /// Additional exit codes treated as PASS.
    pub pass_on_exit: Vec<i32>,
    /// Skip the deploy step; binary is assumed present at `dest`.
    pub no_deploy: bool,
    /// Connection-retry sleeps for the deploy step (zero in tests).
    pub deploy_retry_delays: Vec<Duration>,
}

impl Default for TestOptions {
    fn default() -> Self {
        Self {
            source: PathBuf::new(),
            dest: None,
            args: Vec::new(),
            env: Vec::new(),
            timeout_secs: 30,
            pass_on_exit: Vec::new(),
            no_deploy: false,
            deploy_retry_delays: vec![Duration::from_secs(2), Duration::from_secs(4)],
        }
    }
}

/// Outcome of [`run_test`]; serializes to the spec's JSON shape.
#[derive(Debug, Clone, Serialize)]
pub struct TestReport {
    /// Pass/fail verdict.
    pub verdict: TestVerdict,
    /// Remote exit code (`null` when killed or never executed).
    pub exit_code: Option<i32>,
    /// Remote execution wall time in milliseconds.
    pub duration_ms: u64,
    /// Guest path of the executed binary.
    pub binary: String,
    /// Instance the test ran on.
    pub instance: String,
    /// Captured stdout.
    pub stdout: String,
    /// Captured stderr.
    pub stderr: String,
    /// Timeout budget in milliseconds.
    pub timeout_ms: u64,
    /// Deploy step wall time in milliseconds (0 when skipped).
    pub deploy_duration_ms: u64,
}

/// True when `key` is a valid POSIX environment variable name.
pub fn validate_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Builds the remote command line: environment prefix, guest `timeout`
/// wrap, quoted destination and arguments (spec 8.6).
pub fn build_remote_command(
    dest: &str,
    args: &[String],
    env: &[(String, String)],
    timeout_secs: u64,
) -> String {
    let mut parts: Vec<String> = env
        .iter()
        .map(|(k, v)| format!("{k}={}", shell_quote(v)))
        .collect();
    parts.push("timeout".to_string());
    parts.push(timeout_secs.to_string());
    parts.push(shell_quote(dest));
    parts.extend(args.iter().map(|a| shell_quote(a)));
    parts.join(" ")
}

/// Maps a finished remote run to a verdict (spec 8.6 precedence):
/// pass-set first, then timeout (host kill or guest `timeout` exit 124),
/// then SSH connect error (255), else FAIL.
pub fn verdict_for(out: &ProcessOutput, pass_on_exit: &[i32]) -> TestVerdict {
    if let Some(code) = out.exit_code {
        if code == 0 || pass_on_exit.contains(&code) {
            return TestVerdict::Pass;
        }
    }
    if out.timed_out || out.exit_code == Some(124) {
        return TestVerdict::Timeout;
    }
    if out.exit_code == Some(255) {
        return TestVerdict::ConnectError;
    }
    TestVerdict::Fail
}

/// Deploys (unless skipped) and executes the binary on the guest,
/// returning the verdict report (spec 8.6). Deploy failures come back as
/// a `DEPLOY_ERROR` report, not an `Err`. When `sink` is given, remote
/// output lines stream to it tagged by stream while still being captured.
/// The caller must have passed [`require_running_instance`] first.
pub async fn run_test(
    executor: &SshExecutor,
    store: &InstanceStore,
    instance: &str,
    opts: &TestOptions,
    sink: Option<TaggedLineSink<'_>>,
) -> Result<TestReport> {
    for (key, _) in &opts.env {
        if !validate_env_key(key) {
            return Err(PreflightError(format!(
                "invalid environment variable name '{key}'"
            ))
            .into());
        }
    }
    let dest = opts
        .dest
        .clone()
        .unwrap_or_else(|| default_dest(&opts.source));
    let started = Instant::now();
    let mut deploy_duration_ms = 0u64;

    if !opts.no_deploy {
        let deploy_opts = DeployOptions {
            source: opts.source.clone(),
            dest: Some(dest.clone()),
            recursive: false,
            strip: false,
            retry_delays: opts.deploy_retry_delays.clone(),
        };
        match deploy(executor, store, instance, &deploy_opts).await {
            Ok(report) => deploy_duration_ms = report.duration_ms,
            Err(err) => {
                return Ok(TestReport {
                    verdict: TestVerdict::DeployError,
                    exit_code: None,
                    duration_ms: started.elapsed().as_millis() as u64,
                    binary: dest,
                    instance: instance.to_string(),
                    stdout: String::new(),
                    stderr: format!("{err:#}"),
                    timeout_ms: opts.timeout_secs * 1000,
                    deploy_duration_ms,
                });
            }
        }
    }

    let remote = build_remote_command(&dest, &opts.args, &opts.env, opts.timeout_secs);
    let mut spec = executor.ssh_command(&remote);
    // Host-side deadline mirrors the guest `timeout` (spec 8.6 fallback
    // when the guest lacks `timeout`): whichever fires first, the verdict
    // is TIMEOUT.
    spec = spec.timeout_secs(opts.timeout_secs);
    let runner = executor.runner();
    let out = match sink {
        Some(s) => runner.run_streaming_tagged(&spec, s).await?,
        None => runner.run(&spec).await?,
    };
    let verdict = verdict_for(&out, &opts.pass_on_exit);

    if let Some(mut state) = store.load(instance)? {
        state.touch();
        store.save(&state)?;
    }

    Ok(TestReport {
        verdict,
        exit_code: out.exit_code,
        duration_ms: out.duration_ms,
        binary: dest,
        instance: instance.to_string(),
        stdout: out.stdout,
        stderr: out.stderr,
        timeout_ms: opts.timeout_secs * 1000,
        deploy_duration_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::proc::{CommandSpec, Runner};
    use async_trait::async_trait;
    use std::sync::{Arc, Mutex};

    /// Scriptable runner: records every spec, answers via `handler`.
    struct ScriptRunner {
        calls: Mutex<Vec<CommandSpec>>,
        handler: Box<dyn Fn(&CommandSpec) -> ProcessOutput + Send + Sync>,
    }

    impl ScriptRunner {
        fn new(handler: impl Fn(&CommandSpec) -> ProcessOutput + Send + Sync + 'static) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                handler: Box::new(handler),
            }
        }
        fn programs(&self) -> Vec<String> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .map(|c| c.program.to_string_lossy().into_owned())
                .collect()
        }
        fn count(&self, program: &str) -> usize {
            self.programs().iter().filter(|p| *p == program).count()
        }
    }

    #[async_trait]
    impl Runner for ScriptRunner {
        async fn run(&self, spec: &CommandSpec) -> Result<ProcessOutput> {
            self.calls.lock().unwrap().push(spec.clone());
            Ok((self.handler)(spec))
        }
    }

    fn out(code: i32, stdout: &str, stderr: &str) -> ProcessOutput {
        ProcessOutput {
            exit_code: Some(code),
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            duration_ms: 5,
            timed_out: false,
        }
    }

    fn harness(
        handler: impl Fn(&CommandSpec) -> ProcessOutput + Send + Sync + 'static,
    ) -> (tempfile::TempDir, InstanceStore, Arc<ScriptRunner>, SshExecutor, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path().join("instances"));
        let image = dir.path().join("qnx.img");
        std::fs::write(&image, b"img").unwrap();
        let mut state = InstanceState {
            name: "default".into(),
            status: InstanceStatus::Ready,
            pid: Some(4242),
            ssh_port: 10022,
            qmp_port: None,
            arch: crate::config::Arch::X86_64,
            image_path: image.clone(),
            boot_time_utc: "2026-01-01T00:00:00Z".into(),
            last_active_utc: "2000-01-01T00:00:00Z".into(),
            kvm_enabled: false,
            memory_mb: 512,
            extra_flags: Vec::new(),
            foundry_version: "0.1.0".into(),
        };
        state.touch();
        // Keep the sentinel old value so touch assertions can see a change.
        state.last_active_utc = "2000-01-01T00:00:00Z".into();
        store.save(&state).unwrap();
        let runner = Arc::new(ScriptRunner::new(handler));
        let mut config = Config::default();
        config.ssh.retries = 0;
        let executor = SshExecutor::new(&config, 10022, runner.clone()).unwrap();
        let source = dir.path().join("myapp");
        std::fs::write(&source, b"binary-bytes").unwrap();
        (dir, store, runner, executor, source)
    }

    fn zero_retry() -> Vec<Duration> {
        vec![Duration::ZERO, Duration::ZERO]
    }

    #[test]
    fn require_running_rejects_not_running_and_marks_dead() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        let err = require_running_instance(&store, "ghost", |_| true).unwrap_err();
        assert!(err.downcast_ref::<PreflightError>().is_some());
        assert!(err.to_string().contains("is not running"), "{err}");

        let (_d, store, _r, _e, _s) = harness(|_| out(0, "", ""));
        let err = require_running_instance(&store, "default", |_| false).unwrap_err();
        assert!(err.to_string().contains("has exited"), "{err}");
        assert!(err.to_string().contains("4242"), "{err}");
        let saved = store.load("default").unwrap().unwrap();
        assert_eq!(saved.status, InstanceStatus::Error);
        assert_eq!(saved.pid, None);

        let ok = require_running_instance(&store, "default", |_| true);
        assert!(ok.is_err(), "ERROR state must not pass the READY check");
    }

    #[test]
    fn require_running_accepts_live_ready() {
        let (_d, store, _r, _e, _s) = harness(|_| out(0, "", ""));
        let state = require_running_instance(&store, "default", |pid| pid == 4242).unwrap();
        assert_eq!(state.ssh_port, 10022);
    }

    #[tokio::test]
    async fn deploy_happy_path_chmods_and_touches() {
        let (_d, store, runner, executor, source) = harness(|spec| {
            let _ = spec;
            out(0, "", "")
        });
        let report = deploy(
            &executor,
            &store,
            "default",
            &DeployOptions {
                source: source.clone(),
                retry_delays: zero_retry(),
                ..DeployOptions::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(report.dest, "/tmp/myapp");
        assert_eq!(report.size_bytes, 12);
        assert_eq!(report.port, 10022);
        assert_eq!(report.user, "root");
        assert!(report.warnings.is_empty());
        assert_eq!(runner.count("scp"), 1);
        let ssh_calls = runner
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.program.to_string_lossy() == "ssh")
            .map(|c| c.args.join(" "))
            .collect::<Vec<_>>();
        assert!(
            ssh_calls.iter().any(|a| a.contains("chmod +x /tmp/myapp")),
            "chmod not issued: {ssh_calls:?}"
        );
        let saved = store.load("default").unwrap().unwrap();
        assert_ne!(saved.last_active_utc, "2000-01-01T00:00:00Z");
        // Spec-exact SCP flags.
        let scp = runner
            .calls
            .lock()
            .unwrap()
            .iter()
            .find(|c| c.program.to_string_lossy() == "scp")
            .unwrap()
            .args
            .join(" ");
        for flag in [
            "StrictHostKeyChecking=no",
            "UserKnownHostsFile=/dev/null",
            "LogLevel=ERROR",
            "10022",
        ] {
            assert!(scp.contains(flag), "scp spec missing {flag}: {scp}");
        }
    }

    #[tokio::test]
    async fn deploy_retries_connection_failures_twice_then_succeeds() {
        let scp_attempts = Arc::new(Mutex::new(0u32));
        let counter = scp_attempts.clone();
        let (_d, store, runner, executor, source) = harness(move |spec| {
            if spec.program.to_string_lossy() == "scp" {
                let mut n = counter.lock().unwrap();
                *n += 1;
                if *n < 3 {
                    return out(255, "", "Connection refused");
                }
            }
            out(0, "", "")
        });
        let report = deploy(
            &executor,
            &store,
            "default",
            &DeployOptions {
                source,
                retry_delays: zero_retry(),
                ..DeployOptions::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(report.dest, "/tmp/myapp");
        assert_eq!(runner.count("scp"), 3);
        assert_eq!(*scp_attempts.lock().unwrap(), 3);
    }

    #[tokio::test]
    async fn deploy_auth_failure_is_not_retried() {
        let (_d, store, runner, executor, source) = harness(|spec| {
            if spec.program.to_string_lossy() == "scp" {
                return out(255, "", "Permission denied (publickey).");
            }
            out(0, "", "")
        });
        let err = deploy(
            &executor,
            &store,
            "default",
            &DeployOptions {
                source,
                retry_delays: zero_retry(),
                ..DeployOptions::default()
            },
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("authentication failed"), "{err}");
        assert_eq!(runner.count("scp"), 1);
    }

    #[tokio::test]
    async fn deploy_strip_unavailable_warns_but_succeeds() {
        let (_d, store, _runner, executor, source) = harness(|spec| {
            let joined = spec.args.join(" ");
            if joined.contains("strip /tmp/myapp") {
                return out(127, "", "strip: command not found");
            }
            out(0, "", "")
        });
        let report = deploy(
            &executor,
            &store,
            "default",
            &DeployOptions {
                source,
                strip: true,
                retry_delays: zero_retry(),
                ..DeployOptions::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(report.warnings.len(), 1);
        assert!(report.warnings[0].contains("strip"));
    }

    #[tokio::test]
    async fn deploy_missing_source_is_preflight() {
        let (_d, store, runner, executor, _s) = harness(|_| out(0, "", ""));
        let err = deploy(
            &executor,
            &store,
            "default",
            &DeployOptions {
                source: PathBuf::from("/nope/missing.bin"),
                ..DeployOptions::default()
            },
        )
        .await
        .unwrap_err();
        assert!(err.downcast_ref::<PreflightError>().is_some(), "{err}");
        assert!(runner.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn remote_command_quoting_and_env() {
        let cmd = build_remote_command(
            "/tmp/my app",
            &["--name".into(), "a b".into()],
            &[("FOO".into(), "x y".into())],
            30,
        );
        assert_eq!(cmd, "FOO='x y' timeout 30 '/tmp/my app' --name 'a b'");
        assert!(validate_env_key("FOO_BAR1"));
        assert!(!validate_env_key("1BAD"));
        assert!(!validate_env_key("A-B"));
        assert!(!validate_env_key(""));
    }

    #[test]
    fn verdict_mapping_covers_all_outcomes() {
        let cases = [
            (out(0, "", ""), vec![], TestVerdict::Pass),
            (out(3, "", ""), vec![3], TestVerdict::Pass),
            (out(1, "", ""), vec![], TestVerdict::Fail),
            (out(255, "", "refused"), vec![], TestVerdict::ConnectError),
            (out(124, "", ""), vec![], TestVerdict::Timeout),
            (out(124, "", ""), vec![124], TestVerdict::Pass),
        ];
        for (output, pass, want) in cases {
            assert_eq!(verdict_for(&output, &pass), want, "exit {:?}", output.exit_code);
        }
        let mut timed = out(0, "", "");
        timed.timed_out = true;
        timed.exit_code = None;
        assert_eq!(verdict_for(&timed, &[]), TestVerdict::Timeout);
    }

    #[tokio::test]
    async fn run_test_pass_with_capture() {
        let (_d, store, _runner, executor, source) = harness(|spec| {
            let joined = spec.args.join(" ");
            if joined.contains("chmod") {
                out(0, "", "")
            } else {
                out(0, "hello from guest\n", "")
            }
        });
        let report = run_test(
            &executor,
            &store,
            "default",
            &TestOptions {
                source,
                deploy_retry_delays: zero_retry(),
                ..TestOptions::default()
            },
            None,
        )
        .await
        .unwrap();
        assert_eq!(report.verdict, TestVerdict::Pass);
        assert_eq!(report.exit_code, Some(0));
        assert_eq!(report.stdout, "hello from guest\n");
        assert_eq!(report.binary, "/tmp/myapp");
        assert_eq!(report.instance, "default");
        assert_eq!(report.timeout_ms, 30_000);
    }

    #[tokio::test]
    async fn run_test_no_deploy_skips_scp() {
        let (_d, store, runner, executor, source) = harness(|_| out(0, "", ""));
        let report = run_test(
            &executor,
            &store,
            "default",
            &TestOptions {
                source,
                no_deploy: true,
                ..TestOptions::default()
            },
            None,
        )
        .await
        .unwrap();
        assert_eq!(report.verdict, TestVerdict::Pass);
        assert_eq!(report.deploy_duration_ms, 0);
        assert_eq!(runner.count("scp"), 0);
    }

    #[tokio::test]
    async fn run_test_deploy_failure_is_deploy_error() {
        let (_d, store, runner, executor, source) = harness(|spec| {
            if spec.program.to_string_lossy() == "scp" {
                return out(1, "", "No space left on device");
            }
            out(0, "", "")
        });
        let report = run_test(
            &executor,
            &store,
            "default",
            &TestOptions {
                source,
                deploy_retry_delays: zero_retry(),
                ..TestOptions::default()
            },
            None,
        )
        .await
        .unwrap();
        assert_eq!(report.verdict, TestVerdict::DeployError);
        assert_eq!(report.exit_code, None);
        // The binary must not have been executed.
        assert_eq!(runner.count("ssh"), 0, "ssh exec ran despite deploy failure");
    }

    #[tokio::test]
    async fn run_test_streams_tagged_lines() {
        let (_d, store, _runner, executor, source) = harness(|_| {
            out(1, "out line\n", "err line\n")
        });
        let seen: Arc<Mutex<Vec<(bool, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        let mut sink = |stderr: bool, line: &str| {
            seen2.lock().unwrap().push((stderr, line.to_string()));
        };
        let report = run_test(
            &executor,
            &store,
            "default",
            &TestOptions {
                source,
                no_deploy: true,
                ..TestOptions::default()
            },
            Some(&mut sink),
        )
        .await
        .unwrap();
        assert_eq!(report.verdict, TestVerdict::Fail);
        let seen = seen.lock().unwrap();
        assert!(seen.contains(&(false, "out line".to_string())), "{seen:?}");
        assert!(seen.contains(&(true, "err line".to_string())), "{seen:?}");
    }

    #[tokio::test]
    async fn upload_and_chmod_uploads_verifies_then_chmods() {
        // The harness source file is "binary-bytes" (12 bytes); the
        // size read-back (`wc -c`, spec 16.4.4) reports 12.
        let (_d, _store, runner, executor, source) = harness(|spec| {
            if spec.args.join(" ").contains("wc -c") {
                out(0, "12\n", "")
            } else {
                out(0, "", "")
            }
        });
        upload_and_chmod(&executor, &source, "/tmp/foundry-port/demo/demo")
            .await
            .unwrap();
        assert_eq!(runner.count("scp"), 1);
        let calls = runner.calls.lock().unwrap();
        // scp upload, ssh `wc -c` size check, ssh chmod.
        assert_eq!(calls.len(), 3, "calls: {:?}", calls.iter().map(|c| c.args.join(" ")).collect::<Vec<_>>());
        let joined = calls.iter().map(|c| c.args.join(" ")).collect::<Vec<_>>().join("\n");
        assert!(joined.contains("chmod +x /tmp/foundry-port/demo/demo"), "{joined}");
        assert!(joined.contains("wc -c"), "{joined}");
    }

    #[tokio::test]
    async fn mkdir_p_runs_guest_mkdir() {
        let (_d, _store, runner, executor, _source) = harness(|_| out(0, "", ""));
        mkdir_p(&executor, "/tmp/foundry-port/demo").await.unwrap();
        let calls = runner.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].args.join(" ").contains("mkdir -p /tmp/foundry-port/demo"));
    }

    #[test]
    fn wrap_with_timeout_matches_port_smoke_form() {
        assert_eq!(wrap_with_timeout("/bin/demo --help", 5), "timeout -s KILL 5s /bin/demo --help");
        assert_eq!(wrap_with_timeout("/bin/demo", 0), "/bin/demo");
    }
}
