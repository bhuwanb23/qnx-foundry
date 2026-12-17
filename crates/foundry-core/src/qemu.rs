//! QEMU instance lifecycle.
//!
//! Phase 8 (spec 8.1-8.4) evolved the Phase 5 manager: instances are
//! recorded as one JSON state file per named instance in a per-user state
//! directory, written by every command and read by every other command, so
//! a second terminal always sees the same truth. Writes are serialized by
//! a per-instance advisory lock and applied by temp-file + atomic rename.
//!
//! The manager takes injectable [`VmBackend`] and [`HealthProbe`] traits,
//! so the whole lifecycle (boot, wait, timeout, stop) is tested without
//! QEMU or a QNX image.

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

use crate::config::{Arch, Config};
use crate::proc::CommandSpec;

/// Lifecycle state stored on disk (spec 8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum InstanceStatus {
    /// Boot in progress; SSH not confirmed yet. Legacy Phase 5 state
    /// files used `BOOTING`, accepted as an alias on read.
    #[serde(alias = "BOOTING")]
    Starting,
    /// SSH answered; safe to deploy.
    Ready,
    /// Shutdown requested; the process is being stopped.
    Stopping,
    /// Process is gone.
    Stopped,
    /// Boot failed unrecoverably.
    Error,
}

impl InstanceStatus {
    /// Uppercase name used in state files.
    pub fn as_str(self) -> &'static str {
        match self {
            InstanceStatus::Starting => "STARTING",
            InstanceStatus::Ready => "READY",
            InstanceStatus::Stopping => "STOPPING",
            InstanceStatus::Stopped => "STOPPED",
            InstanceStatus::Error => "ERROR",
        }
    }
}

/// Contents of one instance state file (spec 8.1). Every field is always
/// emitted; unavailable values are JSON `null`, never omitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceState {
    /// Logical instance name, unique per machine.
    pub name: String,
    /// Current lifecycle status.
    pub status: InstanceStatus,
    /// QEMU process id; `null` when stopped or errored.
    pub pid: Option<u32>,
    /// Host port forwarded to guest port 22.
    pub ssh_port: u16,
    /// QMP monitor port; `null` when QMP is unavailable.
    pub qmp_port: Option<u16>,
    /// Target architecture of the VM.
    pub arch: Arch,
    /// Disk or IFS image that was booted.
    pub image_path: PathBuf,
    /// When the boot completed (ISO 8601 UTC); set from the STARTING write.
    pub boot_time_utc: String,
    /// Last state-file write (ISO 8601 UTC).
    pub last_active_utc: String,
    /// True when a hardware accelerator (KVM/HVF/WHPX) was enabled.
    pub kvm_enabled: bool,
    /// RAM given to the instance, in MiB.
    pub memory_mb: u32,
    /// Extra flags passed through `--qemu-flag`.
    pub extra_flags: Vec<String>,
    /// Version of the `foundry` binary that wrote this file.
    pub foundry_version: String,
}

/// Current UTC time formatted as ISO 8601 (`2026-12-16T11:34:00Z`).
fn iso_now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

impl InstanceState {
    /// Synthetic DEAD stand-in for a state file that fails schema
    /// validation (spec 16.4.4): readers treat corrupt files as dead
    /// instances instead of erroring or panicking. Status is ERROR
    /// with no pid, so every caller renders it as not-running.
    pub fn dead_placeholder(name: &str) -> Self {
        let now = iso_now();
        Self {
            name: name.to_string(),
            status: InstanceStatus::Error,
            pid: None,
            ssh_port: 0,
            qmp_port: None,
            arch: Arch::X86_64,
            image_path: PathBuf::new(),
            boot_time_utc: now.clone(),
            last_active_utc: now,
            kvm_enabled: false,
            memory_mb: 0,
            extra_flags: Vec::new(),
            foundry_version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    /// SSH command a user can paste into a terminal.
    pub fn ssh_hint(&self, user: &str) -> String {
        format!("ssh -p {} {}@127.0.0.1", self.ssh_port, user)
    }

    /// Seconds since `boot_time_utc`, or 0 when it is missing/unparseable.
    pub fn uptime_secs(&self) -> u64 {
        match chrono::DateTime::parse_from_rfc3339(&self.boot_time_utc) {
            Ok(boot) => chrono::Utc::now()
                .signed_duration_since(boot.with_timezone(&chrono::Utc))
                .num_seconds()
                .max(0) as u64,
            Err(_) => 0,
        }
    }

    /// Stamps `last_active_utc` with the current time. Call before saving.
    pub fn touch(&mut self) {
        self.last_active_utc = iso_now();
    }
}

/// Foundry state directory: `<data>/qnx-foundry` under the OS data
/// dir (Linux `~/.local/share`, macOS `~/Library/Application
/// Support`, Windows `%APPDATA%`, spec 8.1). Instance state files
/// live in `instances/` beneath it; other per-user foundry state
/// (e.g. the trace verdict cache, spec 9.8) lives directly here.
pub fn foundry_state_dir() -> PathBuf {
    // Hermetic override for tests/CI (same precedent as
    // FOUNDRY_MOCK_ENV): when set, all state (instances, verdict
    // caches) lives under this directory instead of the OS data dir.
    if let Ok(dir) = std::env::var("FOUNDRY_STATE_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    match dirs::data_dir() {
        Some(base) => base.join("qnx-foundry"),
        None => PathBuf::from(".local/share/qnx-foundry"),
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

    /// Default instance state directory: `<data>/qnx-foundry/instances`
    /// under the OS data dir (see [`foundry_state_dir`], spec 8.1).
    pub fn default_dir() -> PathBuf {
        foundry_state_dir().join("instances")
    }

    /// Directory holding the state files.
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
            bail!(
                "Instance name '{name}' is invalid. Use only letters, numbers, hyphens, and underscores."
            );
        }
        Ok(())
    }

    /// Path of the state file for `name`.
    pub fn path_for(&self, name: &str) -> Result<PathBuf> {
        Self::validate_name(name)?;
        Ok(self.dir.join(format!("{name}.json")))
    }

    /// Path of the advisory lock file for `name`.
    pub fn lock_path(&self, name: &str) -> Result<PathBuf> {
        Self::validate_name(name)?;
        Ok(self.dir.join(format!("{name}.lock")))
    }

    /// Writes (or replaces) the state file.
    ///
    /// The write is serialized with other writers of the same instance via
    /// an exclusive advisory lock on `<name>.lock` (spec 8.1), then applied
    /// by writing a temp file in the same directory and atomically renaming
    /// it over the target, so lock-free readers never see a torn file.
    pub fn save(&self, state: &InstanceState) -> Result<()> {
        let path = self.path_for(&state.name)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("could not create {}", parent.display()))?;
        }
        let _lock = InstanceLock::acquire(&self.dir, &state.name)?;
        let text = serde_json::to_string_pretty(state)?;
        let tmp = self.dir.join(format!(
            "{}.json.tmp.{}",
            state.name,
            std::process::id()
        ));
        std::fs::write(&tmp, &text)
            .with_context(|| format!("could not write {}", tmp.display()))?;
        if let Err(err) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err).with_context(|| format!("could not replace {}", path.display()));
        }
        Ok(())
    }

    /// Reads the state file, or `None` when it does not exist.
    ///
    /// Schema validation (spec 16.4.4): a file that is not valid
    /// [`InstanceState`] JSON, or whose embedded name disagrees with
    /// the requested instance, is treated as DEAD — a synthetic
    /// ERROR placeholder is returned (with a warning logged) rather
    /// than an error, so status/stop paths degrade gracefully under
    /// torn writes instead of failing every command.
    pub fn load(&self, name: &str) -> Result<Option<InstanceState>> {
        let path = self.path_for(name)?;
        if !path.is_file() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("could not read {}", path.display()))?;
        match serde_json::from_str::<InstanceState>(&text) {
            Ok(state) if state.name == name => Ok(Some(state)),
            Ok(state) => {
                tracing::warn!(
                    path = %path.display(),
                    embedded = %state.name,
                    requested = %name,
                    "state file name mismatch; treating instance as dead (remove the file to clear)"
                );
                Ok(Some(InstanceState::dead_placeholder(name)))
            }
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %err,
                    "corrupt state file; treating instance as dead (remove the file to clear)"
                );
                Ok(Some(InstanceState::dead_placeholder(name)))
            }
        }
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
    ///
    /// Termination states (STOPPED/ERROR) are reported, not pruned: per
    /// spec 8.1 those files persist until the next boot of the same name.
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

/// Exclusive advisory lock on `<name>.lock`, held only during a write.
///
/// Implemented with an atomic `create_new` spin (plus stale reclaim after
/// 10 s, since a held lock takes milliseconds): a portable std-only
/// stand-in for POSIX `flock` / Windows `LockFileEx` with the same
/// observable behavior for this single-user, single-host state directory.
/// A half-written state file is impossible regardless, because writes go
/// through temp file + atomic rename and reads never take the lock.
struct InstanceLock {
    path: PathBuf,
}

impl InstanceLock {
    fn acquire(dir: &Path, name: &str) -> Result<Self> {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("could not create {}", dir.display()))?;
        let path = dir.join(format!("{name}.lock"));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut file) => {
                    let _ = writeln!(file, "{}", std::process::id());
                    return Ok(Self { path });
                }
                // `AccessDenied` is also transient: on Windows a
                // `create_new` racing the holder's delete of the previous
                // lock file fails with ERROR_ACCESS_DENIED instead of
                // AlreadyExists. Both mean "someone else holds it (or is
                // releasing it)" — retry until the deadline.
                Err(err)
                    if err.kind() == std::io::ErrorKind::AlreadyExists
                        || err.kind() == std::io::ErrorKind::PermissionDenied
                        || err.raw_os_error() == Some(5) =>
                {
                    if err.kind() == std::io::ErrorKind::AlreadyExists && lock_is_stale(&path) {
                        let _ = std::fs::remove_file(&path);
                        continue;
                    }
                    if Instant::now() >= deadline {
                        bail!(
                            "timed out waiting for the lock on instance '{name}' ({})",
                            path.display()
                        );
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(err) => {
                    return Err(err)
                        .with_context(|| format!("could not lock {}", path.display()));
                }
            }
        }
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// True when the lock file is older than the reclaim threshold (a writer
/// crashed while holding it; live writes take milliseconds).
fn lock_is_stale(path: &Path) -> bool {
    match std::fs::metadata(path).and_then(|m| m.modified()) {
        Ok(modified) => modified
            .elapsed()
            .map(|age| age > Duration::from_secs(10))
            .unwrap_or(false),
        Err(_) => false,
    }
}

/// SSH host-port range managed by foundry (spec 8.2).
pub const SSH_PORT_RANGE: (u16, u16) = (10022, 10122);
/// QMP host-port range managed by foundry (spec 8.2).
pub const QMP_PORT_RANGE: (u16, u16) = (10222, 10322);

/// Ports reserved by instances that are starting or ready: their SSH and
/// QMP ports must not be handed to a new instance (spec 8.2).
pub fn reserved_ports(store: &InstanceStore) -> Result<HashSet<u16>> {
    let mut reserved = HashSet::new();
    for state in store.list()? {
        if matches!(state.status, InstanceStatus::Starting | InstanceStatus::Ready) {
            reserved.insert(state.ssh_port);
            if let Some(qmp) = state.qmp_port {
                reserved.insert(qmp);
            }
        }
    }
    Ok(reserved)
}

/// Picks the lowest port in `range` that is neither reserved nor currently
/// bound on 127.0.0.1. The probe listener is closed immediately; the race
/// window before QEMU binds is accepted by the spec and covered by the
/// boot retry loop.
pub async fn allocate_in_range(range: (u16, u16), reserved: &HashSet<u16>) -> Result<u16> {
    for port in range.0..=range.1 {
        if reserved.contains(&port) {
            continue;
        }
        if TcpListener::bind(("127.0.0.1", port)).await.is_ok() {
            return Ok(port);
        }
    }
    bail!(
        "No available ports in range {}-{}. Stop some instances with `foundry qemu stop --all`.",
        range.0,
        range.1
    )
}

/// Allocates the SSH host port for a new instance (spec 8.2). Exhaustion
/// is an error naming the range.
pub async fn allocate_ssh_port(store: &InstanceStore) -> Result<u16> {
    let reserved = reserved_ports(store)?;
    allocate_in_range(SSH_PORT_RANGE, &reserved).await
}

