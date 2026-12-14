//! QEMU instance lifecycle.
//!
//! One JSON state file per named instance records the PID, the SSH port,
//! and the boot status. Every command reads that file instead of scanning
//! the process table, so a second terminal sees the same truth.
//!
//! The manager takes injectable [`VmBackend`] and [`HealthProbe`] traits,
//! so the whole lifecycle (boot, wait, timeout, stop) is tested without
//! QEMU or a QNX image.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;

use crate::config::{Arch, Config};
use crate::proc::CommandSpec;

/// Lifecycle state stored on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum InstanceStatus {
    /// Process started, SSH not confirmed yet.
    Booting,
    /// SSH answered; safe to deploy.
    Ready,
    /// Process is gone.
    Stopped,
}

impl InstanceStatus {
    /// Uppercase name used in state files.
    pub fn as_str(self) -> &'static str {
        match self {
            InstanceStatus::Booting => "BOOTING",
            InstanceStatus::Ready => "READY",
            InstanceStatus::Stopped => "STOPPED",
        }
    }
}

/// Contents of one instance state file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceState {
    /// Logical name, unique per machine.
    pub name: String,
    /// QEMU process id.
    pub pid: u32,
    /// Target architecture of the VM.
    pub arch: Arch,
    /// Host port forwarded to guest port 22.
    pub ssh_port: u16,
    /// Disk image that was booted.
    pub image: PathBuf,
    /// Boot time, seconds since the Unix epoch.
    pub booted_at_unix: u64,
    /// Current status.
    pub status: InstanceStatus,
}

impl InstanceState {
    /// SSH command a user can paste into a terminal.
    pub fn ssh_hint(&self, user: &str) -> String {
        format!("ssh -p {} {}@127.0.0.1", self.ssh_port, user)
    }

    /// Seconds since boot at `now`.
    pub fn uptime_secs(&self, now: SystemTime) -> u64 {
        let now = now
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        now.saturating_sub(self.booted_at_unix)
    }
}

/// Stores state files in one directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceStore {
    dir: PathBuf,
}

impl InstanceStore {
    /// Creates a store rooted at `dir`. The directory is created on save.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Directory that holds the state files.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Validates an instance name: letters, digits, `-`, `_`, max 64 chars.
    pub fn validate_name(name: &str) -> Result<()> {
        if name.is_empty() {
            bail!("instance name must not be empty");
        }
        if name.len() > 64 {
            bail!("instance name '{name}' is longer than 64 characters");
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            bail!("instance name '{name}' may only contain letters, digits, '-' and '_'");
        }
        Ok(())
    }

    /// Path of the state file for `name`.
    pub fn path_for(&self, name: &str) -> Result<PathBuf> {
        Self::validate_name(name)?;
        Ok(self.dir.join(format!("{name}.json")))
    }

    /// Writes (or replaces) the state file.
    pub fn save(&self, state: &InstanceState) -> Result<()> {
        let path = self.path_for(&state.name)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("could not create {}", parent.display()))?;
        }
        let text = serde_json::to_string_pretty(state)?;
        std::fs::write(&path, text)
            .with_context(|| format!("could not write {}", path.display()))?;
        Ok(())
    }

    /// Reads the state file, or `None` when it does not exist.
    pub fn load(&self, name: &str) -> Result<Option<InstanceState>> {
        let path = self.path_for(name)?;
        if !path.is_file() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("could not read {}", path.display()))?;
        let state = serde_json::from_str(&text)
            .with_context(|| format!("corrupt state file {}", path.display()))?;
        Ok(Some(state))
    }

    /// Deletes the state file if present.
    pub fn delete(&self, name: &str) -> Result<()> {
        let path = self.path_for(name)?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err).with_context(|| format!("could not delete {}", path.display())),
        }
    }

    /// Reads every state file in the directory, sorted by name.
    pub fn list(&self) -> Result<Vec<InstanceState>> {
        if !self.dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut states = Vec::new();
        for entry in std::fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let text = std::fs::read_to_string(&path)?;
            if let Ok(state) = serde_json::from_str::<InstanceState>(&text) {
                states.push(state);
            }
        }
        states.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(states)
    }
}

