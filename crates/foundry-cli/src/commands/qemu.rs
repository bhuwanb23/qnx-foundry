//! `foundry qemu` subcommands (Phase 8).
//!
//! Phase 8.0-8.4 implements `boot` for real; deploy/test/shell/status/stop
//! are declared with their final argument shape and return an explicit
//! "built in Phase 8.x" error until their sub-phases land.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use clap::{Args, CommandFactory, Subcommand};
use foundry_core::qemu::{
    BootOptions, InstanceStore, QemuManager, SystemBackend, TcpHealthProbe, WaitPolicy,
};

use super::Context;

/// `foundry qemu` subcommands (spec 8.0).
#[derive(Subcommand, Debug)]
pub enum QemuAction {
    /// Boot a QNX instance in QEMU (Phase 8.4).
    Boot(BootArgs),
    /// Deploy artifacts to a running instance (Phase 8.5).
    Deploy(NamedArgs),
    /// Run the guest smoke-test suite (Phase 8.6).
    Test(NamedArgs),
    /// Open an interactive shell in the guest (Phase 8.7).
    Shell(NamedArgs),
    /// Show instance state (Phase 8.8).
    Status(NamedArgs),
    /// Stop a running instance (Phase 8.9).
    Stop(NamedArgs),
}

/// Arguments shared by every subcommand that acts on one instance.
#[derive(Args, Debug)]
pub struct NamedArgs {
    /// Instance name (default: "default").
    pub name: Option<String>,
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
    /// Seconds to wait for SSH readiness (default: 60).
    #[arg(long, value_name = "SECS", default_value_t = 60)]
    pub timeout: u64,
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
        Some(QemuAction::Deploy(_)) => stub("deploy", "Phase 8.5"),
        Some(QemuAction::Test(_)) => stub("test", "Phase 8.6"),
        Some(QemuAction::Shell(_)) => stub("shell", "Phase 8.7"),
        Some(QemuAction::Status(_)) => stub("status", "Phase 8.8"),
        Some(QemuAction::Stop(_)) => stub("stop", "Phase 8.9"),
    }
}

fn stub(name: &str, phase: &str) -> Result<i32> {
    eprintln!(
        "foundry qemu {name} is not implemented yet; it is built in {phase}. See docs/plan/phase_8.md"
    );
    Ok(2)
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
    let memory_mb = args.memory.unwrap_or(512);
    if memory_mb < 256 {
        eprintln!("foundry: --memory must be at least 256 MiB (got {memory_mb})");
        return Ok(2);
    }
    if args.timeout == 0 {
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
    let opts = BootOptions {
        arch,
        image: args.image.clone(),
        memory_mb,
        bios: args.bios.clone(),
        detach: args.detach,
        timeout: Duration::from_secs(args.timeout),
        no_accel: args.no_kvm,
        extra_flags: args.qemu_flag.clone(),
    };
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
            // Preflight failures (spec 8.4 step 1) exit 2; runtime failures
            // after the STARTING write exit 1.
            let preflight = err
                .downcast_ref::<foundry_core::qemu::PreflightError>()
                .is_some();
            Ok(if preflight { 2 } else { 1 })
        }
    }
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
            "timeout",
            "qemu_flag",
            "no_kvm",
        ] {
            assert!(names.contains(&expected), "boot is missing {expected}: {names:?}");
        }
    }

    #[tokio::test]
    async fn unbuilt_subcommands_report_their_phase() {
        let ctx = test_ctx();
        for (action, phase) in [
            (QemuAction::Deploy(NamedArgs { name: None }), "8.5"),
            (QemuAction::Test(NamedArgs { name: None }), "8.6"),
            (QemuAction::Shell(NamedArgs { name: None }), "8.7"),
            (QemuAction::Status(NamedArgs { name: None }), "8.8"),
            (QemuAction::Stop(NamedArgs { name: None }), "8.9"),
        ] {
            let code = run(Some(&action), &ctx).await.unwrap();
            assert_eq!(code, 2, "{phase} stub must exit 2");
        }
    }

    #[tokio::test]
    async fn no_subcommand_prints_help_and_exits_zero() {
        let ctx = test_ctx();
        assert_eq!(run(None, &ctx).await.unwrap(), 0);
    }
}