/// Allocates the QMP host port for a new instance (spec 8.2). Exhaustion
/// degrades to `None`: QMP is optional and stop falls back to signals.
pub async fn allocate_qmp_port(store: &InstanceStore) -> Result<Option<u16>> {
    let reserved = reserved_ports(store)?;
    Ok(allocate_in_range(QMP_PORT_RANGE, &reserved).await.ok())
}

/// Boot format of a QNX image, as sniffed from its first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    /// QNX IFS image (magic `EB 7E 57 49`): booted with `-kernel`.
    Ifs,
    /// ELF executable (magic `7F 45 4C 46`): booted with `-kernel`.
    Elf,
    /// Anything else: treated as a raw disk image (`-drive ...,format=raw`).
    Disk,
}

/// Result of sniffing an image file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    /// Detected format.
    pub format: ImageFormat,
    /// Architecture from the ELF header, when determinable. IFS images
    /// carry their CPU type at an offset the Phase 8 spec does not pin
    /// down, so IFS sniffing reports the format only (documented
    /// deviation; arch resolution falls through to config).
    pub arch: Option<Arch>,
}

/// Pure sniffing over a byte prefix (unit-testable without files).
pub fn sniff_bytes(bytes: &[u8]) -> ImageInfo {
    if bytes.len() >= 4 && bytes[..4] == [0xeb, 0x7e, 0x57, 0x49] {
        return ImageInfo {
            format: ImageFormat::Ifs,
            arch: None,
        };
    }
    if bytes.len() >= 19 && bytes[..4] == [0x7f, b'E', b'L', b'F'] {
        // e_machine, little-endian low byte at offset 18.
        let arch = match bytes[18] {
            0x3e => Some(Arch::X86_64),
            0xb7 => Some(Arch::Aarch64),
            _ => None,
        };
        return ImageInfo {
            format: ImageFormat::Elf,
            arch,
        };
    }
    ImageInfo {
        format: ImageFormat::Disk,
        arch: None,
    }
}

/// Sniffs an image file's first bytes. Also serves as the preflight
/// readability check: an unreadable image is an error here.
pub fn sniff_image(path: &Path) -> Result<ImageInfo> {
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("could not read image {}", path.display()))?;
    let mut head = [0u8; 64];
    let n = file
        .read(&mut head)
        .with_context(|| format!("could not read image {}", path.display()))?;
    Ok(sniff_bytes(&head[..n]))
}

/// Hardware acceleration mode for the QEMU command line (spec 8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accel {
    /// Linux KVM.
    Kvm,
    /// macOS Hypervisor.framework.
    Hvf,
    /// Windows Hypervisor Platform (WHPX).
    Whpx,
    /// Software emulation (TCG).
    Tcg,
}

impl Accel {
    /// Value for QEMU's `-accel` option.
    pub fn qemu_arg(self) -> &'static str {
        match self {
            Accel::Kvm => "kvm",
            Accel::Hvf => "hvf",
            Accel::Whpx => "whpx",
            Accel::Tcg => "tcg,tb-size=512",
        }
    }

    /// Short name for display.
    pub fn as_str(self) -> &'static str {
        match self {
            Accel::Kvm => "kvm",
            Accel::Hvf => "hvf",
            Accel::Whpx => "whpx",
            Accel::Tcg => "tcg",
        }
    }
}

/// Detects the best acceleration for `arch` on this host (spec 8.3).
/// `disable` (`--no-kvm`) forces TCG.
pub fn detect_accel(arch: Arch, disable: bool) -> Accel {
    #[cfg(not(target_os = "linux"))]
    let _ = arch; // only the Linux KVM probe compares architectures
    if disable {
        return Accel::Tcg;
    }
    #[cfg(target_os = "linux")]
    {
        if host_arch() == Some(arch) && kvm_accessible() {
            return Accel::Kvm;
        }
    }
    #[cfg(windows)]
    {
        if whpx_available() {
            return Accel::Whpx;
        }
    }
    // macOS HVF: no framework probe is available in the locked dependency
    // set, so this pass degrades to TCG (documented deviation).
    Accel::Tcg
}

#[cfg(target_os = "linux")]
fn host_arch() -> Option<Arch> {
    match std::env::consts::ARCH {
        "x86_64" => Some(Arch::X86_64),
        "aarch64" => Some(Arch::Aarch64),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn kvm_accessible() -> bool {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/kvm")
        .is_ok()
}

/// WHPX presence probe: the spec-named registry key must open. (The key's
/// mere presence is the documented detection call; NOT VERIFIED against a
/// WHPX host in this environment.)
#[cfg(windows)]
fn whpx_available() -> bool {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, HKEY_LOCAL_MACHINE, KEY_READ,
    };
    let subkey: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Virtualization"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut hkey = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
    if rc != 0 {
        return false;
    }
    unsafe {
        RegCloseKey(hkey);
    }
    true
}

/// Resolves the QEMU binary for `arch` (spec 8.3): a configured path must
/// exist; a bare program name is looked up on PATH.
pub fn resolve_qemu_binary(config: &Config, arch: Arch) -> Result<PathBuf> {
    let binary = config.qemu.binary_for(arch);
    if binary.components().count() > 1 {
        if binary.is_file() {
            return Ok(binary.to_path_buf());
        }
        bail!(
            "QEMU binary '{}' (qemu.qemu_{}) does not exist; install QEMU or fix the configured path",
            binary.display(),
            arch.as_str()
        );
    }
    crate::paths::find_in_path(&binary.to_string_lossy()).with_context(|| {
        format!(
            "QEMU binary '{}' not found on PATH; install QEMU or set qemu.qemu_{} to its path",
            binary.display(),
            arch.as_str()
        )
    })
}

/// Extracts the `x.y.z` version from `qemu-system-* --version` output.
/// Returns `None` when no dotted-numeric token is present.
pub fn parse_qemu_version(text: &str) -> Option<String> {
    for token in text.split_whitespace() {
        let token = token.trim_matches(|c: char| !(c.is_ascii_digit() || c == '.'));
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() >= 3
            && parts[..3]
                .iter()
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        {
            return Some(parts[..3].join("."));
        }
    }
    None
}

fn version_tuple(v: &str) -> (u32, u32, u32) {
    let mut it = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
    )
}

/// True when `v` sorts below `other` as a dotted version.
pub fn version_lt(v: &str, other: &str) -> bool {
    version_tuple(v) < version_tuple(other)
}

/// Runs `<binary> --version` and parses the result; `None` when the probe
/// cannot run or parse (the caller warns, never fails, on old versions).
pub fn probe_qemu_version(binary: &Path) -> Option<String> {
    let out = std::process::Command::new(binary)
        .arg("--version")
        .output()
        .ok()?;
    parse_qemu_version(&String::from_utf8_lossy(&out.stdout))
}

/// Usual EDK2 firmware locations for aarch64 (spec 8.3), tried in order.
pub const AARCH64_BIOS_CANDIDATES: &[&str] = &[
    "/usr/share/qemu/edk2-aarch64-code.fd",
    "/usr/share/AAVMF/AAVMF_CODE.fd",
    "/usr/share/qemu-efi-aarch64/QEMU_EFI.fd",
];

/// Resolves the aarch64 `-bios` firmware (spec 8.3): explicit `--bios`
/// must exist (error otherwise); a configured path that exists wins;
/// otherwise the usual EDK2 locations are probed. `None` means "boot
/// without `-bios`" (the caller warns and continues).
pub fn resolve_bios(explicit: Option<&Path>, configured: Option<&Path>) -> Result<Option<PathBuf>> {
    if let Some(path) = explicit {
        if path.is_file() {
            return Ok(Some(path.to_path_buf()));
        }
        bail!("--bios firmware not found: {}", path.display());
    }
    if let Some(path) = configured {
        if path.is_file() {
            return Ok(Some(path.to_path_buf()));
        }
        return Ok(None);
    }
    for candidate in AARCH64_BIOS_CANDIDATES {
        let path = Path::new(candidate);
        if path.is_file() {
            return Ok(Some(path.to_path_buf()));
        }
    }
    Ok(None)
}

/// How QEMU's serial console is attached (spec 8.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SerialMode {
    /// Interactive console on the terminal (`-serial mon:stdio`).
    Attached,
    /// Serial output appended to a log file (`-serial file:<path>`).
    File(PathBuf),
}

/// Everything needed to build one QEMU command line (spec 8.3).
#[derive(Debug, Clone)]
pub struct LaunchSpec {
    /// QEMU binary (already resolved).
    pub binary: PathBuf,
    /// Instance name (becomes `-name foundry-<name>`).
    pub name: String,
    /// Guest architecture.
    pub arch: Arch,
    /// Acceleration mode.
    pub accel: Accel,
    /// RAM in MiB.
    pub memory_mb: u32,
    /// Disk or IFS image.
    pub image: PathBuf,
    /// Sniffed image format; selects `-kernel` vs `-drive`.
    pub format: ImageFormat,
    /// Host SSH forwarding port.
    pub ssh_port: u16,
    /// QMP monitor port, when allocated.
    pub qmp_port: Option<u16>,
    /// aarch64 UEFI firmware, when resolved.
    pub bios: Option<PathBuf>,
    /// Serial console attachment.
    pub serial: SerialMode,
    /// Extra flags appended verbatim (`--qemu-flag`).
    pub extra_flags: Vec<String>,
}

/// Builds the QEMU command for one instance. Pure: no process is started.
/// Argument groups follow spec 8.3 order.
pub fn build_qemu_command(spec: &LaunchSpec) -> CommandSpec {
    let mut cmd = CommandSpec::new(spec.binary.clone())
        .arg("-name")
        .arg(format!("foundry-{}", spec.name));
    match spec.arch {
        Arch::X86_64 => {
            cmd = cmd.arg("-machine").arg("q35").arg("-cpu").arg("max");
        }
        Arch::Aarch64 => {
            cmd = cmd
                .arg("-machine")
                .arg("virt,gic-version=3")
                .arg("-cpu")
                .arg("cortex-a53");
        }
    }
    cmd = cmd
        .arg("-accel")
        .arg(spec.accel.qemu_arg())
        .arg("-m")
        .arg(format!("{}M", spec.memory_mb));
    if let Some(bios) = &spec.bios {
        cmd = cmd.arg("-bios").arg_path(bios);
    }
    match spec.format {
        ImageFormat::Disk => {
            cmd = cmd
                .arg("-drive")
                .arg(format!("file={},format=raw,if=virtio", spec.image.display()));
        }
        ImageFormat::Ifs | ImageFormat::Elf => {
            cmd = cmd.arg("-kernel").arg_path(&spec.image);
        }
    }
    cmd = cmd
        .arg("-netdev")
        .arg(format!(
            "user,id=net0,hostfwd=tcp:127.0.0.1:{}-:22",
            spec.ssh_port
        ))
        .arg("-device")
        .arg("virtio-net-pci,netdev=net0");
    match &spec.serial {
        SerialMode::Attached => {
            cmd = cmd.arg("-serial").arg("mon:stdio");
        }
        SerialMode::File(path) => {
            cmd = cmd
                .arg("-serial")
                .arg(format!("file:{}", path.display()));
        }
    }
    if let Some(qmp) = spec.qmp_port {
        cmd = cmd
            .arg("-qmp")
            .arg(format!("tcp:127.0.0.1:{qmp},server=on,wait=off"));
    }
    cmd = cmd
        .arg("-display")
        .arg("none")
        .arg("-usb")
        .arg("-device")
        .arg("usb-tablet");
    for flag in &spec.extra_flags {
        cmd = cmd.arg(flag);
    }
    cmd
}

/// How a started QEMU process is attached to this terminal (spec 8.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpawnMode {
    /// Foreground: stdin inherited, stdout forwarded, stderr lines
    /// prefixed with `[qemu] `.
    Attached,
    /// Background: stdin from null, stdout/stderr to the given log file,
    /// in its own process group so it survives this terminal.
    Detached(PathBuf),
}