/// Picks a free TCP port at or above `start`.
///
/// Tries `attempts` consecutive ports. Binding is the only reliable test
/// for "free" that works the same on Linux, macOS, and Windows.
pub async fn allocate_port(start: u16, attempts: u16) -> Result<u16> {
    let attempts = attempts.max(1);
    for offset in 0..attempts {
        let Some(port) = start.checked_add(offset) else {
            break;
        };
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)).await {
            drop(listener);
            return Ok(port);
        }
    }
    bail!(
        "no free SSH port found in {}..{}; stop a running instance or set qemu.ssh_port",
        start,
        start.saturating_add(attempts - 1)
    )
}

/// Builds the QEMU command for one instance. Pure: no process is started.
pub fn build_qemu_command(
    config: &Config,
    name: &str,
    arch: Arch,
    image: &Path,
    ssh_port: u16,
) -> CommandSpec {
    let memory = config.qemu.memory_mb;
    let mut spec = CommandSpec::new(config.qemu.binary_for(arch))
        .arg("-name")
        .arg(format!("foundry-{name}"))
        .arg("-m")
        .arg(format!("{memory}M"))
        .arg("-smp")
        .arg("2");

    match arch {
        Arch::X86_64 => {
            spec = spec.arg("-machine").arg("q35");
        }
        Arch::Aarch64 => {
            spec = spec
                .arg("-machine")
                .arg("virt")
                .arg("-cpu")
                .arg("cortex-a57");
        }
    }

    if use_kvm(arch) {
        spec = spec.arg("-accel").arg("kvm");
    }

    spec = spec
        .arg("-drive")
        .arg(format!("file={},if=virtio,format=qcow2", image.display()))
        .arg("-netdev")
        .arg(format!("user,id=n0,hostfwd=tcp:127.0.0.1:{ssh_port}-:22"))
        .arg("-device")
        .arg("virtio-net-pci,netdev=n0");

    if config.qemu.headless {
        spec = spec.arg("-nographic");
    } else {
        spec = spec
            .arg("-display")
            .arg("default")
            .arg("-serial")
            .arg("mon:stdio");
    }

    spec
}

/// True when KVM can be used for `arch` on this host.
pub fn use_kvm(arch: Arch) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    let host_matches = matches!(
        (arch, std::env::consts::ARCH),
        (Arch::X86_64, "x86_64") | (Arch::Aarch64, "aarch64")
    );
    host_matches && Path::new("/dev/kvm").exists()
}

/// Starts and stops VM processes.
#[async_trait]
pub trait VmBackend: Send + Sync {
    /// Starts the process and returns its PID.
    async fn start(&self, spec: &CommandSpec) -> Result<u32>;
    /// True when the process is still alive.
    fn is_running(&self, pid: u32) -> bool;
    /// Sends a stop signal; `force` means do not wait for a clean exit.
    async fn terminate(&self, pid: u32, force: bool) -> Result<()>;
}

/// Checks whether a guest accepts SSH yet.
#[async_trait]
pub trait HealthProbe: Send + Sync {
    /// True when the port answers and the guest is usable.
    async fn probe(&self, ssh_port: u16) -> bool;
}

/// Asks the guest operating system to shut down.
///
/// The real implementation is [`crate::ssh::SshExecutor`]. Without one, [`QemuManager::stop`]
/// falls back to a signal, which is less clean for the disk image.
#[async_trait]
pub trait GuestControl: Send + Sync {
    /// Runs the guest shutdown command. An error means the guest did not answer.
    async fn shutdown_guest(&self) -> Result<()>;
}

/// Real backend: detached QEMU process, signals via `kill`/`taskkill`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemBackend;

