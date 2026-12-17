//! `foundry qemu` subcommands (Phase 8).
//!
//! Phase 8.0-8.4 implements `boot` for real; deploy/test/shell/status/stop
//! are declared with their final argument shape and return an explicit
//! "built in Phase 8.x" error until their sub-phases land.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as AnyhowContext, Result};
use clap::{Args, CommandFactory, Subcommand};
use foundry_core::guest::{self, DeployOptions, TestOptions, TestVerdict};
use foundry_core::proc::SystemRunner;
use foundry_core::qemu::{
    BootOptions, InstanceStatus, InstanceStatusEntry, InstanceStore, QemuManager, StopMethod,
    StopOptions, StopOutcome, SystemBackend, TcpHealthProbe, WaitPolicy, VmBackend,
};
use foundry_core::ssh::SshExecutor;

use super::Context;

/// `foundry qemu` subcommands (spec 8.0).
#[derive(Subcommand, Debug)]
pub enum QemuAction {
    /// Boot a QNX instance in QEMU (Phase 8.4).
    ///
    /// Networking uses QEMU user-mode NAT with a hostfwd SSH port —
    /// no bridge or tap setup, works identically on Linux, Windows,
    /// and macOS. (Bridge/tap networking on macOS needs a setuid
    /// helper and is not used.) On macOS, acceleration is
    /// Hypervisor.framework (HVF), enabled automatically when the
    /// host CPU supports it; `foundry doctor` probes kern.hv_support.
    Boot(BootArgs),
    /// Deploy a binary to a running instance (Phase 8.5).
    Deploy(DeployArgs),
    /// Execute a binary on the guest and report PASS/FAIL (Phase 8.6).
    Test(TestArgs),
    /// Open an interactive shell in the guest (Phase 8.7).
    Shell(ShellArgs),
    /// Show instance state (Phase 8.8).
    Status(StatusArgs),
    /// Stop a running instance (Phase 8.9).
    Stop(StopArgs),
}

/// `foundry qemu status` flags (spec 8.8).
#[derive(Args, Debug)]
pub struct StatusArgs {
    /// Instance name (omit for all instances).
    pub name: Option<String>,
    /// Append the last 50 lines of the serial console log.
    #[arg(long)]
    pub logs: bool,
    /// Output format: `terminal` (default) or `json` (NDJSON).
    #[arg(long, value_name = "FMT")]
    pub format: Option<String>,
}

/// `foundry qemu stop` flags (spec 8.9).
#[derive(Args, Debug)]
pub struct StopArgs {
    /// Instance name (default: "default"; omit together with `--all`).
    pub name: Option<String>,
    /// Kill immediately with SIGKILL, skipping graceful shutdown.
    #[arg(long)]
    pub force: bool,
    /// Graceful shutdown budget in seconds (default 15).
    #[arg(long, value_name = "SECS")]
    pub timeout: Option<u64>,
    /// Stop every running instance concurrently.
    #[arg(long)]
    pub all: bool,
}

/// `foundry qemu deploy` flags (spec 8.5).
#[derive(Args, Debug)]
pub struct DeployArgs {
    /// `[NAME] <BINARY>`: instance name (default "default") and the
    /// host-side binary or directory to transfer. One argument means
    /// just the binary (instance "default").
    #[arg(value_name = "[NAME] <BINARY>", num_args = 1..=2)]
    pub positionals: Vec<String>,
    /// Guest destination path (default: `/tmp/<binary-basename>`).
    #[arg(long, value_name = "PATH")]
    pub dest: Option<String>,
    /// SSH username on the guest (default: root).
    #[arg(long, value_name = "USER")]
    pub user: Option<String>,
    /// Path to an SSH private key (default: system default).
    #[arg(long, value_name = "PATH")]
    pub key: Option<PathBuf>,
    /// Deploy a directory tree recursively (`scp -r`).
    #[arg(long)]
    pub recursive: bool,
    /// Run `strip` on the guest after transfer (best effort).
    #[arg(long)]
    pub strip: bool,
}

/// `foundry qemu test` flags (spec 8.6).
#[derive(Args, Debug)]
pub struct TestArgs {
    /// `[NAME] <BINARY>`: instance name (default "default") and the
    /// host-side binary to deploy and execute.
    #[arg(value_name = "[NAME] <BINARY>", num_args = 1..=2)]
    pub positionals: Vec<String>,
    /// Arguments passed to the binary on the guest.
    #[arg(long, value_name = "ARG", num_args = 1..)]
    pub args: Vec<String>,
    /// Guest destination path (default: `/tmp/<binary-basename>`).
    #[arg(long, value_name = "PATH")]
    pub dest: Option<String>,
    /// Maximum seconds to wait for the binary to exit (default: 30).
    #[arg(long, value_name = "SECS")]
    pub timeout: Option<u64>,
    /// Additional exit codes treated as PASS (repeatable).
    #[arg(long = "pass-on-exit", value_name = "CODE")]
    pub pass_on_exit: Vec<i32>,
    /// Environment variable for the remote run, `KEY=VALUE` (repeatable).
    #[arg(long, value_name = "KEY=VALUE")]
    pub env: Vec<String>,
    /// Skip the deploy step; binary must already be at `--dest`.
    #[arg(long = "no-deploy")]
    pub no_deploy: bool,
    /// Capture stdout/stderr into the result instead of streaming them.
    #[arg(long = "capture-output")]
    pub capture_output: bool,
    /// SSH username on the guest (deploy step; default: root).
    #[arg(long, value_name = "USER")]
    pub user: Option<String>,
    /// Path to an SSH private key (deploy step; default: system default).
    #[arg(long, value_name = "PATH")]
    pub key: Option<PathBuf>,
    /// Output format: `terminal` (default) or `json`.
    #[arg(long, value_name = "FMT")]
    pub format: Option<String>,
}

/// `foundry qemu shell` flags (spec 8.7).
#[derive(Args, Debug)]
pub struct ShellArgs {
    /// Instance name (default: "default").
    pub name: Option<String>,
    /// SSH username on the guest (default: root).
    #[arg(long, value_name = "USER")]
    pub user: Option<String>,
    /// Path to an SSH private key (default: system default).
    #[arg(long, value_name = "PATH")]
    pub key: Option<PathBuf>,
    /// Execute a single command and exit instead of opening a shell.
    #[arg(long, value_name = "CMD")]
    pub command: Option<String>,
}