/// Starts and stops VM processes.
#[async_trait]
pub trait VmBackend: Send + Sync {
    /// Starts the process and returns its PID.
    async fn start(&self, spec: &CommandSpec, mode: SpawnMode) -> Result<u32>;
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

/// Real health probe: true when a bare TCP connect to the forwarded SSH
/// port succeeds (spec 8.4 step 7).
#[derive(Debug, Clone)]
pub struct TcpHealthProbe {
    /// How long one connect attempt may take.
    pub timeout: Duration,
}

impl Default for TcpHealthProbe {
    fn default() -> Self {
        Self {
            timeout: Duration::from_millis(500),
        }
    }
}

#[async_trait]
impl HealthProbe for TcpHealthProbe {
    async fn probe(&self, ssh_port: u16) -> bool {
        matches!(
            tokio::time::timeout(self.timeout, TcpStream::connect(("127.0.0.1", ssh_port)))
                .await,
            Ok(Ok(_))
        )
    }
}

/// Real backend: QEMU child process, signals via `kill`/`taskkill`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemBackend;

#[async_trait]
impl VmBackend for SystemBackend {
    async fn start(&self, spec: &CommandSpec, mode: SpawnMode) -> Result<u32> {
        let mut cmd = std::process::Command::new(&spec.program);
        cmd.args(&spec.args);
        match &mode {
            SpawnMode::Detached(log_path) => {
                let log = OpenOptions::new()
                    .create(true)
                    .truncate(true)
                    .write(true)
                    .open(log_path)
                    .with_context(|| format!("could not open {}", log_path.display()))?;
                let err_log = log
                    .try_clone()
                    .with_context(|| format!("could not open {}", log_path.display()))?;
                cmd.stdin(std::process::Stdio::null())
                    .stdout(log)
                    .stderr(err_log);
                // Own process group: the guest outlives this terminal.
                #[cfg(unix)]
                {
                    use std::os::unix::process::CommandExt;
                    cmd.process_group(0);
                }
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
                    cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
                }
            }
            SpawnMode::Attached => {
                // No process-group separation: the terminal's Ctrl+C must
                // reach QEMU (and our own handler stops it gracefully).
                cmd.stdin(std::process::Stdio::inherit())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped());
            }
        }
        let mut child = tokio::process::Command::from(cmd)
            .kill_on_drop(false)
            .spawn()
            .with_context(|| format!("could not start {}", spec.program.display()))?;
        let pid = child
            .id()
            .with_context(|| "QEMU started but reported no process id")?;
        if matches!(mode, SpawnMode::Attached) {
            forward_stream(child.stdout.take(), false);
            forward_stream(child.stderr.take(), true);
        }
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

/// Forwards one QEMU stdio stream to ours, optionally prefixing lines
/// with `[qemu] ` (stderr, spec 8.4 step 5).
fn forward_stream<R>(stream: Option<R>, stderr: bool)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    let Some(stream) = stream else {
        return;
    };
    tokio::spawn(async move {
        let mut lines = BufReader::new(stream).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if stderr {
                let _ = tokio::io::stderr()
                    .write_all(format!("[qemu] {line}\n").as_bytes())
                    .await;
            } else {
                let _ = tokio::io::stdout()
                    .write_all(format!("{line}\n").as_bytes())
                    .await;
            }
        }
    });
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

/// Minimal QMP handshake (spec 8.4 step 6): connect (2 s budget), read the
/// greeting, send `qmp_capabilities`, await the `return` response. One
/// retry after 500 ms. Any failure is non-fatal: the caller records
/// `qmp_port: null` and stop falls back to signals.
pub async fn qmp_handshake(port: u16) -> bool {
    for attempt in 0..2 {
        if attempt == 1 {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        if qmp_open(port).await.is_some() {
            return true;
        }
    }
    false
}

/// Runs one QMP command: connect (2 s budget), read the greeting, enter
/// capability mode, execute `command`, and return the response text
/// (which contains the `"return"` payload on success). `None` on any
/// failure. Used for `query-status` (spec 8.8) and `system_powerdown`
/// (spec 8.9).
pub async fn qmp_command(port: u16, command: &str) -> Option<String> {
    qmp_execute(port, command).await
}

/// Connects and performs the greeting + `qmp_capabilities` exchange,
/// returning the stream ready for commands. `None` on any failure.
async fn qmp_open(port: u16) -> Option<TcpStream> {
    let budget = Duration::from_secs(2);
    let mut stream =
        match tokio::time::timeout(budget, TcpStream::connect(("127.0.0.1", port))).await {
            Ok(Ok(stream)) => stream,
            _ => return None,
        };
    read_until_contains(&mut stream, "QMP", budget).await?;
    let caps = "{\"execute\":\"qmp_capabilities\"}\n";
    stream.write_all(caps.as_bytes()).await.ok()?;
    read_until_contains(&mut stream, "\"return\"", budget).await?;
    Some(stream)
}

async fn qmp_execute(port: u16, command: &str) -> Option<String> {
    let budget = Duration::from_secs(2);
    let mut stream = qmp_open(port).await?;
    let request = format!("{{\"execute\":\"{command}\"}}\n");
    stream.write_all(request.as_bytes()).await.ok()?;
    read_until_contains(&mut stream, "\"return\"", budget).await
}

/// Extracts a QMP `"status"` string value from a response text
/// (loose scan; QMP responses are small and this avoids a full parse of
/// greeting+response concatenations).
pub fn qmp_status_of(response: &str) -> Option<String> {
    let key = "\"status\"";
    let at = response.find(key)? + key.len();
    let rest = &response[at..];
    let colon = rest.find(':')? + 1;
    let rest = rest[colon..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

async fn read_until_contains(
    stream: &mut TcpStream,
    needle: &str,
    budget: Duration,
) -> Option<String> {
    let deadline = Instant::now() + budget;
    let mut acc = String::new();
    let mut buf = [0u8; 1024];
    loop {
        if acc.contains(needle) {
            return Some(acc);
        }
        let remain = deadline.checked_duration_since(Instant::now())?;
        match tokio::time::timeout(remain, stream.read(&mut buf)).await {
            Ok(Ok(0)) => return acc.contains(needle).then_some(acc),
            Ok(Ok(n)) => acc.push_str(&String::from_utf8_lossy(&buf[..n])),
            _ => return None,
        }
    }
}

/// Timing knobs for boot waiting and shutdown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitPolicy {
    /// Delay before the first probe, to let QEMU start.
    pub initial_delay: Duration,
    /// Poll delays after each failed probe. The last value repeats
    /// (default: 1s, 2s, 4s, 4s... per spec 8.4 step 7).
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

/// One verified row of [`QemuManager::status_report`] (spec 8.8).
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceStatusEntry {
    /// Instance name (file stem for corrupt entries).
    pub name: String,
    /// Parsed state, when the file was readable and valid.
    pub state: Option<InstanceState>,
    /// True when the state file exists but does not parse.
    pub corrupt: bool,
    /// QEMU process liveness at report time.
    pub alive: bool,
    /// Single 500 ms TCP probe result for STARTING/READY+alive instances.
    pub ssh_verified: Option<bool>,
    /// Live QMP `query-status` string (`running`, `paused`, ...), when available.
    pub qmp_status: Option<String>,
}

impl InstanceStatusEntry {
    /// Short machine status (`READY`, `STOPPED`, `UNKNOWN`).
    pub fn short_status(&self) -> String {
        if self.corrupt {
            return "UNKNOWN".to_string();
        }
        match &self.state {
            Some(s) => s.status.as_str().to_string(),
            None => "UNKNOWN".to_string(),
        }
    }

    /// Human display status for the single-instance report, including
    /// verification detail (`READY (verified)` etc., spec 8.8 step 4).
    pub fn display_status(&self) -> String {
        if self.corrupt {
            return "UNKNOWN (corrupt state file)".to_string();
        }
        match &self.state {
            Some(s) if s.status == InstanceStatus::Ready && self.alive => match self.ssh_verified {
                Some(true) => "READY (verified)".to_string(),
                Some(false) => "READY (unverified — SSH unreachable)".to_string(),
                None => "READY".to_string(),
            },
            Some(s) => s.status.as_str().to_string(),
            None => "UNKNOWN".to_string(),
        }
    }
}

/// How [`QemuManager::stop`] brought the process down (spec 8.9 stages).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopMethod {
    /// QMP `system_powerdown` was accepted and the process exited.
    QmpPowerdown,
    /// The configured guest shutdown command succeeded.
    GuestShutdown,
    /// `terminate(pid, false)` (SIGTERM / taskkill without `/F`).
    Sigterm,
    /// `terminate(pid, true)` (SIGKILL / `taskkill /F`), including `--force`.
    Sigkill,
    /// The process was already gone when stop was requested.
    AlreadyStopped,
}

impl StopMethod {
    /// Short label for CLI output.
    pub fn label(&self) -> &'static str {
        match self {
            StopMethod::QmpPowerdown => "QMP system_powerdown",
            StopMethod::GuestShutdown => "guest shutdown",
            StopMethod::Sigterm => "SIGTERM",
            StopMethod::Sigkill => "SIGKILL",
            StopMethod::AlreadyStopped => "already stopped",
        }
    }
}

/// Options for [`QemuManager::stop`] (spec 8.9 flags). The graceful
/// `timeout` budget splits into a QMP window (2/3) and a SIGTERM-side
/// window (1/3); the final SIGKILL gets a short fixed window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopOptions {
    /// `--force`: skip graceful stages, SIGKILL immediately.
    pub force: bool,
    /// `--timeout`: total graceful budget (default 15 s).
    pub timeout: Duration,
}

impl Default for StopOptions {
    fn default() -> Self {
        Self {
            force: false,
            timeout: Duration::from_secs(15),
        }
    }
}

/// Result of [`QemuManager::stop`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopOutcome {
    /// Which stage ended the process.
    pub method: StopMethod,
    /// Wall time from the stop request to a confirmed exit.
    pub duration: Duration,
    /// Status recorded before STOPPING was written.
    pub was_status: InstanceStatus,
    /// Guest uptime at stop time, from `boot_time_utc`.
    pub uptime_secs: u64,
}

/// Options for [`QemuManager::boot`] (spec 8.4 flags, resolved by the CLI:
/// `--memory` defaults to 512, `--timeout` to 60s).
#[derive(Debug, Clone, PartialEq)]
pub struct BootOptions {
    /// `--arch`; when `None`, arch comes from the image, then config.
    pub arch: Option<Arch>,
    /// `--image`; when `None`, config `qemu.image` is used.
    pub image: Option<PathBuf>,
    /// RAM in MiB; must be at least 256.
    pub memory_mb: u32,
    /// `--bios`; only meaningful for aarch64.
    pub bios: Option<PathBuf>,
    /// Run detached (serial log file, own process group).
    pub detach: bool,
    /// Total SSH readiness budget.
    pub timeout: Duration,
    /// `--no-kvm`: force TCG.
    pub no_accel: bool,
    /// `--qemu-flag` values, appended to the command line verbatim.
    pub extra_flags: Vec<String>,
}

impl Default for BootOptions {
    fn default() -> Self {
        Self {
            arch: None,
            image: None,
            memory_mb: 0,
            bios: None,
            detach: false,
            timeout: Duration::from_secs(60),
            no_accel: false,
            extra_flags: Vec::new(),
        }
    }
}

/// Everything [`QemuManager::boot`] and [`QemuManager::dry_run`] resolved
/// during preflight, before ports are allocated or anything is spawned.
#[derive(Debug, Clone)]
struct ResolvedLaunch {
    image: PathBuf,
    format: ImageFormat,
    arch: Arch,
    binary: PathBuf,
    accel: Accel,
    bios: Option<PathBuf>,
    warnings: Vec<String>,
}

/// Successful boot: the persisted READY state plus non-fatal warnings
/// gathered along the way (old QEMU, missing firmware, QMP unavailable).
#[derive(Debug, Clone, PartialEq)]
pub struct BootOutcome {
    /// The instance state as written to disk.
    pub state: InstanceState,
    /// Non-fatal problems worth showing the user.
    pub warnings: Vec<String>,
    /// Acceleration mode the instance runs with.
    pub accel: Accel,
}

/// How the readiness poll ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PollOutcome {
    Ready,
    TimedOut,
    ExitedEarly,
    Interrupted,
}

/// A boot failure detected during preflight (spec 8.4 step 1): no state
/// file was written. The CLI maps this to exit code 2; runtime failures
/// (spawn errors, timeouts, early exits) exit 1.
#[derive(Debug)]
pub struct PreflightError(pub String);

impl std::fmt::Display for PreflightError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PreflightError {}