#[async_trait]
impl VmBackend for SystemBackend {
    async fn start(&self, spec: &CommandSpec) -> Result<u32> {
        let mut cmd = tokio::process::Command::new(&spec.program);
        cmd.args(&spec.args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let child = cmd
            .spawn()
            .with_context(|| format!("could not start {}", spec.program.display()))?;
        let pid = child
            .id()
            .with_context(|| "QEMU started but reported no process id")?;
        Ok(pid)
    }

    fn is_running(&self, pid: u32) -> bool {
        pid_alive(pid)
    }

    async fn terminate(&self, pid: u32, force: bool) -> Result<()> {
        let status = if cfg!(windows) {
            let mut cmd = std::process::Command::new("taskkill");
            cmd.args(["/PID", &pid.to_string(), "/T"]);
            if force {
                cmd.arg("/F");
            }
            cmd.status()
        } else {
            let signal = if force { "-KILL" } else { "-TERM" };
            std::process::Command::new("kill")
                .args([signal, &pid.to_string()])
                .status()
        };
        match status {
            Ok(_) => Ok(()),
            Err(err) => Err(err).with_context(|| format!("could not stop process {pid}")),
        }
    }
}

#[cfg(target_os = "linux")]
fn pid_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn pid_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    let output = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output();
    match output {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            text.contains(&pid.to_string())
        }
        Err(_) => false,
    }
}

/// Timing knobs for boot waiting and shutdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitPolicy {
    /// Delay before the first probe, to let QEMU start.
    pub initial_delay: Duration,
    /// Poll delays after each failed probe. The last value repeats.
    pub delays: Vec<Duration>,
    /// Total time to wait for SSH before giving up.
    pub total: Duration,
    /// How long a graceful shutdown may take before a forced kill.
    pub stop_grace: Duration,
}

impl Default for WaitPolicy {
    fn default() -> Self {
        Self {
            initial_delay: Duration::from_secs(2),
            delays: vec![
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(4),
            ],
            total: Duration::from_secs(60),
            stop_grace: Duration::from_secs(15),
        }
    }
}

/// Result of [`QemuManager::stop`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOutcome {
    /// Process was stopped.
    Stopped,
    /// Process was already gone; the stale state file was removed.
    AlreadyStopped,
}

/// Boots, inspects, and stops named instances.
pub struct QemuManager {
    config: Config,
    store: InstanceStore,
    backend: Arc<dyn VmBackend>,
    probe: Arc<dyn HealthProbe>,
    policy: WaitPolicy,
    guest: Option<Arc<dyn GuestControl>>,
}

impl QemuManager {
    /// Creates a manager with explicit collaborators.
    pub fn new(
        config: Config,
        store: InstanceStore,
        backend: Arc<dyn VmBackend>,
        probe: Arc<dyn HealthProbe>,
        policy: WaitPolicy,
    ) -> Self {
        Self {
            config,
            store,
            backend,
            probe,
            policy,
            guest: None,
        }
    }

    /// Adds a guest connection so [`Self::stop`] can shut the guest down
    /// cleanly before it sends signals (spec 1.3.5).
    pub fn with_guest(mut self, guest: Arc<dyn GuestControl>) -> Self {
        self.guest = Some(guest);
        self
    }

    /// Store used by this manager.
    pub fn store(&self) -> &InstanceStore {
        &self.store
    }

    /// Boots a new instance and waits until SSH answers.
    ///
    /// Fails when the instance already runs, when the image or emulator is
    /// missing, when no port is free, or when the wait times out.
    pub async fn boot(&self, name: &str, arch: Option<Arch>) -> Result<InstanceState> {
        InstanceStore::validate_name(name)?;

        if let Some(existing) = self.store.load(name)? {
            if self.backend.is_running(existing.pid) {
                bail!(
                    "instance '{name}' is already running (pid {}, port {}); stop it first with `foundry qemu stop --instance {name}`",
                    existing.pid,
                    existing.ssh_port
                );
            }
            self.store.delete(name)?;
        }

        let image = self
            .config
            .qemu
            .image
            .clone()
            .with_context(|| "qemu.image is not set; set it in the config or pass --image")?;
        if !image.is_file() {
            bail!("disk image not found: {}", image.display());
        }

        let arch = arch.unwrap_or(self.config.qnx.arch);
        let binary = self.config.qemu.binary_for(arch).to_path_buf();
        let resolved = if binary.components().count() > 1 {
            binary.clone()
        } else {
            crate::paths::find_in_path(&binary.to_string_lossy()).with_context(|| {
                format!(
                    "QEMU binary '{}' not found on PATH; install QEMU or set qemu.qemu_{}",
                    binary.display(),
                    arch.as_str()
                )
            })?
        };

        let ssh_port = allocate_port(self.config.qemu.ssh_port, 20).await?;
        let mut spec = build_qemu_command(&self.config, name, arch, &image, ssh_port);
        spec.program = resolved;

        let pid = self.backend.start(&spec).await?;

        let booted_at_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut state = InstanceState {
            name: name.to_string(),
            pid,
            arch,
            ssh_port,
            image,
            booted_at_unix,
            status: InstanceStatus::Booting,
        };
        // Written before waiting so a second terminal sees the instance.
        self.store.save(&state)?;

        match self.wait_ready(ssh_port).await {
            Ok(()) => {
                state.status = InstanceStatus::Ready;
                self.store.save(&state)?;
                Ok(state)
            }
            Err(err) => {
                let _ = self.backend.terminate(pid, true).await;
                let _ = self.store.delete(name);
                Err(err)
            }
        }
    }