/// `foundry qemu boot` flags (spec 8.4).
#[derive(Args, Debug)]
pub struct BootArgs {
    /// Instance name (default: "default").
    pub name: Option<String>,
    /// Guest architecture: x86_64 or aarch64.
    #[arg(long, value_name = "ARCH")]
    pub arch: Option<String>,
    /// Path to the QNX disk or IFS image (default: `qemu.image` in config).
    #[arg(long, value_name = "PATH")]
    pub image: Option<PathBuf>,
    /// RAM in MiB (default: 512, minimum: 256).
    #[arg(long, value_name = "MB")]
    pub memory: Option<u32>,
    /// aarch64 UEFI firmware (EDK2) for `-bios`.
    #[arg(long, value_name = "PATH")]
    pub bios: Option<PathBuf>,
    /// Run detached in the background (serial log file, own process group).
    #[arg(long)]
    pub detach: bool,
    /// Print the QEMU command line that would be launched, without booting.
    #[arg(long = "dry-run")]
    pub dry_run: bool,
    /// Seconds to wait for SSH readiness (default: qemu.default_timeout_s, else 60).
    #[arg(long, value_name = "SECS")]
    pub timeout: Option<u64>,
    /// Extra QEMU flag, appended verbatim (repeatable).
    #[arg(long = "qemu-flag", value_name = "FLAG")]
    pub qemu_flag: Vec<String>,
    /// Disable hardware acceleration (force TCG).
    #[arg(long = "no-kvm")]
    pub no_kvm: bool,
}

/// Runs a `qemu` subcommand and returns the exit code.
pub async fn run(action: Option<&QemuAction>, ctx: &Context) -> Result<i32> {
    match action {
        None => {
            // Parent help (spec 8.0): `foundry qemu` alone lists the
            // subcommands and exits 0.
            let mut cmd = crate::Cli::command();
            let help = match cmd.find_subcommand_mut("qemu") {
                Some(sub) => sub.render_long_help().to_string(),
                None => cmd.render_long_help().to_string(),
            };
            println!("{help}");
            println!(
                "\nExamples:\n  \
                 foundry qemu boot --image qnx.img\n  \
                 foundry qemu boot arm --arch aarch64 --detach\n  \
                 foundry qemu status"
            );
            Ok(0)
        }
        Some(QemuAction::Boot(args)) => run_boot(args, ctx).await,
        Some(QemuAction::Deploy(args)) => run_deploy(args, ctx).await,
        Some(QemuAction::Test(args)) => run_test_command(args, ctx).await,
        Some(QemuAction::Shell(args)) => run_shell(args, ctx).await,
        Some(QemuAction::Status(args)) => run_status(args, ctx).await,
        Some(QemuAction::Stop(args)) => run_stop(args, ctx).await,
    }
}

/// One-line stop summary (spec 8.9 step 5; text-only house style).
fn print_stopped(name: &str, outcome: &StopOutcome) {
    println!(
        "Stopped instance '{name}' ({}, {:.2}s)",
        outcome.method.label(),
        outcome.duration.as_secs_f64()
    );
    println!(
        "Was: {} for {}",
        outcome.was_status.as_str(),
        humanize_ago(outcome.uptime_secs)
    );
}

async fn run_stop(args: &StopArgs, ctx: &Context) -> Result<i32> {
    if args.all && args.name.is_some() {
        eprintln!("foundry: --all cannot be combined with an instance name");
        return Ok(2);
    }
    let opts = StopOptions {
        force: args.force,
        timeout: std::time::Duration::from_secs(args.timeout.unwrap_or(15)),
    };
    let store = InstanceStore::new(InstanceStore::default_dir());
    let manager = std::sync::Arc::new(QemuManager::new(
        ctx.config.clone(),
        store,
        std::sync::Arc::new(SystemBackend),
        std::sync::Arc::new(TcpHealthProbe::default()),
        WaitPolicy::default(),
    ));
    if args.all {
        let results = manager.stop_all(&opts).await;
        let mut failed = false;
        for (name, result) in &results {
            match result {
                Ok(outcome) => {
                    if !ctx.quiet {
                        if outcome.method == StopMethod::AlreadyStopped {
                            println!("Instance '{name}' is already stopped");
                        } else {
                            print_stopped(name, outcome);
                        }
                    }
                }
                Err(err) => {
                    failed = true;
                    eprintln!("foundry: failed to stop '{name}': {err:#}");
                }
            }
        }
        if results.is_empty() && !ctx.quiet {
            println!("No running instances to stop.");
        }
        return Ok(if failed { 1 } else { 0 });
    }
    let name = args.name.clone().unwrap_or_else(|| "default".to_string());
    match manager.stop(&name, &opts).await {
        Ok(outcome) => {
            if !ctx.quiet {
                if outcome.method == StopMethod::AlreadyStopped {
                    println!("Instance '{name}' is already stopped");
                } else {
                    print_stopped(&name, &outcome);
                }
            }
            Ok(0)
        }
        Err(err) => {
            eprintln!("foundry: {err:#}");
            Ok(exit_code_for(&err))
        }
    }
}

/// Builds the SSH executor for a guest operation (spec 8.5–8.7): user
/// resolves flag > `qemu.default_user` > `ssh.user` (with a `"root"`
/// floor), `--key` overrides, and ConnectTimeout is pinned to the spec's
/// 5 seconds.
fn guest_executor(
    ctx: &Context,
    port: u16,
    user: Option<String>,
    key: Option<PathBuf>,
) -> Result<SshExecutor> {
    let mut config = ctx.config.clone();
    config.ssh.user = user
        .or_else(|| config.qemu.default_user.clone())
        .unwrap_or_else(|| config.ssh.user.clone());
    if config.ssh.user.is_empty() {
        config.ssh.user = "root".to_string();
    }
    if let Some(key) = key {
        config.ssh.key = Some(key);
    }
    config.ssh.connect_timeout_secs = 5;
    SshExecutor::new(&config, port, Arc::new(SystemRunner))
}

/// PID liveness against the real host (guest pre-checks, spec 8.5).
fn pid_alive(pid: u32) -> bool {
    SystemBackend.is_running(pid)
}