fn preflight<T>(result: Result<T>) -> Result<T> {
    result.map_err(|err| anyhow::Error::new(PreflightError(format!("{err:#}"))))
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

    /// Boots a new instance and waits until SSH answers (spec 8.4).
    ///
    /// Preflight failures (missing binary/image, memory below 256 MiB,
    /// explicit `--bios` missing, instance already running) return before
    /// any state file is written. A QEMU process that exits before SSH is
    /// reachable is retried with fresh ports up to 3 attempts (port-race
    /// window, spec 8.2); on exhaustion the state records ERROR.
    pub async fn boot(&self, name: &str, opts: &BootOptions) -> Result<BootOutcome> {
        let ResolvedLaunch {
            image,
            format,
            arch,
            binary,
            accel,
            bios,
            mut warnings,
        } = self.resolve_launch(name, opts, true)?;

        // --- Allocate, write STARTING, spawn, poll (steps 2-8). ---
        let mut last_pid = 0u32;
        for attempt in 0..3 {
            // Hold the store-wide allocation lock across
            // reserve-read -> allocate -> STARTING-write so two concurrent
            // boots can never hand out the same ports (spec 8.10).
            let mut state = {
                let _alloc_lock = InstanceLock::acquire(self.store.dir(), ".alloc")?;
                let reserved = reserved_ports(&self.store)?;
                let ssh_port = allocate_in_range(SSH_PORT_RANGE, &reserved).await?;
                let qmp_port = allocate_in_range(QMP_PORT_RANGE, &reserved).await.ok();
                if qmp_port.is_none() && attempt == 0 {
                    warnings.push(format!(
                        "QMP port range {}-{} exhausted; continuing without QMP (stop will use signals)",
                        QMP_PORT_RANGE.0, QMP_PORT_RANGE.1
                    ));
                }
                let state = InstanceState {
                    name: name.to_string(),
                    status: InstanceStatus::Starting,
                    pid: None,
                    ssh_port,
                    qmp_port,
                    arch,
                    image_path: image.clone(),
                    boot_time_utc: iso_now(),
                    last_active_utc: iso_now(),
                    kvm_enabled: accel != Accel::Tcg,
                    memory_mb: opts.memory_mb,
                    extra_flags: opts.extra_flags.clone(),
                    foundry_version: env!("CARGO_PKG_VERSION").to_string(),
                };
                self.store.save(&state)?;
                state
            };
            let ssh_port = state.ssh_port;
            let serial_log = self.store.dir().join(format!("{name}-serial.log"));
            let launch = LaunchSpec {
                binary: binary.clone(),
                name: name.to_string(),
                arch,
                accel,
                memory_mb: opts.memory_mb,
                image: image.clone(),
                format,
                ssh_port,
                qmp_port: state.qmp_port,
                bios: bios.clone(),
                serial: if opts.detach {
                    SerialMode::File(serial_log.clone())
                } else {
                    SerialMode::Attached
                },
                extra_flags: opts.extra_flags.clone(),
            };
            let spec = build_qemu_command(&launch);
            let mode = if opts.detach {
                SpawnMode::Detached(serial_log)
            } else {
                SpawnMode::Attached
            };
            let pid = match self.backend.start(&spec, mode).await {
                Ok(pid) => pid,
                Err(err) => {
                    state.status = InstanceStatus::Error;
                    state.touch();
                    let _ = self.store.save(&state);
                    return Err(err);
                }
            };
            last_pid = pid;
            state.pid = Some(pid);
            state.touch();
            self.store.save(&state)?;

            // QMP is best-effort (step 6): failure nulls the port.
            if let Some(qmp) = state.qmp_port {
                if !qmp_handshake(qmp).await {
                    state.qmp_port = None;
                    state.touch();
                    self.store.save(&state)?;
                    warnings.push(format!(
                        "QMP handshake on port {qmp} failed; continuing without QMP (stop will use signals)"
                    ));
                }
            }

            match self.poll_ready(pid, ssh_port, opts.timeout).await {
                PollOutcome::Ready => {
                    state.status = InstanceStatus::Ready;
                    state.boot_time_utc = iso_now();
                    state.touch();
                    self.store.save(&state)?;
                    return Ok(BootOutcome {
                        state,
                        warnings,
                        accel,
                    });
                }
                PollOutcome::ExitedEarly => {
                    if attempt < 2 {
                        continue;
                    }
                    state.status = InstanceStatus::Error;
                    state.pid = None;
                    state.touch();
                    self.store.save(&state)?;
                    bail!(
                        "QEMU exited early (pid {pid}) before SSH became reachable on port {ssh_port} after 3 attempts; check the QEMU binary and image (the serial log is at {})",
                        self.store.dir().join(format!("{name}-serial.log")).display()
                    );
                }
                PollOutcome::Interrupted => {
                    state.status = InstanceStatus::Stopped;
                    state.pid = None;
                    state.touch();
                    self.store.save(&state)?;
                    bail!("boot interrupted (Ctrl+C); the QEMU process (pid {pid}) was stopped");
                }
                PollOutcome::TimedOut => {
                    state.status = InstanceStatus::Error;
                    state.pid = None;
                    state.touch();
                    self.store.save(&state)?;
                    if opts.detach {
                        let _ = self.backend.terminate(pid, true).await;
                        bail!(
                            "instance '{name}' did not become ready within {}s; the detached QEMU process was stopped",
                            opts.timeout.as_secs()
                        );
                    }
                    bail!(
                        "instance '{name}' did not become ready within {}s; QEMU (pid {pid}) was left running — stop it with `foundry qemu stop {name}` or kill {pid} manually",
                        opts.timeout.as_secs()
                    );
                }
            }
        }
        bail!(
            "QEMU exited early (pid {last_pid}) before SSH became reachable after 3 attempts"
        );
    }

    /// Shared preflight/resolution for [`Self::boot`] and
    /// [`Self::dry_run`] (spec 8.4 step 1). With `require_binary`, every
    /// check is enforced (already-running, image exists, binary resolves,
    /// version probe). Without it (dry-run), a missing image is tolerated
    /// (sniff falls back to Disk) and the configured binary name is used
    /// for display without an existence check.
    fn resolve_launch(
        &self,
        name: &str,
        opts: &BootOptions,
        require_binary: bool,
    ) -> Result<ResolvedLaunch> {
        InstanceStore::validate_name(name)
            .map_err(|err| anyhow::Error::new(PreflightError(format!("{err:#}"))))?;
        let mut warnings: Vec<String> = Vec::new();

        if require_binary {
            if let Some(existing) = self.store.load(name)? {
                let running = existing
                    .pid
                    .map(|pid| self.backend.is_running(pid))
                    .unwrap_or(false);
                if running
                    && matches!(
                        existing.status,
                        InstanceStatus::Starting | InstanceStatus::Ready
                    )
                {
                    return Err(PreflightError(format!(
                        "instance '{name}' is already running (pid {}, port {}); stop it first with `foundry qemu stop {name}`",
                        existing.pid.unwrap_or_default(),
                        existing.ssh_port
                    ))
                    .into());
                }
            }
        }
        if opts.memory_mb < 256 {
            return Err(PreflightError(format!(
                "--memory must be at least 256 MiB (got {}); the QNX kernel needs a minimum of 256 MiB RAM",
                opts.memory_mb
            ))
            .into());
        }
        if opts.timeout.is_zero() {
            return Err(PreflightError("--timeout must be at least 1 second".into()).into());
        }
        let image = preflight(
            opts.image
                .clone()
                .or_else(|| self.config.qemu.image.clone())
                .with_context(|| {
                    "no image given: pass --image or set qemu.image in the config"
                }),
        )?;
        if require_binary && !image.is_file() {
            return Err(PreflightError(format!(
                "Image not found: '{}'. Check the path or set a default with `foundry qemu boot --image <path>`",
                image.display()
            ))
            .into());
        }
        let mut info = match sniff_image(&image) {
            Ok(info) => info,
            Err(_) if !require_binary => ImageInfo {
                format: ImageFormat::Disk,
                arch: None,
            },
            Err(err) => {
                return Err(anyhow::Error::new(PreflightError(format!("{err:#}"))));
            }
        };
        // A `.ifs` suffix is the mkifs convention; when the magic bytes are
        // absent (empty/truncated file), still boot it as an IFS kernel.
        let is_ifs_name = image
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("ifs"))
            .unwrap_or(false);
        if info.format == ImageFormat::Disk && is_ifs_name {
            info.format = ImageFormat::Ifs;
        }
        let arch = opts
            .arch
            .or(info.arch)
            .or(self.config.qemu.default_arch)
            .unwrap_or_default();
        let binary = if require_binary {
            preflight(resolve_qemu_binary(&self.config, arch))?
        } else {
            self.config.qemu.binary_for(arch).to_path_buf()
        };
        let accel = detect_accel(arch, opts.no_accel);
        let bios = if arch == Arch::Aarch64 {
            let resolved = preflight(resolve_bios(
                opts.bios.as_deref(),
                self.config.qemu.aarch64_bios_path.as_deref(),
            ))?;
            if resolved.is_none() {
                let what = if opts.bios.is_some() || self.config.qemu.aarch64_bios_path.is_some()
                {
                    "the configured aarch64 firmware path does not exist"
                } else {
                    "no aarch64 UEFI firmware (EDK2) found in the usual locations"
                };
                warnings.push(format!(
                    "{what}; continuing without -bios (install edk2-aarch64, set qemu.aarch64_bios_path, or pass --bios)"
                ));
            }
            resolved
        } else {
            if opts.bios.is_some() {
                // Validate an explicit --bios even on x86_64: fail fast on
                // a typo rather than silently ignoring the flag.
                let _ = preflight(resolve_bios(opts.bios.as_deref(), None))?;
            }
            None
        };
        if require_binary {
            if let Some(version) = probe_qemu_version(&binary) {
                if version_lt(&version, "7.0.0") {
                    warnings.push(format!(
                        "QEMU {version} is older than 7.0.0; some options may be unsupported"
                    ));
                }
            }
        }
        Ok(ResolvedLaunch {
            image,
            format: info.format,
            arch,
            binary,
            accel,
            bios,
            warnings,
        })
    }

    /// Dry-run (Definition of Done): builds the exact QEMU command line
    /// `boot` would launch, without spawning, writing state, or requiring
    /// the binary/image to exist. Ports are really allocated (probe-only;
    /// nothing is reserved). Returns the display line plus warnings.
    pub async fn dry_run(
        &self,
        name: &str,
        opts: &BootOptions,
    ) -> Result<(String, Vec<String>)> {
        let resolved = self.resolve_launch(name, opts, false)?;
        let mut warnings = resolved.warnings;
        let reserved = reserved_ports(&self.store)?;
        let ssh_port = allocate_in_range(SSH_PORT_RANGE, &reserved).await?;
        let qmp_port = allocate_in_range(QMP_PORT_RANGE, &reserved).await.ok();
        if qmp_port.is_none() {
            warnings.push(format!(
                "QMP port range {}-{} exhausted; a real boot would continue without QMP",
                QMP_PORT_RANGE.0, QMP_PORT_RANGE.1
            ));
        }
        let serial_log = self.store.dir().join(format!("{name}-serial.log"));
        let launch = LaunchSpec {
            binary: resolved.binary,
            name: name.to_string(),
            arch: resolved.arch,
            accel: resolved.accel,
            memory_mb: opts.memory_mb,
            image: resolved.image,
            format: resolved.format,
            ssh_port,
            qmp_port,
            bios: resolved.bios,
            serial: if opts.detach {
                SerialMode::File(serial_log)
            } else {
                SerialMode::Attached
            },
            extra_flags: opts.extra_flags.clone(),
        };
        let spec = build_qemu_command(&launch);
        let mut parts = vec![crate::ssh::shell_quote(&spec.program.to_string_lossy())];
        parts.extend(spec.args.iter().map(|a| crate::ssh::shell_quote(a)));
        Ok((parts.join(" "), warnings))
    }

    /// Polls SSH readiness with spec backoff (1s, 2s, 4s, 4s...) while
    /// watching for early process exit and Ctrl+C. Sleeps happen in
    /// ≤250 ms slices so a process death is noticed within ~250 ms rather
    /// than only at the next probe (Definition of Done).
    async fn poll_ready(&self, pid: u32, ssh_port: u16, timeout: Duration) -> PollOutcome {
        tokio::time::sleep(self.policy.initial_delay).await;
        let mut waited = self.policy.initial_delay;
        let mut index = 0usize;
        loop {
            if !self.backend.is_running(pid) {
                return PollOutcome::ExitedEarly;
            }
            if self.probe.probe(ssh_port).await {
                return PollOutcome::Ready;
            }
            if waited >= timeout {
                return PollOutcome::TimedOut;
            }
            let delay = self
                .policy
                .delays
                .get(index)
                .or_else(|| self.policy.delays.last())
                .copied()
                .unwrap_or(Duration::from_secs(1));
            let mut remaining = delay;
            while remaining > Duration::ZERO {
                let step = remaining.min(Duration::from_millis(250));
                tokio::select! {
                    _ = tokio::time::sleep(step) => {}
                    ctrl = tokio::signal::ctrl_c() => {
                        if ctrl.is_ok() {
                            let _ = self.backend.terminate(pid, false).await;
                            return PollOutcome::Interrupted;
                        }
                    }
                }
                if !self.backend.is_running(pid) {
                    return PollOutcome::ExitedEarly;
                }
                remaining -= step;
            }
            waited += delay;
            index += 1;
        }
    }

    /// Stops an instance through the spec 8.9 stages: STOPPING is written,
    /// then (unless `--force`) QMP `system_powerdown` gets 2/3 of the
    /// `--timeout` budget, an optional guest-shutdown command runs, SIGTERM
    /// gets the remaining 1/3, and SIGKILL finishes. A process that survives
    /// SIGKILL leaves the state at STOPPING and returns an error. On success
    /// the record ends STOPPED with pid, qmp_port and boot_time_utc cleared.
    pub async fn stop(&self, name: &str, opts: &StopOptions) -> Result<StopOutcome> {
        let started_at = Instant::now();
        let Some(mut state) = self.store.load(name)? else {
            return Err(PreflightError(format!(
                "no QEMU instance named '{name}'. Start one with `foundry qemu boot {name}`"
            ))
            .into());
        };
        let was_status = state.status;
        let uptime_secs = state.uptime_secs();
        let outcome = |method: StopMethod| StopOutcome {
            method,
            duration: started_at.elapsed(),
            was_status,
            uptime_secs,
        };

        let Some(pid) = state.pid else {
            return self.finish_stop(&mut state, outcome(StopMethod::AlreadyStopped));
        };
        if !self.backend.is_running(pid) {
            return self.finish_stop(&mut state, outcome(StopMethod::AlreadyStopped));
        }

        // Stage 0: record STOPPING (pid kept so status can still see it).
        state.status = InstanceStatus::Stopping;
        state.touch();
        self.store.save(&state)?;

        if opts.force {
            self.backend.terminate(pid, true).await?;
            if !self.wait_for_exit(pid, Duration::from_secs(2)).await {
                bail!(
                    "process {pid} did not exit after SIGKILL; \
                     instance '{name}' left in STOPPING"
                );
            }
            return self.finish_stop(&mut state, outcome(StopMethod::Sigkill));
        }

        let qmp_budget = opts.timeout * 2 / 3;
        let term_budget = opts.timeout - qmp_budget;

        // Stage 1: QMP system_powerdown (ACPI button), best effort.
        if let Some(qmp) = state.qmp_port {
            if qmp_command(qmp, "system_powerdown").await.is_some()
                && self.wait_for_exit(pid, qmp_budget).await
            {
                return self.finish_stop(&mut state, outcome(StopMethod::QmpPowerdown));
            }
            tracing::debug!(
                instance = name,
                "QMP powerdown unavailable or ignored; falling back to signals"
            );
        }

        // Stage 1.5: guest shutdown command, when one is configured. The
        // CLI never configures one, so CLI behavior is QMP -> signals.
        if was_status == InstanceStatus::Ready {
            if let Some(guest) = &self.guest {
                match guest.shutdown_guest().await {
                    Ok(()) => {
                        if self.wait_for_exit(pid, term_budget).await {
                            return self
                                .finish_stop(&mut state, outcome(StopMethod::GuestShutdown));
                        }
                    }
                    Err(err) => tracing::debug!(
                        error = %err,
                        "guest shutdown command failed; using signals"
                    ),
                }
            }
        }

        // Stage 2: SIGTERM.
        self.backend.terminate(pid, false).await?;
        if self.wait_for_exit(pid, term_budget).await {
            return self.finish_stop(&mut state, outcome(StopMethod::Sigterm));
        }

        // Stage 3: SIGKILL.
        self.backend.terminate(pid, true).await?;
        if !self.wait_for_exit(pid, Duration::from_secs(2)).await {
            bail!(
                "process {pid} did not exit after SIGKILL; \
                 instance '{name}' left in STOPPING"
            );
        }
        self.finish_stop(&mut state, outcome(StopMethod::Sigkill))
    }

    /// Stops every STARTING/READY instance concurrently (spec 8.9 `--all`).
    /// Results are sorted by instance name.
    pub async fn stop_all(
        self: &Arc<Self>,
        opts: &StopOptions,
    ) -> Vec<(String, Result<StopOutcome>)> {
        let names: Vec<String> = self
            .store
            .list()
            .unwrap_or_default()
            .iter()
            .filter(|s| {
                matches!(
                    s.status,
                    InstanceStatus::Starting | InstanceStatus::Ready
                )
            })
            .map(|s| s.name.clone())
            .collect();
        let mut set = tokio::task::JoinSet::new();
        for name in names {
            let mgr = Arc::clone(self);
            let opts = *opts;
            set.spawn(async move {
                let result = mgr.stop(&name, &opts).await;
                (name, result)
            });
        }
        let mut out = Vec::new();
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(pair) => out.push(pair),
                Err(err) => out.push((
                    "<unknown>".to_string(),
                    Err(anyhow::Error::from(err)),
                )),
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Records STOPPED with pid, qmp_port and boot_time_utc cleared
    /// (spec 8.9 step 4) and returns the outcome.
    fn finish_stop(
        &self,
        state: &mut InstanceState,
        outcome: StopOutcome,
    ) -> Result<StopOutcome> {
        state.status = InstanceStatus::Stopped;
        state.pid = None;
        state.qmp_port = None;
        state.boot_time_utc.clear();
        state.touch();
        self.store.save(state)?;
        Ok(outcome)
    }

    /// Waits until the process is gone, returning true when it exited.
    /// Polls every 100 ms (finer than the spec's 500 ms step; noted as a
    /// deviation in the Phase 8 audit).
    async fn wait_for_exit(&self, pid: u32, limit: Duration) -> bool {
        let step = Duration::from_millis(100);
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
                let alive = state
                    .pid
                    .map(|pid| self.backend.is_running(pid))
                    .unwrap_or(false);
                Ok(Some((state, alive)))
            }
            None => Ok(None),
        }
    }

    /// Lists every state file with liveness. Files are not deleted:
    /// STOPPED/ERROR records persist per spec 8.1.
    pub fn list(&self) -> Result<Vec<(InstanceState, bool)>> {
        let mut out = Vec::new();
        for state in self.store.list()? {
            let alive = state
                .pid
                .map(|pid| self.backend.is_running(pid))
                .unwrap_or(false);
            out.push((state, alive));
        }
        Ok(out)
    }

    /// Verified status report for one instance or all of them (spec 8.8):
    /// corrupt files surface as UNKNOWN entries; a STARTING/READY instance
    /// whose process died is persisted as STOPPED (pid cleared); live
    /// instances get a single 500 ms TCP SSH probe and a best-effort QMP
    /// `query-status`.
    pub async fn status_report(
        &self,
        name: Option<&str>,
    ) -> Result<Vec<InstanceStatusEntry>> {
        let dir = self.store.dir();
        let mut files: Vec<PathBuf> = Vec::new();
        if let Some(want) = name {
            let path = self.store.path_for(want)?;
            if !path.is_file() {
                return Err(PreflightError(format!(
                    "No instance named '{want}'. Start one with `foundry qemu boot {want}`"
                ))
                .into());
            }
            files.push(path);
        } else if dir.is_dir() {
            for entry in std::fs::read_dir(dir)? {
                let path = entry?.path();
                if path.extension().and_then(|e| e.to_str()) == Some("json") {
                    files.push(path);
                }
            }
            files.sort();
        }

        let mut out = Vec::new();
        for path in files {
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let parsed = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| serde_json::from_str::<InstanceState>(&text).ok());
            let entry = match parsed {
                Some(mut state) => {
                    let mut alive = false;
                    let mut ssh_verified = None;
                    let mut qmp_status = None;
                    if matches!(
                        state.status,
                        InstanceStatus::Starting | InstanceStatus::Ready
                    ) {
                        alive = state
                            .pid
                            .map(|pid| self.backend.is_running(pid))
                            .unwrap_or(false);
                        if alive {
                            let connected = matches!(
                                tokio::time::timeout(
                                    Duration::from_millis(500),
                                    TcpStream::connect(("127.0.0.1", state.ssh_port))
                                )
                                .await,
                                Ok(Ok(_))
                            );
                            ssh_verified = Some(connected);
                            if let Some(qmp) = state.qmp_port {
                                if let Some(resp) = qmp_command(qmp, "query-status").await {
                                    qmp_status = qmp_status_of(&resp);
                                }
                            }
                        } else {
                            state.status = InstanceStatus::Stopped;
                            state.pid = None;
                            state.touch();
                            self.store.save(&state)?;
                        }
                    }
                    InstanceStatusEntry {
                        name: state.name.clone(),
                        state: Some(state),
                        corrupt: false,
                        alive,
                        ssh_verified,
                        qmp_status,
                    }
                }
                None => InstanceStatusEntry {
                    name: stem,
                    state: None,
                    corrupt: true,
                    alive: false,
                    ssh_verified: None,
                    qmp_status: None,
                },
            };
            out.push(entry);
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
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
        started: Mutex<Vec<(CommandSpec, SpawnMode)>>,
        terminated: Mutex<Vec<(u32, bool)>>,
        /// Number of upcoming starts that exit immediately (no running pid).
        exit_immediately: Mutex<u32>,
        next_pid: Mutex<u32>,
        /// When true, SIGTERM does not end the process (SIGKILL still does).
        ignore_term: Mutex<bool>,
    }

    #[async_trait]
    impl VmBackend for FakeBackend {
        async fn start(&self, spec: &CommandSpec, mode: SpawnMode) -> Result<u32> {
            self.started.lock().unwrap().push((spec.clone(), mode));
            let mut next = self.next_pid.lock().unwrap();
            if *next == 0 {
                *next = 4242;
            }
            let pid = *next;
            *next += 1;
            drop(next);
            let mut exits = self.exit_immediately.lock().unwrap();
            if *exits > 0 {
                *exits -= 1;
                return Ok(pid);
            }
            self.running.lock().unwrap().push(pid);
            Ok(pid)
        }

        fn is_running(&self, pid: u32) -> bool {
            self.running.lock().unwrap().contains(&pid)
        }

        async fn terminate(&self, pid: u32, force: bool) -> Result<()> {
            self.terminated.lock().unwrap().push((pid, force));
            if !force && *self.ignore_term.lock().unwrap() {
                return Ok(());
            }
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

    fn opts() -> BootOptions {
        BootOptions {
            memory_mb: 512,
            timeout: Duration::from_millis(120),
            ..BootOptions::default()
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
        config.qemu.qemu_x86_64 = fake_binary.clone();
        config.qemu.qemu_aarch64 = fake_binary;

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

    fn test_state(name: &str, status: InstanceStatus) -> InstanceState {
        InstanceState {
            name: name.into(),
            status,
            pid: Some(1),
            ssh_port: 2222,
            qmp_port: None,
            arch: Arch::X86_64,
            image_path: PathBuf::from("/tmp/qnx.qcow2"),
            boot_time_utc: "2026-01-01T00:00:00Z".into(),
            last_active_utc: "2026-01-01T00:00:00Z".into(),
            kvm_enabled: false,
            memory_mb: 512,
            extra_flags: Vec::new(),
            foundry_version: "0.1.0".into(),
        }
    }

    #[test]
    fn state_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        let state = test_state("default", InstanceStatus::Ready);
        store.save(&state).unwrap();
        let loaded = store.load("default").unwrap().unwrap();
        assert_eq!(loaded, state);
        assert!(store.path_for("default").unwrap().is_file());
        store.delete("default").unwrap();
        assert!(store.load("default").unwrap().is_none());
    }

    #[test]
    fn corrupt_state_file_loads_as_dead_placeholder() {
        // Spec 16.4.4: schema-invalid state reads as DEAD, not an error.
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        std::fs::write(store.path_for("default").unwrap(), "{not json").unwrap();
        let loaded = store
            .load("default")
            .unwrap()
            .expect("corrupt file yields a placeholder, not None/error");
        assert_eq!(loaded.name, "default");
        assert_eq!(loaded.status, InstanceStatus::Error);
        assert_eq!(loaded.pid, None);
    }

    #[test]
    fn mismatched_name_state_file_loads_as_dead_placeholder() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        let other = test_state("someone-else", InstanceStatus::Ready);
        let path = store.path_for("default").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string(&other).unwrap()).unwrap();
        let loaded = store.load("default").unwrap().expect("placeholder");
        assert_eq!(loaded.name, "default");
        assert_eq!(loaded.status, InstanceStatus::Error);
        assert_eq!(loaded.pid, None);
    }

    #[test]
    fn state_file_emits_all_fields_with_nulls() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        let mut state = test_state("a", InstanceStatus::Stopped);
        state.pid = None;
        store.save(&state).unwrap();
        let text = std::fs::read_to_string(store.path_for("a").unwrap()).unwrap();
        for key in [
            "\"name\"",
            "\"status\"",
            "\"pid\"",
            "\"ssh_port\"",
            "\"qmp_port\"",
            "\"arch\"",
            "\"image_path\"",
            "\"boot_time_utc\"",
            "\"last_active_utc\"",
            "\"kvm_enabled\"",
            "\"memory_mb\"",
            "\"extra_flags\"",
            "\"foundry_version\"",
        ] {
            assert!(text.contains(key), "state JSON missing {key}:\n{text}");
        }
        assert!(text.contains("\"pid\": null"), "pid must be null:\n{text}");
        assert!(text.contains("\"qmp_port\": null"));
        assert!(text.contains("\"STOPPED\""));
    }

    #[test]
    fn state_file_status_is_uppercase_json() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        store
            .save(&test_state("a", InstanceStatus::Starting))
            .unwrap();
        let text = std::fs::read_to_string(store.path_for("a").unwrap()).unwrap();
        assert!(text.contains("\"STARTING\""));
    }

    #[test]
    fn legacy_booting_status_aliases_to_starting() {
        // Phase 5 state files wrote "BOOTING"; the alias keeps a new-schema
        // file carrying the old name readable. (Full Phase 5 schema
        // migration is out of scope: old fields fail loudly as corrupt.)
        let aliased = serde_json::from_str::<InstanceStatus>(r#""BOOTING""#).unwrap();
        assert_eq!(aliased, InstanceStatus::Starting);
    }

    #[test]
    fn save_leaves_no_temp_or_lock_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        store
            .save(&test_state("a", InstanceStatus::Ready))
            .unwrap();
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["a.json".to_string()], "{names:?}");
    }

    #[test]
    fn invalid_names_are_rejected() {
        assert!(InstanceStore::validate_name("").is_err());
        assert!(InstanceStore::validate_name("../escape").is_err());
        assert!(InstanceStore::validate_name("ok-name_1").is_ok());
    }

    #[test]
    fn corrupt_state_file_is_skipped_by_list_and_dead_on_load() {
        // Spec 16.4.4 (supersedes the Phase 5 error contract): a
        // schema-invalid file is skipped by list() and reads as a
        // DEAD placeholder via load(), never as an error.
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        std::fs::write(store.dir().join("bad.json"), "{not json").unwrap();
        store.save(&test_state("good", InstanceStatus::Ready)).unwrap();
        let names: Vec<String> = store
            .list()
            .unwrap()
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, vec!["good".to_string()]);
        let loaded = store.load("bad").unwrap().expect("dead placeholder");
        assert_eq!(loaded.name, "bad");
        assert_eq!(loaded.status, InstanceStatus::Error);
        assert_eq!(loaded.pid, None);
    }

    #[test]
    fn list_sorts_and_skips_non_json() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        std::fs::write(dir.path().join("notes.txt"), "x").unwrap();
        for name in ["b", "a"] {
            store.save(&test_state(name, InstanceStatus::Ready)).unwrap();
        }
        let names: Vec<String> = store.list().unwrap().into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["a".to_string(), "b".to_string()]);
    }

    #[tokio::test]
    async fn allocator_skips_reserved_and_busy_ports() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        let (lo, _) = SSH_PORT_RANGE;
        // Instance "holder" reserves the first two ports in the range.
        let mut a = test_state("holder", InstanceStatus::Ready);
        a.ssh_port = lo;
        a.qmp_port = Some(lo + 1);
        store.save(&a).unwrap();
        let chosen = allocate_ssh_port(&store).await.unwrap();
        assert!(chosen >= lo + 2, "reserved ports leaked: {chosen}");
    }

    #[tokio::test]
    async fn allocator_reports_exhaustion_with_range() {
        // Occupy every port in a tiny range, then allocate from it.
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let busy = listener.local_addr().unwrap().port();
        let reserved = HashSet::from([busy]);
        let err = allocate_in_range((busy, busy), &reserved).await.unwrap_err();
        assert!(err.to_string().contains(&busy.to_string()));
        assert!(err.to_string().contains("No available ports"));
    }

    #[tokio::test]
    async fn allocator_skips_a_busy_port() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let busy = listener.local_addr().unwrap().port();
        let chosen = allocate_in_range((busy, busy.saturating_add(4)), &HashSet::new())
            .await
            .unwrap();
        assert!(chosen > busy, "busy port was handed out");
    }

    #[test]
    fn sniff_detects_elf_architectures() {
        let mut x86 = vec![0x7fu8, b'E', b'L', b'F'];
        x86.resize(19, 0);
        x86[18] = 0x3e;
        let info = sniff_bytes(&x86);
        assert_eq!(info.format, ImageFormat::Elf);
        assert_eq!(info.arch, Some(Arch::X86_64));

        let mut arm = vec![0x7fu8, b'E', b'L', b'F'];
        arm.resize(19, 0);
        arm[18] = 0xb7;
        let info = sniff_bytes(&arm);
        assert_eq!(info.format, ImageFormat::Elf);
        assert_eq!(info.arch, Some(Arch::Aarch64));
    }

    #[test]
    fn sniff_detects_ifs_and_disk() {
        let ifs = sniff_bytes(&[0xeb, 0x7e, 0x57, 0x49, 0, 0]);
        assert_eq!(ifs.format, ImageFormat::Ifs);
        assert_eq!(ifs.arch, None);
        let disk = sniff_bytes(b"not an image at all");
        assert_eq!(disk.format, ImageFormat::Disk);
        assert_eq!(disk.arch, None);
    }

    #[test]
    fn accel_args_match_spec() {
        assert_eq!(Accel::Kvm.qemu_arg(), "kvm");
        assert_eq!(Accel::Hvf.qemu_arg(), "hvf");
        assert_eq!(Accel::Whpx.qemu_arg(), "whpx");
        assert_eq!(Accel::Tcg.qemu_arg(), "tcg,tb-size=512");
        assert_eq!(detect_accel(Arch::X86_64, true), Accel::Tcg);
    }

    #[test]
    fn version_parsing() {
        assert_eq!(
            parse_qemu_version("qemu-system-x86_64 (QEMU) 8.2.0\nCopyright").as_deref(),
            Some("8.2.0")
        );
        assert_eq!(parse_qemu_version("garbage"), None);
        assert!(version_lt("6.2.0", "7.0.0"));
        assert!(!version_lt("7.0.0", "7.0.0"));
        assert!(!version_lt("10.0.2", "7.0.0"));
    }

    #[test]
    fn bios_explicit_must_exist() {
        let err = resolve_bios(Some(Path::new("/definitely/missing/fw.fd")), None).unwrap_err();
        assert!(err.to_string().contains("not found"));
        assert!(resolve_bios(None, Some(Path::new("/definitely/missing/fw.fd")))
            .unwrap()
            .is_none());
    }

    fn launch() -> LaunchSpec {
        LaunchSpec {
            binary: PathBuf::from("qemu-system-x86_64"),
            name: "default".into(),
            arch: Arch::X86_64,
            accel: Accel::Tcg,
            memory_mb: 512,
            image: PathBuf::from("qnx.ifs"),
            format: ImageFormat::Ifs,
            ssh_port: 10022,
            qmp_port: Some(10222),
            bios: None,
            serial: SerialMode::Attached,
            extra_flags: vec!["-snapshot".into()],
        }
    }

    #[test]
    fn qemu_command_x86_64_matches_spec_order() {
        let spec = build_qemu_command(&launch());
        assert_eq!(
            spec.args,
            vec![
                "-name",
                "foundry-default",
                "-machine",
                "q35",
                "-cpu",
                "max",
                "-accel",
                "tcg,tb-size=512",
                "-m",
                "512M",
                "-kernel",
                "qnx.ifs",
                "-netdev",
                "user,id=net0,hostfwd=tcp:127.0.0.1:10022-:22",
                "-device",
                "virtio-net-pci,netdev=net0",
                "-serial",
                "mon:stdio",
                "-qmp",
                "tcp:127.0.0.1:10222,server=on,wait=off",
                "-display",
                "none",
                "-usb",
                "-device",
                "usb-tablet",
                "-snapshot",
            ]
        );
    }

    #[test]
    fn qemu_command_aarch64_disk_detached() {
        let mut l = launch();
        l.name = "arm1".into();
        l.arch = Arch::Aarch64;
        l.accel = Accel::Kvm;
        l.memory_mb = 2048;
        l.image = PathBuf::from("disk.img");
        l.format = ImageFormat::Disk;
        l.ssh_port = 10031;
        l.qmp_port = None;
        l.bios = Some(PathBuf::from("edk2.fd"));
        l.serial = SerialMode::File(PathBuf::from("arm1-serial.log"));
        l.extra_flags = Vec::new();
        let spec = build_qemu_command(&l);
        assert_eq!(
            spec.args,
            vec![
                "-name",
                "foundry-arm1",
                "-machine",
                "virt,gic-version=3",
                "-cpu",
                "cortex-a53",
                "-accel",
                "kvm",
                "-m",
                "2048M",
                "-bios",
                "edk2.fd",
                "-drive",
                "file=disk.img,format=raw,if=virtio",
                "-netdev",
                "user,id=net0,hostfwd=tcp:127.0.0.1:10031-:22",
                "-device",
                "virtio-net-pci,netdev=net0",
                "-serial",
                "file:arm1-serial.log",
                "-display",
                "none",
                "-usb",
                "-device",
                "usb-tablet",
            ]
        );
    }

    #[tokio::test]
    async fn qmp_handshake_succeeds_against_a_talking_stub() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Write as _};
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.write_all(b"{\"QMP\": {\"version\": {\"qemu\": {\"major\": 8}}, \"capabilities\": []}}\n");
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
                assert!(line.contains("qmp_capabilities"), "stub got: {line}");
                let _ = stream.write_all(b"{\"return\": {}}\n");
            }
        });
        assert!(qmp_handshake(port).await);
    }

    #[tokio::test]
    async fn qmp_handshake_fails_fast_on_a_closed_port() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        assert!(!qmp_handshake(port).await);
    }

    #[tokio::test]
    async fn boot_then_reach_ready_state() {
        let h = harness(true, 1);
        let outcome = h.manager.boot("default", &opts()).await.unwrap();
        assert_eq!(outcome.state.status, InstanceStatus::Ready);
        assert_eq!(outcome.state.pid, Some(4242));
        assert_eq!(outcome.state.qmp_port, None, "no QMP listener in harness");
        assert!(
            outcome.warnings.iter().any(|w| w.contains("QMP")),
            "expected a QMP warning: {:?}",
            outcome.warnings
        );
        assert_eq!(h.backend.started.lock().unwrap().len(), 1);
        let saved = h.manager.store().load("default").unwrap().unwrap();
        assert_eq!(saved.status, InstanceStatus::Ready);
        assert_eq!(saved.image_path, h.image);
        assert_eq!(saved.memory_mb, 512);
        assert!(!saved.boot_time_utc.is_empty());
    }

    #[tokio::test]
    async fn second_boot_of_a_running_instance_is_rejected() {
        let h = harness(true, 0);
        h.manager.boot("default", &opts()).await.unwrap();
        let err = h.manager.boot("default", &opts()).await.unwrap_err();
        assert!(err.to_string().contains("already running"));
        assert_eq!(h.backend.started.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn stale_state_file_allows_a_fresh_boot() {
        let h = harness(true, 0);
        let mut stale = test_state("default", InstanceStatus::Ready);
        stale.pid = Some(99);
        stale.image_path = h.image.clone();
        h.manager.store().save(&stale).unwrap();
        let outcome = h.manager.boot("default", &opts()).await.unwrap();
        assert_eq!(outcome.state.pid, Some(4242));
    }

    #[tokio::test]
    async fn boot_retries_when_qemu_exits_early() {
        let h = harness(true, 0);
        *h.backend.exit_immediately.lock().unwrap() = 2;
        let outcome = h.manager.boot("default", &opts()).await.unwrap();
        assert_eq!(outcome.state.status, InstanceStatus::Ready);
        assert_eq!(h.backend.started.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn boot_fails_after_three_early_exits() {
        let h = harness(true, 0);
        *h.backend.exit_immediately.lock().unwrap() = 9;
        let err = h.manager.boot("default", &opts()).await.unwrap_err();
        assert!(err.to_string().contains("exited early"), "{err}");
        assert_eq!(h.backend.started.lock().unwrap().len(), 3);
        let saved = h.manager.store().load("default").unwrap().unwrap();
        assert_eq!(saved.status, InstanceStatus::Error);
        assert_eq!(saved.pid, None);
    }

    #[tokio::test]
    async fn boot_timeout_detached_kills_and_records_error() {
        let h = harness(true, 1_000);
        let mut o = opts();
        o.detach = true;
        let err = h.manager.boot("slow", &o).await.unwrap_err();
        assert!(err.to_string().contains("did not become ready"));
        let saved = h.manager.store().load("slow").unwrap().unwrap();
        assert_eq!(saved.status, InstanceStatus::Error);
        assert_eq!(saved.pid, None);
        let terminated = h.backend.terminated.lock().unwrap();
        assert!(terminated.iter().any(|(pid, force)| *pid == 4242 && *force));
    }

    #[tokio::test]
    async fn boot_timeout_attached_leaves_process_running() {
        let h = harness(true, 1_000);
        let err = h.manager.boot("slow", &opts()).await.unwrap_err();
        assert!(err.to_string().contains("left running"), "{err}");
        let saved = h.manager.store().load("slow").unwrap().unwrap();
        assert_eq!(saved.status, InstanceStatus::Error);
        assert!(
            h.backend.terminated.lock().unwrap().is_empty(),
            "attached QEMU must not be killed on timeout"
        );
    }

    #[tokio::test]
    async fn boot_below_memory_minimum_fails_before_state_write() {
        let h = harness(true, 0);
        let mut o = opts();
        o.memory_mb = 128;
        let err = h.manager.boot("default", &o).await.unwrap_err();
        assert!(err.to_string().contains("256"));
        assert!(h.manager.store().load("default").unwrap().is_none());
        assert!(h.backend.started.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn boot_without_image_fails_early() {
        let h = harness(false, 0);
        let err = h.manager.boot("default", &opts()).await.unwrap_err();
        assert!(err.to_string().contains("Image not found"), "{err}");
        assert!(h.backend.started.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn boot_with_explicit_missing_bios_fails_aarch64_preflight() {
        let h = harness(true, 0);
        let mut o = opts();
        o.arch = Some(Arch::Aarch64);
        o.bios = Some(PathBuf::from("/definitely/missing/fw.fd"));
        let err = h.manager.boot("default", &o).await.unwrap_err();
        assert!(err.to_string().contains("bios"), "{err}");
        assert!(h.manager.store().load("default").unwrap().is_none());
    }

    fn fast_stop() -> StopOptions {
        StopOptions {
            force: false,
            timeout: Duration::from_millis(300),
        }
    }

    /// Crafted READY state whose pid the fake backend considers alive.
    fn running_state(h: &Harness, name: &str) -> InstanceState {
        let mut state = test_state(name, InstanceStatus::Ready);
        state.pid = Some(4242);
        state.image_path = h.image.clone();
        h.manager.store().save(&state).unwrap();
        h.backend.running.lock().unwrap().push(4242);
        state
    }

    #[tokio::test]
    async fn stop_running_instance_records_stopped() {
        let h = harness(true, 0);
        h.manager.boot("default", &opts()).await.unwrap();
        let outcome = h.manager.stop("default", &fast_stop()).await.unwrap();
        // Boot recorded no QMP port against the fake, so SIGTERM ends it.
        assert_eq!(outcome.method, StopMethod::Sigterm);
        assert_eq!(outcome.was_status, InstanceStatus::Ready);
        let saved = h.manager.store().load("default").unwrap().unwrap();
        assert_eq!(saved.status, InstanceStatus::Stopped);
        assert_eq!(saved.pid, None);
        assert_eq!(saved.qmp_port, None);
        assert!(saved.boot_time_utc.is_empty());
    }

    #[tokio::test]
    async fn stop_asks_a_ready_guest_to_shut_down_first() {
        let h = harness(true, 0);
        h.manager.boot("default", &opts()).await.unwrap();
        let guest = Arc::new(FakeGuest {
            backend: h.backend.clone(),
            exits_cleanly: true,
            calls: Mutex::new(0),
        });
        let h = with_guest(h, guest.clone());

        let outcome = h.manager.stop("default", &fast_stop()).await.unwrap();
        assert_eq!(outcome.method, StopMethod::GuestShutdown);
        assert_eq!(*guest.calls.lock().unwrap(), 1, "guest was not asked");
        assert!(
            h.backend.terminated.lock().unwrap().is_empty(),
            "signals were used even though the guest exited cleanly"
        );
        let saved = h.manager.store().load("default").unwrap().unwrap();
        assert_eq!(saved.status, InstanceStatus::Stopped);
    }

    #[tokio::test]
    async fn stop_falls_back_to_signals_when_the_guest_stays_up() {
        let h = harness(true, 0);
        h.manager.boot("default", &opts()).await.unwrap();
        let guest = Arc::new(FakeGuest {
            backend: h.backend.clone(),
            exits_cleanly: false,
            calls: Mutex::new(0),
        });
        let h = with_guest(h, guest.clone());

        let outcome = h.manager.stop("default", &fast_stop()).await.unwrap();
        assert_eq!(outcome.method, StopMethod::Sigterm);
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
        let mut stale = test_state("gone", InstanceStatus::Ready);
        stale.pid = Some(777);
        stale.image_path = h.image.clone();
        h.manager.store().save(&stale).unwrap();
        let outcome = h.manager.stop("gone", &fast_stop()).await.unwrap();
        assert_eq!(outcome.method, StopMethod::AlreadyStopped);
        let saved = h.manager.store().load("gone").unwrap().unwrap();
        assert_eq!(saved.status, InstanceStatus::Stopped);
        assert_eq!(saved.pid, None);
    }

    #[tokio::test]
    async fn stop_unknown_instance_is_a_clear_error() {
        let h = harness(true, 0);
        let err = h.manager.stop("nope", &fast_stop()).await.unwrap_err();
        assert!(err.to_string().contains("no QEMU instance named"));
        assert!(
            err.downcast_ref::<PreflightError>().is_some(),
            "unknown instance should be a preflight (exit 2) error: {err}"
        );
    }

    #[tokio::test]
    async fn stop_via_qmp_powerdown() {
        let h = harness(true, 0);
        let mut state = running_state(&h, "default");
        // Stub QMP server: caps handshake, then records the powerdown and
        // makes the fake process exit shortly after.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let qmp_port = listener.local_addr().unwrap().port();
        state.qmp_port = Some(qmp_port);
        h.manager.store().save(&state).unwrap();
        let backend = h.backend.clone();
        std::thread::spawn(move || {
            use std::io::{BufRead as _, BufReader, Write as _};
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = stream.write_all(b"{\"QMP\": {\"version\": {}, \"capabilities\": []}}\n");
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line); // qmp_capabilities
                let _ = stream.write_all(b"{\"return\": {}}\n");
                let _ = reader.read_line(&mut line); // system_powerdown
                assert!(
                    line.contains("system_powerdown"),
                    "stub got unexpected command: {line}"
                );
                let _ = stream.write_all(b"{\"return\": {}}\n");
                std::thread::sleep(Duration::from_millis(200));
                backend.running.lock().unwrap().retain(|p| *p != 4242);
            }
        });

        let opts = StopOptions {
            force: false,
            timeout: Duration::from_secs(3),
        };
        let outcome = h.manager.stop("default", &opts).await.unwrap();
        assert_eq!(outcome.method, StopMethod::QmpPowerdown);
        assert!(
            h.backend.terminated.lock().unwrap().is_empty(),
            "signals were used even though QMP powerdown worked"
        );
        let saved = h.manager.store().load("default").unwrap().unwrap();
        assert_eq!(saved.status, InstanceStatus::Stopped);
        assert_eq!(saved.pid, None);
        assert_eq!(saved.qmp_port, None);
        assert!(saved.boot_time_utc.is_empty());
    }

    #[tokio::test]
    async fn stop_force_kills_immediately() {
        let h = harness(true, 0);
        let mut state = running_state(&h, "default");
        state.qmp_port = Some(19999); // would be tried gracefully; force skips it
        h.manager.store().save(&state).unwrap();
        let opts = StopOptions {
            force: true,
            timeout: Duration::from_secs(15),
        };
        let outcome = h.manager.stop("default", &opts).await.unwrap();
        assert_eq!(outcome.method, StopMethod::Sigkill);
        assert_eq!(
            h.backend.terminated.lock().unwrap().as_slice(),
            &[(4242, true)],
            "force must go straight to SIGKILL"
        );
    }

    #[tokio::test]
    async fn stop_escalates_sigterm_to_sigkill() {
        let h = harness(true, 0);
        *h.backend.ignore_term.lock().unwrap() = true;
        running_state(&h, "default");
        let outcome = h.manager.stop("default", &fast_stop()).await.unwrap();
        assert_eq!(outcome.method, StopMethod::Sigkill);
        assert_eq!(
            h.backend.terminated.lock().unwrap().as_slice(),
            &[(4242, false), (4242, true)]
        );
    }

    #[tokio::test]
    async fn stop_all_stops_every_running_instance() {
        let h = harness(true, 0);
        h.manager.boot("a", &opts()).await.unwrap();
        h.manager.boot("b", &opts()).await.unwrap();
        let store_dir = h.manager.store().dir().to_path_buf();
        let manager = Arc::new(h.manager);
        let results = manager.stop_all(&fast_stop()).await;
        assert_eq!(results.len(), 2);
        for (name, result) in &results {
            assert!(result.is_ok(), "stop {name} failed: {:?}", result.as_ref().err());
        }
        let store = InstanceStore::new(store_dir);
        for n in ["a", "b"] {
            let saved = store.load(n).unwrap().unwrap();
            assert_eq!(saved.status, InstanceStatus::Stopped, "{n}");
            assert_eq!(saved.pid, None, "{n}");
        }
    }

    #[tokio::test]
    async fn list_reports_liveness_without_pruning() {
        let h = harness(true, 0);
        h.manager.boot("default", &opts()).await.unwrap();
        let mut stale = test_state("stale", InstanceStatus::Ready);
        stale.pid = Some(555);
        stale.ssh_port = 2223;
        stale.image_path = h.image.clone();
        h.manager.store().save(&stale).unwrap();
        let listed = h.manager.list().unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed
            .iter()
            .any(|(s, alive)| s.name == "default" && *alive));
        assert!(listed
            .iter()
            .any(|(s, alive)| s.name == "stale" && !*alive));
        // Spec 8.1: STOPPED/ERROR records persist; list must not delete.
        assert!(h.manager.store().load("stale").unwrap().is_some());
    }

    #[test]
    fn ssh_hint_uses_the_instance_port() {
        let mut state = test_state("a", InstanceStatus::Ready);
        state.ssh_port = 2323;
        assert_eq!(state.ssh_hint("root"), "ssh -p 2323 root@127.0.0.1");
    }

    #[test]
    fn wait_policy_defaults_match_spec_backoff() {
        let policy = WaitPolicy::default();
        assert_eq!(
            policy.delays,
            vec![
                Duration::from_secs(1),
                Duration::from_secs(2),
                Duration::from_secs(4)
            ]
        );
        assert_eq!(policy.total, Duration::from_secs(60));
    }

    #[tokio::test]
    async fn dry_run_x86_64_prints_kernel_command_without_state() {
        let h = harness(true, 0);
        let mut o = opts();
        o.image = Some(PathBuf::from("fake.ifs"));
        o.memory_mb = 512;
        let (line, _warnings) = h.manager.dry_run("default", &o).await.unwrap();
        assert!(line.contains("-machine q35"), "{line}");
        assert!(line.contains("-cpu max"), "{line}");
        assert!(line.contains("-m 512M"), "{line}");
        assert!(line.contains("-kernel fake.ifs"), "{line}");
        // Port comes from the live bind-probe allocator (10022
        // unless momentarily bound by a parallel test's probe), so
        // assert the shape rather than the exact port.
        assert!(line.contains("hostfwd=tcp:127.0.0.1:"), "{line}");
        assert!(line.contains("-:22"), "{line}");
        assert!(line.contains("-display none"), "{line}");
        assert!(
            h.manager.store().load("default").unwrap().is_none(),
            "dry-run must not write state"
        );
        assert!(h.backend.started.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn dry_run_aarch64_and_config_driven_defaults() {
        let h = harness(true, 0);
        let mut o = opts();
        o.arch = Some(Arch::Aarch64);
        o.image = Some(PathBuf::from("fake.ifs"));
        let (line, warnings) = h.manager.dry_run("arm", &o).await.unwrap();
        assert!(line.contains("virt,gic-version=3"), "{line}");
        assert!(line.contains("cortex-a53"), "{line}");
        assert!(
            warnings.iter().any(|w| w.contains("UEFI firmware")),
            "expected bios warning: {warnings:?}"
        );
    }

    #[tokio::test]
    async fn dry_run_respects_config_default_arch_and_memory() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("qnx.img");
        std::fs::write(&image, b"img").unwrap();
        let mut config = Config::default();
        config.qemu.default_arch = Some(Arch::Aarch64);
        config.qemu.default_memory_mb = Some(1024);
        config.qemu.image = Some(image);
        let manager = QemuManager::new(
            config,
            InstanceStore::new(dir.path().join("instances")),
            Arc::new(FakeBackend::default()),
            Arc::new(FakeProbe {
                failures_left: Mutex::new(0),
            }),
            fast_policy(),
        );
        let mut o = opts();
        o.memory_mb = 1024;
        let (line, _) = manager.dry_run("cfg", &o).await.unwrap();
        assert!(line.contains("cortex-a53"), "config default_arch ignored: {line}");
        assert!(line.contains("-m 1024M"), "config default_memory_mb ignored: {line}");
        // Explicit --arch beats config.
        let mut o2 = opts();
        o2.arch = Some(Arch::X86_64);
        o2.memory_mb = 1024;
        let (line2, _) = manager.dry_run("cfg", &o2).await.unwrap();
        assert!(line2.contains("-machine q35"), "--arch must win: {line2}");
    }

    #[tokio::test]
    async fn poll_detects_early_exit_within_a_long_delay() {
        let h = harness(true, 1_000);
        h.backend.running.lock().unwrap().push(4242);
        let manager = QemuManager::new(
            Config::default(),
            h.manager.store().clone(),
            h.backend.clone(),
            Arc::new(FakeProbe {
                failures_left: Mutex::new(1_000),
            }),
            WaitPolicy {
                initial_delay: Duration::from_millis(5),
                delays: vec![Duration::from_secs(5)],
                total: Duration::from_secs(30),
                stop_grace: Duration::from_millis(100),
            },
        );
        let backend = h.backend.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            backend.running.lock().unwrap().clear();
        });
        let started = Instant::now();
        let outcome = manager
            .poll_ready(4242, 10022, Duration::from_secs(30))
            .await;
        assert_eq!(outcome, PollOutcome::ExitedEarly);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "early exit took {:?} to notice (delay was 5s)",
            started.elapsed()
        );
    }

    struct TimingProbe {
        failures_left: Mutex<u32>,
        calls: Mutex<Vec<Instant>>,
    }

    #[async_trait]
    impl HealthProbe for TimingProbe {
        async fn probe(&self, _ssh_port: u16) -> bool {
            self.calls.lock().unwrap().push(Instant::now());
            let mut left = self.failures_left.lock().unwrap();
            if *left > 0 {
                *left -= 1;
                false
            } else {
                true
            }
        }
    }

    #[tokio::test]
    async fn poll_backoff_schedule_scales_with_policy() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("qnx.img");
        std::fs::write(&image, b"img").unwrap();
        let fake_binary = dir.path().join("qemu-system-x86_64");
        std::fs::write(&fake_binary, b"#!fake\n").unwrap();
        let mut config = Config::default();
        config.qemu.image = Some(image);
        config.qemu.qemu_x86_64 = fake_binary;
        let probe = Arc::new(TimingProbe {
            failures_left: Mutex::new(3),
            calls: Mutex::new(Vec::new()),
        });
        let manager = QemuManager::new(
            config,
            InstanceStore::new(dir.path().join("instances")),
            Arc::new(FakeBackend::default()),
            probe.clone(),
            WaitPolicy {
                initial_delay: Duration::from_millis(100),
                delays: vec![Duration::from_millis(200), Duration::from_millis(400)],
                total: Duration::from_secs(30),
                stop_grace: Duration::from_millis(100),
            },
        );
        let mut o = opts();
        o.timeout = Duration::from_secs(30);
        manager.boot("default", &o).await.unwrap();
        let calls = probe.calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 4, "expected 3 failures + 1 success");
        let gaps: Vec<Duration> = calls.windows(2).map(|w| w[1] - w[0]).collect();
        // Nominal 200ms, 400ms, 400ms (last delay repeats). Wide bounds for CI load.
        assert!(
            gaps[0] >= Duration::from_millis(150) && gaps[0] <= Duration::from_millis(700),
            "gap1 {:?}",
            gaps[0]
        );
        assert!(
            gaps[1] >= Duration::from_millis(300) && gaps[1] <= Duration::from_millis(1100),
            "gap2 {:?}",
            gaps[1]
        );
        assert!(gaps[2] >= gaps[1] * 3 / 5, "gap3 {:?} should repeat ~400ms", gaps[2]);
    }

    #[tokio::test]
    async fn parallel_boots_get_distinct_ports() {
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("qnx.img");
        std::fs::write(&image, b"img").unwrap();
        let fake_binary = dir.path().join("qemu-system-x86_64");
        std::fs::write(&fake_binary, b"#!fake\n").unwrap();
        let store_dir = dir.path().join("instances");
        let make_manager = || {
            let mut config = Config::default();
            config.qemu.image = Some(image.clone());
            config.qemu.qemu_x86_64 = fake_binary.clone();
            QemuManager::new(
                config,
                InstanceStore::new(store_dir.clone()),
                Arc::new(FakeBackend::default()),
                Arc::new(FakeProbe {
                    failures_left: Mutex::new(0),
                }),
                fast_policy(),
            )
        };
        let m1 = make_manager();
        let m2 = make_manager();
        let o1 = opts();
        let o2 = opts();
        let (r1, r2) = tokio::join!(m1.boot("alpha", &o1), m2.boot("beta", &o2));
        let s1 = r1.unwrap().state;
        let s2 = r2.unwrap().state;
        assert_ne!(s1.ssh_port, s2.ssh_port, "parallel boots shared an SSH port");
        assert!(
            (SSH_PORT_RANGE.0..=SSH_PORT_RANGE.1).contains(&s1.ssh_port)
                && (SSH_PORT_RANGE.0..=SSH_PORT_RANGE.1).contains(&s2.ssh_port)
        );
    }

    #[tokio::test]
    async fn status_report_marks_dead_ready_as_stopped() {
        let h = harness(true, 0);
        let mut state = test_state("default", InstanceStatus::Ready);
        state.pid = Some(4242); // not in FakeBackend.running -> dead
        state.image_path = h.image.clone();
        h.manager.store().save(&state).unwrap();
        let entries = h.manager.status_report(None).await.unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].short_status(), "STOPPED");
        assert!(!entries[0].alive);
        let saved = h.manager.store().load("default").unwrap().unwrap();
        assert_eq!(saved.status, InstanceStatus::Stopped);
        assert_eq!(saved.pid, None);
    }

    #[tokio::test]
    async fn status_report_verifies_ssh_and_reads_qmp() {
        let h = harness(true, 0);
        // SSH listener held open -> TCP probe connects.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let ssh_port = listener.local_addr().unwrap().port();
        // Stub QMP server speaking just enough protocol.
        let qmp_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let qmp_port = qmp_listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::{BufRead as _, BufReader, Write as _};
            if let Ok((mut stream, _)) = qmp_listener.accept() {
                let _ = stream.write_all(b"{\"QMP\": {\"version\": {\"qemu\": {\"major\": 8}}, \"capabilities\": []}}\n");
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                let _ = reader.read_line(&mut line); // qmp_capabilities
                let _ = stream.write_all(b"{\"return\": {}}\n");
                let _ = reader.read_line(&mut line); // query-status
                assert!(line.contains("query-status"), "stub got: {line}");
                let _ = stream
                    .write_all(b"{\"return\": {\"status\": \"running\", \"running\": true}}\n");
            }
        });
        let mut state = test_state("default", InstanceStatus::Ready);
        state.pid = Some(4242);
        state.ssh_port = ssh_port;
        state.qmp_port = Some(qmp_port);
        state.image_path = h.image.clone();
        h.manager.store().save(&state).unwrap();
        h.backend.running.lock().unwrap().push(4242);

        let entries = h.manager.status_report(Some("default")).await.unwrap();
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert!(e.alive);
        assert_eq!(e.ssh_verified, Some(true));
        assert_eq!(e.qmp_status.as_deref(), Some("running"));
        assert_eq!(e.display_status(), "READY (verified)");
    }

    #[tokio::test]
    async fn status_report_unverified_when_ssh_refused() {
        let h = harness(true, 0);
        let probe_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let closed_port = probe_listener.local_addr().unwrap().port();
        drop(probe_listener);
        let mut state = test_state("default", InstanceStatus::Ready);
        state.pid = Some(4242);
        state.ssh_port = closed_port;
        state.image_path = h.image.clone();
        h.manager.store().save(&state).unwrap();
        h.backend.running.lock().unwrap().push(4242);
        let entries = h.manager.status_report(None).await.unwrap();
        assert_eq!(entries[0].ssh_verified, Some(false));
        assert_eq!(
            entries[0].display_status(),
            "READY (unverified — SSH unreachable)"
        );
    }

    #[tokio::test]
    async fn status_report_corrupt_file_is_unknown() {
        let h = harness(true, 0);
        std::fs::create_dir_all(h.manager.store().dir()).unwrap();
        std::fs::write(
            h.manager.store().dir().join("broken.json"),
            "{not json",
        )
        .unwrap();
        let entries = h.manager.status_report(None).await.unwrap();
        let broken = entries.iter().find(|e| e.name == "broken").unwrap();
        assert!(broken.corrupt);
        assert_eq!(broken.short_status(), "UNKNOWN");
    }

    #[test]
    fn qmp_status_extraction() {
        assert_eq!(
            qmp_status_of("{\"return\": {\"status\": \"paused\", \"running\": false}}")
                .as_deref(),
            Some("paused")
        );
        assert_eq!(qmp_status_of("{\"return\": {}}"), None);
    }

    #[test]
    fn concurrent_saves_never_produce_corrupt_reads() {
        // DoD: racing writers on one state file (lock + temp + atomic
        // rename) must never yield a torn read.
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(InstanceStore::new(dir.path()));
        let mut handles = Vec::new();
        for _ in 0..4 {
            let store = Arc::clone(&store);
            handles.push(std::thread::spawn(move || {
                for i in 0..50 {
                    let mut state = test_state("race", InstanceStatus::Ready);
                    state.memory_mb = 512 + i;
                    store
                        .save(&state)
                        .unwrap_or_else(|e| panic!("thread save iter {i}: {e:#}"));
                    let loaded = store
                        .load("race")
                        .unwrap_or_else(|e| panic!("thread load iter {i}: {e:#}"))
                        .expect("state exists");
                    assert_eq!(loaded.name, "race");
                }
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
        assert!(store.load("race").unwrap().is_some());
    }

    #[tokio::test]
    async fn boot_fails_cleanly_when_ssh_ports_exhausted() {
        // DoD: with every SSH port in range claimed by READY state files,
        // boot fails with the exhaustion message — no hang, no stray
        // STARTING record, no out-of-range bind.
        let h = harness(true, 0);
        for (i, port) in (SSH_PORT_RANGE.0..=SSH_PORT_RANGE.1).enumerate() {
            let mut state = test_state(&format!("inst{i}"), InstanceStatus::Ready);
            state.ssh_port = port;
            state.image_path = h.image.clone();
            h.manager.store().save(&state).unwrap();
        }
        let err = h.manager.boot("default", &opts()).await.unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("No available ports in range"), "{msg}");
        assert!(
            h.manager.store().load("default").unwrap().is_none(),
            "failed boot must not leave a STARTING record"
        );
    }
}