    async fn wait_ready(&self, ssh_port: u16) -> Result<()> {
        tokio::time::sleep(self.policy.initial_delay).await;
        let mut waited = self.policy.initial_delay;
        let mut index = 0usize;

        loop {
            if self.probe.probe(ssh_port).await {
                return Ok(());
            }
            if waited >= self.policy.total {
                bail!(
                    "instance did not become ready within {}s; the QEMU process was stopped",
                    self.policy.total.as_secs()
                );
            }
            let delay = self
                .policy
                .delays
                .get(index)
                .or_else(|| self.policy.delays.last())
                .copied()
                .unwrap_or(Duration::from_secs(1));
            tokio::time::sleep(delay).await;
            waited += delay;
            index += 1;
        }
    }

    /// Stops an instance: graceful first, forced after `stop_grace`.
    pub async fn stop(&self, name: &str) -> Result<StopOutcome> {
        let Some(state) = self.store.load(name)? else {
            bail!("no QEMU instance named '{name}'");
        };

        if !self.backend.is_running(state.pid) {
            self.store.delete(name)?;
            return Ok(StopOutcome::AlreadyStopped);
        }

        // Graceful path: ask the guest OS to shut down, then wait for the
        // QEMU process to exit on its own. A clean exit keeps the disk image
        // consistent.
        let mut guest_asked = false;
        if state.status == InstanceStatus::Ready {
            if let Some(guest) = &self.guest {
                match guest.shutdown_guest().await {
                    Ok(()) => guest_asked = true,
                    Err(err) => tracing::debug!(
                        error = %err,
                        "guest shutdown command failed; using signals"
                    ),
                }
            }
        }
        if guest_asked && self.wait_for_exit(state.pid, self.policy.stop_grace).await {
            self.store.delete(name)?;
            return Ok(StopOutcome::Stopped);
        }

        // Forced path: SIGTERM, wait 5s, then SIGKILL.
        self.backend.terminate(state.pid, false).await?;
        if self.wait_for_exit(state.pid, Duration::from_secs(5)).await {
            self.store.delete(name)?;
            return Ok(StopOutcome::Stopped);
        }
        self.backend.terminate(state.pid, true).await?;
        if !self.wait_for_exit(state.pid, Duration::from_secs(5)).await {
            tracing::warn!(
                pid = state.pid,
                "QEMU did not exit after a forced kill; the state file was removed"
            );
        }
        self.store.delete(name)?;
        Ok(StopOutcome::Stopped)
    }

    /// Waits until the process is gone, returning true when it exited.
    async fn wait_for_exit(&self, pid: u32, limit: Duration) -> bool {
        let step = Duration::from_millis(250);
        let mut waited = Duration::ZERO;
        loop {
            if !self.backend.is_running(pid) {
                return true;
            }
            if waited >= limit {
                return false;
            }
            tokio::time::sleep(step).await;
            waited += step;
        }
    }

    /// Reads one instance and whether its process is alive.
    pub fn status(&self, name: &str) -> Result<Option<(InstanceState, bool)>> {
        match self.store.load(name)? {
            Some(state) => {
                let alive = self.backend.is_running(state.pid);
                Ok(Some((state, alive)))
            }
            None => Ok(None),
        }
    }

    /// Lists every state file with liveness, removing stale files.
    pub fn list(&self) -> Result<Vec<(InstanceState, bool)>> {
        let mut out = Vec::new();
        for state in self.store.list()? {
            let alive = self.backend.is_running(state.pid);
            if !alive {
                let _ = self.store.delete(&state.name);
            }
            out.push((state, alive));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Debug, Default)]
    struct FakeBackend {
        running: Mutex<Vec<u32>>,
        started: Mutex<Vec<CommandSpec>>,
        terminated: Mutex<Vec<(u32, bool)>>,
    }