/// Lints one buildfile, returning (errors, warnings) in the scaffold
/// gate's line format. Mirrors `lint_generated_buildfiles` for a single
/// file (spec 8.11 / 7.4).
fn lint_one_buildfile(path: &Path) -> (Vec<String>, Vec<String>) {
    use foundry_analyze::abt::LintSeverity;
    use foundry_analyze::capabilities::CapabilitiesDb;
    use foundry_analyze::engine::run_rules;
    use foundry_analyze::parser::parse_buildfile;
    use foundry_analyze::rules::{RuleContext, ServicesProfile};
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    match parse_buildfile(path) {
        Err(e) => errors.push(format!("{}: {e}", path.display())),
        Ok(outcome) => {
            for e in &outcome.errors {
                errors.push(format!(
                    "{}:{}: parse error — expected {}, found {}",
                    e.file, e.physical_line, e.expected, e.found
                ));
            }
            let db = CapabilitiesDb::builtin();
            let mut rule_ctx =
                RuleContext::new(ServicesProfile::Standard, path.display().to_string());
            rule_ctx.qnx_target = std::env::var_os("QNX_TARGET")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from);
            for f in run_rules(&outcome.root, &db, &rule_ctx) {
                let line = format!(
                    "{}:{} {} {}: {}",
                    f.file,
                    f.physical_line,
                    f.severity.as_str(),
                    f.rule_id,
                    f.description
                );
                match f.severity {
                    LintSeverity::Error => errors.push(line),
                    LintSeverity::Warning => warnings.push(line),
                    LintSeverity::Info => {}
                }
            }
        }
    }
    (errors, warnings)
}

/// Boot manifest gate (spec 8.11, contract from 7.4): when
/// `.foundry-build-manifest` sits beside the boot image and names a
/// buildfile, lint that buildfile first. ERROR findings block the boot;
/// WARNINGs are printed as notes. An absent manifest (the common case —
/// no build step writes one yet) is a silent no-op, as are unreadable
/// manifests or missing buildfiles (noted on stderr, boot proceeds).
/// Returns true when boot may proceed.
fn manifest_gate(image: &Path) -> bool {
    let dir = image
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let manifest = dir.join(".foundry-build-manifest");
    if !manifest.is_file() {
        return true;
    }
    let text = match std::fs::read_to_string(&manifest) {
        Ok(t) => t,
        Err(err) => {
            eprintln!(
                "warning: could not read {} ({err}); skipping buildfile lint",
                manifest.display()
            );
            return true;
        }
    };
    let named = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("buildfile").and_then(|b| b.as_str()).map(str::to_string));
    let Some(named) = named else {
        eprintln!(
            "warning: {} names no buildfile; skipping buildfile lint",
            manifest.display()
        );
        return true;
    };
    let buildfile = {
        let p = PathBuf::from(&named);
        if p.is_absolute() {
            p
        } else {
            dir.join(p)
        }
    };
    if !buildfile.is_file() {
        eprintln!(
            "warning: manifest buildfile {} not found; skipping buildfile lint",
            buildfile.display()
        );
        return true;
    }
    let (errors, warnings) = lint_one_buildfile(&buildfile);
    for w in &warnings {
        eprintln!("warning: {w}");
    }
    if !errors.is_empty() {
        for e in &errors {
            eprintln!("error: {e}");
        }
        eprintln!(
            "foundry: refusing to boot: {} buildfile error(s) in {} (fix with `foundry analyze buildfile {}`)",
            errors.len(),
            buildfile.display(),
            buildfile.display()
        );
        return false;
    }
    true
}

/// Boot failure kind for the spec 8.12 diagnosis block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BootFailureKind {
    /// QEMU exited before SSH became reachable.
    ExitedEarly,
    /// SSH never answered within the boot timeout.
    TimedOut,
}

fn boot_failure_kind(message: &str) -> Option<BootFailureKind> {
    if message.contains("exited early") {
        Some(BootFailureKind::ExitedEarly)
    } else if message.contains("did not become ready") {
        Some(BootFailureKind::TimedOut)
    } else {
        None
    }
}

/// Diagnosis lines for a failed boot (spec 8.12): likely causes, the
/// serial-log tail when a log file exists, and next commands. Text-only
/// house style (the spec's emoji/bullets are flattened). `foundry doctor`
/// has no `--check` flag, so the pointer is to the plain command.
fn boot_diagnosis_lines(
    kind: BootFailureKind,
    name: &str,
    image: Option<&Path>,
    serial_tail: Option<&str>,
) -> Vec<String> {
    let mut lines = Vec::new();
    lines.push(String::new());
    lines.push(format!("Boot failed  instance '{name}'"));
    match kind {
        BootFailureKind::ExitedEarly => {
            lines.push("   QEMU exited before SSH became reachable.".to_string());
            lines.push("   Likely causes:".to_string());
            lines.push(format!(
                "   - Image file not found or invalid format (check: file {})",
                image
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "<image>".to_string())
            ));
            lines.push("   - Machine type incompatible with image architecture".to_string());
            lines.push("   - Insufficient memory (try --memory 1024)".to_string());
        }
        BootFailureKind::TimedOut => {
            lines.push("   SSH not ready within the boot timeout.".to_string());
            lines.push("   Possible causes:".to_string());
            lines.push(
                "   - QNX image did not configure SSH (check if sshd is in +script)"
                    .to_string(),
            );
            lines.push(
                "   - Network not configured in the image (check for io-sock in +script)"
                    .to_string(),
            );
            lines.push("   - Boot is slow — try --timeout 120".to_string());
        }
    }
    if let Some(tail) = serial_tail {
        lines.push("   Serial console log (last 20 lines):".to_string());
        for line in tail_lines(tail, 20) {
            lines.push(format!("   {line}"));
        }
    }
    match kind {
        BootFailureKind::ExitedEarly => {
            lines.push("   Troubleshoot: foundry doctor".to_string());
        }
        BootFailureKind::TimedOut => {
            lines.push("   The QEMU process may still be running. To stop it:".to_string());
            lines.push(format!("     foundry qemu stop {name}"));
            lines.push("   To view the full serial log:".to_string());
            lines.push(format!("     foundry qemu status {name} --logs"));
        }
    }
    lines
}

fn print_boot_diagnosis(
    name: &str,
    err: &anyhow::Error,
    image: Option<&Path>,
    store_dir: &Path,
) {
    let Some(kind) = boot_failure_kind(&format!("{err:#}")) else {
        return;
    };
    let log_path = store_dir.join(format!("{name}-serial.log"));
    let serial = std::fs::read_to_string(&log_path).ok();
    for line in boot_diagnosis_lines(kind, name, image, serial.as_deref()) {
        eprintln!("{line}");
    }
}

async fn run_boot(args: &BootArgs, ctx: &Context) -> Result<i32> {
    let name = args.name.clone().unwrap_or_else(|| "default".to_string());

    let arch = match &args.arch {
        Some(raw) => match raw.parse() {
            Ok(arch) => Some(arch),
            Err(err) => {
                eprintln!("foundry: {err}");
                return Ok(2);
            }
        },
        None => None,
    };
    let memory_mb = args
        .memory
        .or(ctx.config.qemu.default_memory_mb)
        .unwrap_or(512);
    if memory_mb < 256 {
        eprintln!("foundry: --memory must be at least 256 MiB (got {memory_mb})");
        return Ok(2);
    }
    let timeout_secs = args
        .timeout
        .or(ctx.config.qemu.default_timeout_s)
        .unwrap_or(60);
    if timeout_secs == 0 {
        eprintln!("foundry: --timeout must be at least 1 second");
        return Ok(2);
    }

    let store = InstanceStore::new(InstanceStore::default_dir());
    let manager = QemuManager::new(
        ctx.config.clone(),
        store,
        Arc::new(SystemBackend),
        Arc::new(TcpHealthProbe::default()),
        WaitPolicy::default(),
    );
    // Config extra flags first, then --qemu-flag values (spec 8.13).
    let mut extra_flags = ctx.config.qemu.extra_flags.clone();
    extra_flags.extend(args.qemu_flag.iter().cloned());
    let opts = BootOptions {
        arch,
        image: args.image.clone(),
        memory_mb,
        bios: args.bios.clone(),
        detach: args.detach,
        timeout: Duration::from_secs(timeout_secs),
        no_accel: args.no_kvm,
        extra_flags,
    };
    if args.dry_run {
        return match manager.dry_run(&name, &opts).await {
            Ok((line, warnings)) => {
                for warning in &warnings {
                    eprintln!("warning: {warning}");
                }
                println!("{line}");
                Ok(0)
            }
            Err(err) => {
                eprintln!("foundry: {err:#}");
                let preflight = err
                    .downcast_ref::<foundry_core::qemu::PreflightError>()
                    .is_some();
                Ok(if preflight { 2 } else { 1 })
            }
        };
    }
    // §8.11 manifest gate: lint the buildfile that produced this image
    // (when a `.foundry-build-manifest` beside it says so) before boot.
    let boot_image = args.image.clone().or_else(|| ctx.config.qemu.image.clone());
    if let Some(image) = &boot_image {
        if !manifest_gate(image) {
            return Ok(2);
        }
    }
    match manager.boot(&name, &opts).await {
        Ok(outcome) => {
            for warning in &outcome.warnings {
                eprintln!("warning: {warning}");
            }
            let state = &outcome.state;
            if ctx.json {
                println!("{}", serde_json::to_string_pretty(state)?);
            } else if !ctx.quiet {
                println!("Instance '{}' is READY", state.name);
                println!(
                    "  ssh:   {}",
                    state.ssh_hint(&ctx.config.ssh.user)
                );
                println!(
                    "  arch:  {} (accel: {})",
                    state.arch,
                    outcome.accel.as_str()
                );
                match state.qmp_port {
                    Some(port) => println!("  qmp:   127.0.0.1:{port}"),
                    None => println!("  qmp:   unavailable (stop will use signals)"),
                }
                println!("  image: {}", state.image_path.display());
                println!("  ram:   {} MiB", state.memory_mb);
                println!(
                    "Next: foundry qemu status {name} | foundry qemu stop {name} | foundry qemu shell {name}"
                );
            }
            Ok(0)
        }
        Err(err) => {
            eprintln!("foundry: {err:#}");
            // §8.12: boot-failure diagnosis (early-exit / timeout variants).
            print_boot_diagnosis(
                &name,
                &err,
                boot_image.as_deref(),
                manager.store().dir(),
            );
            // Preflight failures (spec 8.4 step 1) exit 2; runtime failures
            // after the STARTING write exit 1.
            let preflight = err
                .downcast_ref::<foundry_core::qemu::PreflightError>()
                .is_some();
            Ok(if preflight { 2 } else { 1 })
        }
    }
}

/// Human-readable byte size (`1.2 MB`) for deploy output.
fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

fn exit_code_for(err: &anyhow::Error) -> i32 {
    if err
        .downcast_ref::<foundry_core::qemu::PreflightError>()
        .is_some()
    {
        2
    } else {
        1
    }
}

/// Splits the `[NAME] <BINARY>` positional pair shared by deploy/test
/// (clap cannot express optional-before-required positionals).
fn split_name_and_binary(positionals: &[String]) -> Option<(String, PathBuf)> {
    match positionals {
        [binary] => Some(("default".to_string(), PathBuf::from(binary))),
        [name, binary] => Some((name.clone(), PathBuf::from(binary))),
        _ => None,
    }
}

async fn run_deploy(args: &DeployArgs, ctx: &Context) -> Result<i32> {
    let Some((name, binary_path)) = split_name_and_binary(&args.positionals) else {
        eprintln!("foundry: usage: foundry qemu deploy [NAME] <BINARY>");
        return Ok(2);
    };
    let store = InstanceStore::new(InstanceStore::default_dir());
    let state = match guest::require_running_instance(&store, &name, pid_alive) {
        Ok(state) => state,
        Err(err) => {
            eprintln!("foundry: {err:#}");
            return Ok(exit_code_for(&err));
        }
    };
    let executor = guest_executor(ctx, state.ssh_port, args.user.clone(), args.key.clone())?;
    let opts = DeployOptions {
        source: binary_path.clone(),
        dest: args.dest.clone(),
        recursive: args.recursive,
        strip: args.strip,
        ..DeployOptions::default()
    };
    match guest::deploy(&executor, &store, &name, &opts).await {
        Ok(report) => {
            for warning in &report.warnings {
                eprintln!("warning: {warning}");
            }
            if ctx.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else if !ctx.quiet {
                let shown = binary_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| binary_path.display().to_string());
                println!(
                    "Deployed  {} → {}  (instance: {}, port {})",
                    shown, report.dest, name, report.port
                );
                println!(
                    "  Size:     {} ({} bytes)",
                    human_size(report.size_bytes),
                    report.size_bytes
                );
                println!("  Duration: {:.2}s", report.duration_ms as f64 / 1000.0);
                println!(
                    "  Guest:    {}@127.0.0.1:{}",
                    report.user, report.port
                );
                println!(
                    "Note: host key checking is disabled for this localhost QEMU connection only (StrictHostKeyChecking=no)."
                );
            }
            Ok(0)
        }
        Err(err) => {
            eprintln!("foundry: {err:#}");
            Ok(exit_code_for(&err))
        }
    }
}