    #[async_trait]
    impl VmBackend for FakeBackend {
        async fn start(&self, spec: &CommandSpec) -> Result<u32> {
            self.started.lock().unwrap().push(spec.clone());
            self.running.lock().unwrap().push(4242);
            Ok(4242)
        }

        fn is_running(&self, pid: u32) -> bool {
            self.running.lock().unwrap().contains(&pid)
        }

        async fn terminate(&self, pid: u32, force: bool) -> Result<()> {
            self.terminated.lock().unwrap().push((pid, force));
            self.running.lock().unwrap().retain(|p| *p != pid);
            Ok(())
        }
    }

    struct FakeProbe {
        failures_left: Mutex<u32>,
    }

    #[async_trait]
    impl HealthProbe for FakeProbe {
        async fn probe(&self, _ssh_port: u16) -> bool {
            let mut left = self.failures_left.lock().unwrap();
            if *left > 0 {
                *left -= 1;
                false
            } else {
                true
            }
        }
    }

    /// Guest double: optionally removes the QEMU pid, as a clean poweroff would.
    struct FakeGuest {
        backend: Arc<FakeBackend>,
        exits_cleanly: bool,
        calls: Mutex<u32>,
    }

    #[async_trait]
    impl GuestControl for FakeGuest {
        async fn shutdown_guest(&self) -> Result<()> {
            *self.calls.lock().unwrap() += 1;
            if self.exits_cleanly {
                self.backend.running.lock().unwrap().clear();
            }
            Ok(())
        }
    }

    fn with_guest(mut h: Harness, guest: Arc<dyn GuestControl>) -> Harness {
        h.manager = h.manager.with_guest(guest);
        h
    }

    fn fast_policy() -> WaitPolicy {
        WaitPolicy {
            initial_delay: Duration::from_millis(5),
            delays: vec![Duration::from_millis(5)],
            total: Duration::from_millis(120),
            stop_grace: Duration::from_millis(100),
        }
    }

    struct Harness {
        _dir: tempfile::TempDir,
        manager: QemuManager,
        backend: Arc<FakeBackend>,
        image: PathBuf,
    }

    fn harness(image_exists: bool, failures_left: u32) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("qnx.qcow2");
        if image_exists {
            std::fs::write(&image, b"fake image").unwrap();
        }
        // Point the emulator setting at a real file so binary lookup succeeds
        // without QEMU installed: the fake backend never runs it.
        let fake_binary = dir.path().join("qemu-system-x86_64");
        std::fs::write(&fake_binary, b"#!fake\n").unwrap();

        let mut config = Config::default();
        config.qemu.image = Some(image.clone());
        config.qemu.qemu_x86_64 = fake_binary;