async fn run_test_command(args: &TestArgs, ctx: &Context) -> Result<i32> {
    let Some((name, binary_path)) = split_name_and_binary(&args.positionals) else {
        eprintln!("foundry: usage: foundry qemu test [NAME] <BINARY>");
        return Ok(2);
    };
    let json = match args.format.as_deref() {
        None => ctx.json,
        Some("json") => true,
        Some("terminal") => false,
        Some(other) => {
            eprintln!("foundry: unknown --format '{other}' (expected json or terminal)");
            return Ok(2);
        }
    };
    let capture = json || args.capture_output;
    let mut env_pairs: Vec<(String, String)> = Vec::new();
    for entry in &args.env {
        match entry.split_once('=') {
            Some((k, v)) => env_pairs.push((k.to_string(), v.to_string())),
            None => {
                eprintln!("foundry: --env expects KEY=VALUE (got '{entry}')");
                return Ok(2);
            }
        }
    }

    let store = InstanceStore::new(InstanceStore::default_dir());
    let state = match guest::require_running_instance(&store, &name, pid_alive) {
        Ok(state) => state,
        Err(err) => {
            eprintln!("foundry: {err:#}");
            return Ok(exit_code_for(&err));
        }
    };
    let executor = guest_executor(ctx, state.ssh_port, args.user.clone(), args.key.clone())?;
    let dest = args
        .dest
        .clone()
        .unwrap_or_else(|| guest::default_dest(&binary_path));
    let opts = TestOptions {
        source: binary_path.clone(),
        dest: Some(dest.clone()),
        args: args.args.clone(),
        env: env_pairs,
        timeout_secs: args.timeout.unwrap_or(30),
        pass_on_exit: args.pass_on_exit.clone(),
        no_deploy: args.no_deploy,
        ..TestOptions::default()
    };

    let shown = binary_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| binary_path.display().to_string());
    if !capture && !ctx.quiet {
        println!(
            "Testing  {}  on instance {} ({}@127.0.0.1:{})",
            shown,
            name,
            executor.user(),
            state.ssh_port
        );
        if !args.no_deploy {
            println!("Deploying...  {dest}");
        }
        if args.args.is_empty() {
            println!("Executing:    {dest}");
        } else {
            println!("Executing:    {} {}", dest, args.args.join(" "));
        }
    }

    let mut sink_fn = |stderr: bool, line: &str| {
        if stderr {
            eprintln!("[stderr] {line}");
        } else {
            println!("[stdout] {line}");
        }
    };
    let sink: Option<foundry_core::proc::TaggedLineSink<'_>> = if capture {
        None
    } else {
        Some(&mut sink_fn)
    };

    match guest::run_test(&executor, &store, &name, &opts, sink).await {
        Ok(report) => {
            let code = match report.verdict {
                TestVerdict::Pass => 0,
                TestVerdict::Fail | TestVerdict::Timeout => 1,
                TestVerdict::DeployError => 2,
                TestVerdict::ConnectError => 3,
            };
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else if !ctx.quiet {
                println!(
                    "{}  exit code {}  ({:.2}s)",
                    report.verdict.as_str(),
                    report
                        .exit_code
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "none".to_string()),
                    report.duration_ms as f64 / 1000.0
                );
            }
            Ok(code)
        }
        Err(err) => {
            eprintln!("foundry: {err:#}");
            Ok(exit_code_for(&err))
        }
    }
}

/// Last `n` lines of `text`.
fn tail_lines(text: &str, n: usize) -> Vec<&str> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(n);
    lines[start..].to_vec()
}

fn parse_iso_ts(s: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&chrono::Utc))
}

fn fmt_ts(s: &str) -> String {
    parse_iso_ts(s)
        .map(|d| d.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_else(|| "—".to_string())
}

fn ago_secs(s: &str) -> Option<u64> {
    parse_iso_ts(s).map(|d| (chrono::Utc::now() - d).num_seconds().max(0) as u64)
}

fn humanize_ago(secs: u64) -> String {
    fn unit(n: u64, one: &str, many: &str) -> String {
        if n == 1 {
            format!("1 {one} ago")
        } else {
            format!("{n} {many} ago")
        }
    }
    if secs < 60 {
        unit(secs, "second", "seconds")
    } else if secs < 3600 {
        unit(secs / 60, "minute", "minutes")
    } else if secs < 86_400 {
        unit(secs / 3600, "hour", "hours")
    } else {
        unit(secs / 86400, "day", "days")
    }
}

fn humanize_short(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86400)
    }
}

fn ago_from(s: &str) -> String {
    ago_secs(s)
        .map(humanize_ago)
        .unwrap_or_else(|| "—".to_string())
}

fn age_short(s: &str) -> String {
    ago_secs(s)
        .map(humanize_short)
        .unwrap_or_else(|| "—".to_string())
}

/// Single-instance terminal layout (spec 8.8 step 4).
fn render_status_single(entry: &InstanceStatusEntry, user: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!("Instance:     {}\n", entry.name));
    out.push_str(&format!("Status:       {}\n", entry.display_status()));
    match &entry.state {
        None => {
            out.push_str("Note:         state file is corrupt; remove it and retry\n");
        }
        Some(s) => {
            out.push_str(&format!("Architecture: {}\n", s.arch));
            out.push_str(&format!("Image:        {}\n", s.image_path.display()));
            out.push_str(&format!("Memory:       {} MiB\n", s.memory_mb));
            out.push_str(&format!("SSH:          {}\n", s.ssh_hint(user)));
            match s.qmp_port {
                Some(p) => out.push_str(&format!("QMP:          127.0.0.1:{p}\n")),
                None => out.push_str("QMP:          unavailable\n"),
            }
            match s.pid {
                Some(p) => out.push_str(&format!("PID:          {p}\n")),
                None => out.push_str("PID:          —\n"),
            }
            out.push_str(&format!(
                "KVM:          {}\n",
                if s.kvm_enabled { "Enabled" } else { "Disabled" }
            ));
            if let Some(q) = &entry.qmp_status {
                out.push_str(&format!("QEMU state:   {q}\n"));
            }
            out.push_str(&format!(
                "Boot time:    {} ({})\n",
                fmt_ts(&s.boot_time_utc),
                ago_from(&s.boot_time_utc)
            ));
            out.push_str(&format!(
                "Last active:  {} ({})\n",
                fmt_ts(&s.last_active_utc),
                ago_from(&s.last_active_utc)
            ));
        }
    }
    out
}

/// All-instances terminal table (spec 8.8 step 5).
fn render_status_table(entries: &[InstanceStatusEntry]) -> String {
    if entries.is_empty() {
        return "No instances recorded. Start one with `foundry qemu boot`.\n".to_string();
    }
    let headers = ["NAME", "STATUS", "ARCH", "SSH PORT", "PID", "AGE"];
    let mut rows: Vec<[String; 6]> = Vec::new();
    for e in entries {
        let (arch, ssh, pid, age) = match &e.state {
            Some(s) => {
                let live = matches!(
                    s.status,
                    InstanceStatus::Starting | InstanceStatus::Ready | InstanceStatus::Stopping
                );
                (
                    s.arch.to_string(),
                    if live {
                        s.ssh_port.to_string()
                    } else {
                        "—".to_string()
                    },
                    if live {
                        s.pid.map(|p| p.to_string()).unwrap_or_else(|| "—".to_string())
                    } else {
                        "—".to_string()
                    },
                    age_short(&s.boot_time_utc),
                )
            }
            None => ("—".into(), "—".into(), "—".into(), "—".into()),
        };
        rows.push([
            e.name.clone(),
            e.short_status().to_string(),
            arch,
            ssh,
            pid,
            age,
        ]);
    }
    let mut widths: Vec<usize> = headers.iter().map(|h| h.len()).collect();
    for row in &rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }
    let fmt_row = |cells: &[String; 6]| -> String {
        cells
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{:<width$}", c, width = widths[i]))
            .collect::<Vec<_>>()
            .join("  ")
            .trim_end()
            .to_string()
    };
    let mut out = String::new();
    out.push_str(&fmt_row(&headers.map(str::to_string)));
    out.push('\n');
    for row in &rows {
        out.push_str(&fmt_row(row));
        out.push('\n');
    }
    out
}

/// One NDJSON record for `--json` / `--format json` (dashboard contract,
/// spec 8.8 step 6).
fn status_json_line(entry: &InstanceStatusEntry) -> String {
    let mut map = serde_json::Map::new();
    map.insert("name".into(), serde_json::json!(entry.name));
    map.insert("status".into(), serde_json::json!(entry.short_status()));
    match &entry.state {
        Some(s) => {
            map.insert("arch".into(), serde_json::json!(s.arch));
            map.insert("ssh_port".into(), serde_json::json!(s.ssh_port));
            map.insert("pid".into(), serde_json::json!(s.pid));
            map.insert("qmp_port".into(), serde_json::json!(s.qmp_port));
            map.insert("boot_time_utc".into(), serde_json::json!(s.boot_time_utc));
            map.insert(
                "last_active_utc".into(),
                serde_json::json!(s.last_active_utc),
            );
            map.insert("memory_mb".into(), serde_json::json!(s.memory_mb));
            map.insert(
                "image_path".into(),
                serde_json::json!(s.image_path.to_string_lossy()),
            );
            map.insert("kvm_enabled".into(), serde_json::json!(s.kvm_enabled));
        }
        None => {
            for field in [
                "arch",
                "ssh_port",
                "pid",
                "qmp_port",
                "boot_time_utc",
                "last_active_utc",
                "memory_mb",
                "image_path",
                "kvm_enabled",
            ] {
                map.insert(field.into(), serde_json::Value::Null);
            }
        }
    }
    map.insert("alive".into(), serde_json::json!(entry.alive));
    map.insert(
        "ssh_verified".into(),
        serde_json::json!(entry.ssh_verified),
    );
    map.insert("qmp_status".into(), serde_json::json!(entry.qmp_status));
    map.insert("corrupt".into(), serde_json::json!(entry.corrupt));
    serde_json::Value::Object(map).to_string()
}

async fn run_status(args: &StatusArgs, ctx: &Context) -> Result<i32> {
    if args.logs && args.name.is_none() {
        eprintln!("foundry: --logs requires a single instance name");
        return Ok(2);
    }
    let json = match args.format.as_deref() {
        Some("json") => true,
        Some("terminal") => false,
        Some(other) => {
            eprintln!("foundry: unknown --format '{other}' (expected terminal or json)");
            return Ok(2);
        }
        None => ctx.json,
    };
    let store = InstanceStore::new(InstanceStore::default_dir());
    let manager = QemuManager::new(
        ctx.config.clone(),
        store,
        std::sync::Arc::new(SystemBackend),
        std::sync::Arc::new(TcpHealthProbe::default()),
        WaitPolicy::default(),
    );
    let entries = match manager.status_report(args.name.as_deref()).await {
        Ok(e) => e,
        Err(err) => {
            eprintln!("foundry: {err:#}");
            return Ok(exit_code_for(&err));
        }
    };
    if json {
        for entry in &entries {
            println!("{}", status_json_line(entry));
        }
        return Ok(0);
    }
    if !ctx.quiet {
        if args.name.is_some() {
            if let Some(entry) = entries.first() {
                print!("{}", render_status_single(entry, &ctx.config.ssh.user));
                if args.logs {
                    let log_path = manager
                        .store()
                        .dir()
                        .join(format!("{}-serial.log", entry.name));
                    match std::fs::read_to_string(&log_path) {
                        Ok(text) => {
                            println!("\nSerial console (last 50 lines):");
                            for line in tail_lines(&text, 50) {
                                println!("{line}");
                            }
                        }
                        Err(_) => {
                            println!(
                                "\n(no serial log recorded for '{}')",
                                entry.name
                            );
                        }
                    }
                }
            }
        } else {
            print!("{}", render_status_table(&entries));
        }
    }
    Ok(0)
}