        let backend = Arc::new(FakeBackend::default());
        let probe = Arc::new(FakeProbe {
            failures_left: Mutex::new(failures_left),
        });
        let manager = QemuManager::new(
            config,
            InstanceStore::new(dir.path().join("instances")),
            backend.clone(),
            probe,
            fast_policy(),
        );
        Harness {
            _dir: dir,
            manager,
            backend,
            image,
        }
    }

    #[test]
    fn state_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        let state = InstanceState {
            name: "default".into(),
            pid: 4321,
            arch: Arch::X86_64,
            ssh_port: 2222,
            image: PathBuf::from("/tmp/qnx.qcow2"),
            booted_at_unix: 1_700_000_000,
            status: InstanceStatus::Ready,
        };
        store.save(&state).unwrap();
        let loaded = store.load("default").unwrap().unwrap();
        assert_eq!(loaded, state);
        assert!(store.path_for("default").unwrap().is_file());
        store.delete("default").unwrap();
        assert!(store.load("default").unwrap().is_none());
    }

    #[test]
    fn state_file_status_is_uppercase_json() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        let state = InstanceState {
            name: "a".into(),
            pid: 1,
            arch: Arch::Aarch64,
            ssh_port: 2222,
            image: PathBuf::from("/tmp/i"),
            booted_at_unix: 0,
            status: InstanceStatus::Booting,
        };
        store.save(&state).unwrap();
        let text = std::fs::read_to_string(store.path_for("a").unwrap()).unwrap();
        assert!(text.contains("\"BOOTING\""));
    }

    #[test]
    fn invalid_names_are_rejected() {
        assert!(InstanceStore::validate_name("").is_err());
        assert!(InstanceStore::validate_name("../escape").is_err());
        assert!(InstanceStore::validate_name("ok-name_1").is_ok());
    }

    #[test]
    fn corrupt_state_file_reports_the_path() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        std::fs::write(store.dir().join("bad.json"), "{not json").unwrap();
        let err = store.load("bad").unwrap_err();
        assert!(err.to_string().contains("corrupt state file"));
    }

    #[test]
    fn list_sorts_and_skips_non_json() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        for name in ["b", "a"] {
            store
                .save(&InstanceState {
                    name: name.into(),
                    pid: 1,
                    arch: Arch::X86_64,
                    ssh_port: 2222,
                    image: PathBuf::from("/tmp/i"),
                    booted_at_unix: 0,
                    status: InstanceStatus::Ready,
                })
                .unwrap();
        }
        let names: Vec<String> = store.list().unwrap().into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["a".to_string(), "b".to_string()]);
    }

    #[tokio::test]
    async fn port_allocator_finds_a_free_port() {
        let port = allocate_port(34_500, 20).await.unwrap();
        assert!(port >= 34_500);
    }

    #[tokio::test]
    async fn port_allocator_skips_a_busy_port() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let busy = listener.local_addr().unwrap().port();
        let chosen = allocate_port(busy, 5).await;
        // Either a later port was free, or all 5 were busy.
        match chosen {
            Ok(port) => assert!(port > busy),
            Err(err) => assert!(err.to_string().contains("no free SSH port")),
        }
    }

    #[test]
    fn qemu_command_contains_forwarding_and_image() {
        let mut config = Config::default();
        config.qemu.memory_mb = 1024;
        let spec = build_qemu_command(
            &config,
            "demo",
            Arch::X86_64,
            Path::new("/img/qnx.qcow2"),
            2222,
        );
        let line = spec.display();
        assert!(line.contains("hostfwd=tcp:127.0.0.1:2222-:22"));
        assert!(line.contains("file=/img/qnx.qcow2"));
        assert!(line.contains("-m 1024M"));
        assert!(line.contains("-nographic"));
        assert!(line.contains("foundry-demo"));
    }

    #[tokio::test]
    async fn boot_then_reach_ready_state() {
        let h = harness(true, 1);
        let state = h.manager.boot("default", None).await.unwrap();
        assert_eq!(state.status, InstanceStatus::Ready);
        assert_eq!(state.pid, 4242);
        assert_eq!(h.backend.started.lock().unwrap().len(), 1);
        let saved = h.manager.store().load("default").unwrap().unwrap();
        assert_eq!(saved.status, InstanceStatus::Ready);
        assert_eq!(saved.image, h.image);
    }

    #[tokio::test]
    async fn second_boot_of_a_running_instance_is_rejected() {
        let h = harness(true, 0);
        h.manager.boot("default", None).await.unwrap();
        let err = h.manager.boot("default", None).await.unwrap_err();
        assert!(err.to_string().contains("already running"));
        assert_eq!(h.backend.started.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn stale_state_file_allows_a_fresh_boot() {
        let h = harness(true, 0);
        h.manager
            .store()
            .save(&InstanceState {
                name: "default".into(),
                pid: 99,
                arch: Arch::X86_64,
                ssh_port: 2222,
                image: h.image.clone(),
                booted_at_unix: 0,
                status: InstanceStatus::Ready,
            })
            .unwrap();
        let state = h.manager.boot("default", None).await.unwrap();
        assert_eq!(state.pid, 4242);
    }

    #[tokio::test]
    async fn boot_timeout_cleans_up() {
        let h = harness(true, 1_000);
        let err = h.manager.boot("slow", None).await.unwrap_err();
        assert!(err.to_string().contains("did not become ready"));
        assert!(h.manager.store().load("slow").unwrap().is_none());
        let terminated = h.backend.terminated.lock().unwrap();
        assert!(terminated.iter().any(|(pid, force)| *pid == 4242 && *force));
    }

    #[tokio::test]
    async fn boot_without_image_fails_early() {
        let h = harness(false, 0);
        let err = h.manager.boot("default", None).await.unwrap_err();
        assert!(err.to_string().contains("disk image not found"));
        assert!(h.backend.started.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn stop_running_instance_removes_state() {
        let h = harness(true, 0);
        h.manager.boot("default", None).await.unwrap();
        let outcome = h.manager.stop("default").await.unwrap();
        assert_eq!(outcome, StopOutcome::Stopped);
        assert!(h.manager.store().load("default").unwrap().is_none());
    }

    #[tokio::test]
    async fn stop_asks_a_ready_guest_to_shut_down_first() {
        let h = harness(true, 0);
        h.manager.boot("default", None).await.unwrap();
        let guest = Arc::new(FakeGuest {
            backend: h.backend.clone(),
            exits_cleanly: true,
            calls: Mutex::new(0),
        });
        let h = with_guest(h, guest.clone());

        let outcome = h.manager.stop("default").await.unwrap();
        assert_eq!(outcome, StopOutcome::Stopped);
        assert_eq!(*guest.calls.lock().unwrap(), 1, "guest was not asked");
        assert!(
            h.backend.terminated.lock().unwrap().is_empty(),
            "signals were used even though the guest exited cleanly"
        );
        assert!(h.manager.store().load("default").unwrap().is_none());
    }

    #[tokio::test]
    async fn stop_falls_back_to_signals_when_the_guest_stays_up() {
        let h = harness(true, 0);
        h.manager.boot("default", None).await.unwrap();
        let guest = Arc::new(FakeGuest {
            backend: h.backend.clone(),
            exits_cleanly: false,
            calls: Mutex::new(0),
        });
        let h = with_guest(h, guest.clone());

        let outcome = h.manager.stop("default").await.unwrap();
        assert_eq!(outcome, StopOutcome::Stopped);
        assert_eq!(*guest.calls.lock().unwrap(), 1);
        assert_eq!(
            h.backend.terminated.lock().unwrap().as_slice(),
            &[(4242, false)],
            "expected one SIGTERM before the process went away"
        );
    }

    #[tokio::test]
    async fn stop_reports_already_stopped_for_stale_file() {
        let h = harness(true, 0);
        h.manager
            .store()
            .save(&InstanceState {
                name: "gone".into(),
                pid: 777,
                arch: Arch::X86_64,
                ssh_port: 2222,
                image: h.image.clone(),
                booted_at_unix: 0,
                status: InstanceStatus::Ready,
            })
            .unwrap();
        let outcome = h.manager.stop("gone").await.unwrap();
        assert_eq!(outcome, StopOutcome::AlreadyStopped);
        assert!(h.manager.store().load("gone").unwrap().is_none());
    }

    #[tokio::test]
    async fn stop_unknown_instance_is_a_clear_error() {
        let h = harness(true, 0);
        let err = h.manager.stop("nope").await.unwrap_err();
        assert!(err.to_string().contains("no QEMU instance named"));
    }

    #[tokio::test]
    async fn list_reports_liveness_and_prunes_stale_entries() {
        let h = harness(true, 0);
        h.manager.boot("default", None).await.unwrap();
        h.manager
            .store()
            .save(&InstanceState {
                name: "stale".into(),
                pid: 555,
                arch: Arch::X86_64,
                ssh_port: 2223,
                image: h.image.clone(),
                booted_at_unix: 0,
                status: InstanceStatus::Ready,
            })
            .unwrap();
        let listed = h.manager.list().unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed
            .iter()
            .any(|(s, alive)| s.name == "default" && *alive));
        assert!(h.manager.store().load("stale").unwrap().is_none());
    }

    #[test]
    fn ssh_hint_uses_the_instance_port() {
        let state = InstanceState {
            name: "a".into(),
            pid: 1,
            arch: Arch::X86_64,
            ssh_port: 2323,
            image: PathBuf::from("/tmp/i"),
            booted_at_unix: 0,
            status: InstanceStatus::Ready,
        };
        assert_eq!(state.ssh_hint("root"), "ssh -p 2323 root@127.0.0.1");
    }
}