async fn run_shell(args: &ShellArgs, ctx: &Context) -> Result<i32> {
    let name = args.name.clone().unwrap_or_else(|| "default".to_string());
    let store = InstanceStore::new(InstanceStore::default_dir());
    let state = match guest::require_running_instance(&store, &name, pid_alive) {
        Ok(state) => state,
        Err(err) => {
            eprintln!("foundry: {err:#}");
            return Ok(exit_code_for(&err));
        }
    };
    let executor = guest_executor(ctx, state.ssh_port, args.user.clone(), args.key.clone())?;
    let spec = match &args.command {
        Some(cmd) => executor.ssh_command(cmd),
        None => executor.shell_command(),
    };
    if let Some(mut current) = store.load(&name)? {
        current.touch();
        store.save(&current)?;
    }
    run_interactive(&spec, args.command.is_none())
}

/// Hands the terminal to `ssh` (spec 8.7): on Unix the interactive form
/// `exec`s, replacing this process entirely; otherwise the child inherits
/// stdio and its exit code is forwarded.
fn run_interactive(
    spec: &foundry_core::proc::CommandSpec,
    interactive: bool,
) -> Result<i32> {
    #[cfg(not(unix))]
    let _ = interactive; // Windows always spawns and waits (spec 8.7)
    #[cfg(unix)]
    if interactive {
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new(&spec.program);
        cmd.args(&spec.args);
        for (key, value) in &spec.env {
            cmd.env(key, value);
        }
        if let Some(cwd) = &spec.cwd {
            cmd.current_dir(cwd);
        }
        let err = cmd.exec();
        anyhow::bail!(
            "could not exec {}: {err}",
            spec.program.display()
        );
    }
    let mut cmd = std::process::Command::new(&spec.program);
    cmd.args(&spec.args)
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit());
    for (key, value) in &spec.env {
        cmd.env(key, value);
    }
    if let Some(cwd) = &spec.cwd {
        cmd.current_dir(cwd);
    }
    let status = cmd
        .status()
        .with_context(|| format!("could not start {}", spec.program.display()))?;
    Ok(status.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ctx() -> Context {
        Context {
            config: foundry_core::config::Config::default(),
            json: false,
            quiet: false,
            color: false,
            arch_raw: None,
        }
    }

    #[test]
    fn qemu_tree_declares_boot_with_spec_flags() {
        let cmd = crate::Cli::command();
        let qemu = cmd.find_subcommand("qemu").expect("qemu subcommand exists");
        for sub in ["boot", "deploy", "test", "shell", "status", "stop"] {
            assert!(
                qemu.find_subcommand(sub).is_some(),
                "qemu is missing the {sub} subcommand"
            );
        }
        let boot = qemu.find_subcommand("boot").unwrap();
        let names: Vec<&str> = boot.get_arguments().map(|a| a.get_id().as_str()).collect();
        for expected in [
            "name",
            "arch",
            "image",
            "memory",
            "bios",
            "detach",
            "dry_run",
            "timeout",
            "qemu_flag",
            "no_kvm",
        ] {
            assert!(names.contains(&expected), "boot is missing {expected}: {names:?}");
        }
    }

    #[tokio::test]
    async fn stop_usage_errors_exit_2() {
        let ctx = test_ctx();
        // Name together with --all is a usage error.
        let action = QemuAction::Stop(StopArgs {
            name: Some("default".to_string()),
            force: false,
            timeout: None,
            all: true,
        });
        assert_eq!(run(Some(&action), &ctx).await.unwrap(), 2);
        // Unknown instance is a preflight error.
        let action = QemuAction::Stop(StopArgs {
            name: Some("definitely-not-there-xyz".to_string()),
            force: false,
            timeout: None,
            all: false,
        });
        assert_eq!(run(Some(&action), &ctx).await.unwrap(), 2);
    }

    #[tokio::test]
    async fn shell_without_instance_exits_2() {
        let ctx = test_ctx();
        let action = QemuAction::Shell(ShellArgs {
            name: Some("definitely-not-there-xyz".to_string()),
            user: None,
            key: None,
            command: None,
        });
        assert_eq!(run(Some(&action), &ctx).await.unwrap(), 2);
    }

    #[test]
    fn guest_executor_applies_spec_ssh_options() {
        let ctx = test_ctx();
        let executor = guest_executor(&ctx, 10022, None, None).unwrap();
        let spec = executor.shell_command();
        assert_eq!(spec.program.to_string_lossy(), "ssh");
        let joined = spec.args.join(" ");
        assert!(joined.contains("StrictHostKeyChecking=no"), "{joined}");
        assert!(joined.contains("LogLevel=ERROR"), "{joined}");
        assert!(joined.contains("ConnectTimeout=5"), "{joined}");
        assert_eq!(spec.args.last().unwrap(), "root@127.0.0.1");
        // --user override wins over config.
        let executor = guest_executor(&ctx, 10022, Some("qnx".to_string()), None).unwrap();
        assert_eq!(executor.user(), "qnx");
    }

    #[test]
    fn name_and_binary_split_rules() {
        let one = split_name_and_binary(&["bin".to_string()]).unwrap();
        assert_eq!(one.0, "default");
        assert_eq!(one.1, PathBuf::from("bin"));
        let two = split_name_and_binary(&["vm".to_string(), "bin".to_string()]).unwrap();
        assert_eq!(two.0, "vm");
        assert!(split_name_and_binary(&[]).is_none());
        assert!(split_name_and_binary(&["a".into(), "b".into(), "c".into()]).is_none());
    }

    #[tokio::test]
    async fn no_subcommand_prints_help_and_exits_zero() {
        let ctx = test_ctx();
        assert_eq!(run(None, &ctx).await.unwrap(), 0);
    }

    fn sample_entry() -> InstanceStatusEntry {
        let mut state = foundry_core::qemu::InstanceState {
            name: "demo".to_string(),
            status: InstanceStatus::Ready,
            pid: None,
            ssh_port: 10022,
            qmp_port: Some(10222),
            arch: foundry_core::config::Arch::X86_64,
            image_path: std::path::PathBuf::from("demo.ifs"),
            boot_time_utc: String::new(),
            last_active_utc: String::new(),
            kvm_enabled: false,
            memory_mb: 512,
            extra_flags: Vec::new(),
            foundry_version: "0.1.0".to_string(),
        };
        state.pid = Some(4242);
        state.boot_time_utc = "2026-12-16T10:00:00Z".to_string();
        InstanceStatusEntry {
            name: "demo".to_string(),
            state: Some(state),
            corrupt: false,
            alive: true,
            ssh_verified: Some(true),
            qmp_status: Some("running".to_string()),
        }
    }

    #[test]
    fn status_json_line_has_dashboard_contract_fields() {
        let line = status_json_line(&sample_entry());
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        for field in [
            "name",
            "status",
            "arch",
            "ssh_port",
            "pid",
            "boot_time_utc",
            "last_active_utc",
            "qmp_port",
            "memory_mb",
            "image_path",
            "alive",
            "ssh_verified",
            "qmp_status",
            "corrupt",
        ] {
            assert!(value.get(field).is_some(), "missing field {field}: {line}");
        }
        assert_eq!(value["status"], "READY");
        assert_eq!(value["qmp_status"], "running");
        let single = render_status_single(&sample_entry(), "root");
        assert!(single.contains("READY (verified)"), "{single}");
        assert!(single.contains("SSH:"), "{single}");
        let table = render_status_table(&[sample_entry()]);
        assert!(table.contains("demo"), "{table}");
        assert!(table.contains("READY"), "{table}");
    }

    #[test]
    fn corrupt_entry_renders_unknown_everywhere() {
        let entry = InstanceStatusEntry {
            name: "broken".to_string(),
            state: None,
            corrupt: true,
            alive: false,
            ssh_verified: None,
            qmp_status: None,
        };
        let single = render_status_single(&entry, "root");
        assert!(single.contains("UNKNOWN"), "{single}");
        let line = status_json_line(&entry);
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["status"], "UNKNOWN");
        assert!(value["ssh_port"].is_null());
    }

    #[test]
    fn tail_50_of_100_lines() {
        let text: String = (0..100).map(|i| format!("line{i}\n")).collect();
        let tail = tail_lines(&text, 50);
        assert_eq!(tail.len(), 50);
        assert_eq!(tail[0], "line50");
        assert_eq!(tail[49], "line99");
        assert_eq!(humanize_ago(1), "1 second ago");
        assert_eq!(humanize_ago(42 * 60), "42 minutes ago");
        assert_eq!(humanize_short(45), "45s");
        assert_eq!(humanize_short(3 * 3600), "3h");
    }

    #[test]
    fn manifest_gate_absent_manifest_proceeds() {
        let tmp = tempfile::tempdir().unwrap();
        let image = tmp.path().join("demo.qcow2");
        assert!(manifest_gate(&image));
    }

    #[test]
    fn manifest_gate_blocks_on_error_buildfile() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("img.buildfile"), "[+script]\nslogger &\n").unwrap();
        std::fs::write(
            tmp.path().join(".foundry-build-manifest"),
            "{\"buildfile\": \"img.buildfile\"}",
        )
        .unwrap();
        assert!(!manifest_gate(&tmp.path().join("demo.qcow2")));
    }

    #[test]
    fn manifest_gate_proceeds_on_warning_only_buildfile() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("img.buildfile"),
            "[image]\n\
             ${QNX_TARGET}/usr/bin/slogger2 [perms=0755 abilities=slog2_write]\n\
             ${QNX_TARGET}/usr/bin/random [perms=0755]\n\
             ${QNX_TARGET}/bin/ksh [perms=0750]\n\
             [+script]\n\
             slogger2 -b 1k\n\
             random\n\
             ksh\n",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join(".foundry-build-manifest"),
            "{\"buildfile\": \"img.buildfile\"}",
        )
        .unwrap();
        assert!(manifest_gate(&tmp.path().join("demo.qcow2")));
        let (errors, warnings) = lint_one_buildfile(&tmp.path().join("img.buildfile"));
        assert!(errors.is_empty(), "{errors:?}");
        assert!(warnings.iter().any(|w| w.contains("BF-SVC-003")), "{warnings:?}");
    }

    #[test]
    fn boot_diagnosis_early_exit_variant() {
        assert_eq!(
            boot_failure_kind("QEMU exited early (pid 42) before SSH became reachable"),
            Some(BootFailureKind::ExitedEarly)
        );
        assert_eq!(boot_failure_kind("Image not found: 'x'"), None);
        let serial: String = (0..25).map(|i| format!("boot line {i}\n")).collect();
        let lines = boot_diagnosis_lines(
            BootFailureKind::ExitedEarly,
            "default",
            Some(Path::new("demo.qcow2")),
            Some(&serial),
        );
        let joined = lines.join("\n");
        assert!(joined.contains("Boot failed  instance 'default'"), "{joined}");
        assert!(joined.contains("Likely causes:"), "{joined}");
        assert!(joined.contains("file demo.qcow2"), "{joined}");
        assert!(joined.contains("--memory 1024"), "{joined}");
        // Last 20 of 25 lines: line 5 .. line 24.
        assert!(joined.contains("boot line 5"), "{joined}");
        assert!(joined.contains("boot line 24"), "{joined}");
        assert!(!joined.contains("boot line 4\n"), "{joined}");
        assert!(joined.contains("Troubleshoot: foundry doctor"), "{joined}");
    }

    #[test]
    fn boot_diagnosis_timeout_variant() {
        assert_eq!(
            boot_failure_kind("instance 'vm' did not become ready within 60s"),
            Some(BootFailureKind::TimedOut)
        );
        let lines = boot_diagnosis_lines(BootFailureKind::TimedOut, "vm", None, None);
        let joined = lines.join("\n");
        assert!(joined.contains("Possible causes:"), "{joined}");
        assert!(joined.contains("sshd is in +script"), "{joined}");
        assert!(joined.contains("io-sock in +script"), "{joined}");
        assert!(joined.contains("--timeout 120"), "{joined}");
        assert!(joined.contains("foundry qemu stop vm"), "{joined}");
        assert!(joined.contains("foundry qemu status vm --logs"), "{joined}");
        assert!(!joined.contains("Serial console log"), "{joined}");
    }
}
