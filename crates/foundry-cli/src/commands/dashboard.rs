//! `foundry dashboard` command (Phase 10, spec 10.0).
//!
//! Thin CLI shell: validates flags, resolves state paths, and
//! hands off to `foundry_dashboard::run_dashboard`. All TUI
//! logic lives in the dashboard crate.

use std::path::PathBuf;

use anyhow::Result;
use clap::Args;
use foundry_core::qemu::foundry_state_dir;
use foundry_dashboard::{DashboardOptions, ThemeChoice};

use super::Context;

/// `foundry dashboard` flags (spec 10.0).
#[derive(Args, Debug)]
pub struct DashboardArgs {
    /// Minimum ms between re-renders (100–5000, default 500).
    #[arg(long, value_name = "MS")]
    pub refresh_ms: Option<u64>,
    /// Focus the QEMU Instances panel on this instance name.
    #[arg(long, value_name = "NAME")]
    pub instance: Option<String>,
    /// Focus the Port Job panel on this job id.
    #[arg(long, value_name = "ID")]
    pub port_job: Option<String>,
    /// Disable the automatic 30s doctor refresh.
    #[arg(long)]
    pub no_doctor: bool,
    /// Color theme: `dark` (default), `light`, or `mono`.
    #[arg(long, value_name = "THEME")]
    pub theme: Option<String>,
    /// Write dashboard activity log (JSON lines) to this path.
    #[arg(long, value_name = "PATH")]
    pub log: Option<PathBuf>,
    /// Test only: panic after startup to verify terminal restore.
    #[arg(long, hide = true)]
    pub test_panic: bool,
    /// Overlay frame-time statistics (rolling last-1000 draw
    /// timings) in the action bar.
    #[arg(long)]
    pub perf: bool,
}

pub async fn run(args: &DashboardArgs, ctx: &Context) -> Result<i32> {
    let refresh_ms = args.refresh_ms.unwrap_or(500);
    if !(100..=5000).contains(&refresh_ms) {
        eprintln!("foundry: --refresh-ms must be between 100 and 5000 (got {refresh_ms})");
        return Ok(2);
    }
    let theme = match args.theme.as_deref() {
        None | Some("dark") => ThemeChoice::Dark,
        Some("light") => ThemeChoice::Light,
        Some("mono") => ThemeChoice::Mono,
        Some(other) => {
            eprintln!("foundry: unknown theme '{other}' (expected dark, light, or mono)");
            return Ok(2);
        }
    };
    let opts = DashboardOptions {
        refresh_ms,
        focus_instance: args.instance.clone(),
        focus_port_job: args.port_job.clone(),
        doctor_enabled: !args.no_doctor,
        theme,
        log_path: args.log.clone(),
        test_panic: args.test_panic,
        perf: args.perf,
        foundry_exe: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("foundry")),
        state_dir: foundry_state_dir(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        default_image: ctx.config.qemu.image.clone(),
        default_arch: ctx
            .arch_raw
            .clone()
            .filter(|a| a == "x86_64" || a == "aarch64")
            .unwrap_or_else(|| "x86_64".to_string()),
    };
    let _ = ctx;
    match foundry_dashboard::run_dashboard(opts).await {
        Ok(code) => Ok(code),
        Err(err) => {
            eprintln!("foundry: {err:#}");
            Ok(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn test_ctx() -> Context {
        Context {
            config: foundry_core::config::Config::default(),
            json: false,
            quiet: false,
            color: false,
            arch_raw: None,
        }
    }

    fn base_args() -> DashboardArgs {
        DashboardArgs {
            refresh_ms: None,
            instance: None,
            port_job: None,
            no_doctor: false,
            theme: None,
            log: None,
            test_panic: false,
            perf: false,
        }
    }

    #[test]
    fn arg_tree_declares_spec_flags() {
        let cmd = crate::Cli::command();
        let dash = cmd
            .find_subcommand("dashboard")
            .expect("dashboard subcommand exists");
        let names: Vec<&str> = dash.get_arguments().map(|a| a.get_id().as_str()).collect();
        for expected in [
            "refresh_ms",
            "instance",
            "port_job",
            "no_doctor",
            "theme",
            "log",
        ] {
            assert!(names.contains(&expected), "dashboard missing {expected}: {names:?}");
        }
    }

    #[tokio::test]
    async fn refresh_ms_and_theme_validation_exit_2() {
        let ctx = test_ctx();
        for bad in [0u64, 99, 5001, 60_000] {
            let args = DashboardArgs {
                refresh_ms: Some(bad),
                ..base_args()
            };
            assert_eq!(run(&args, &ctx).await.unwrap(), 2, "refresh_ms {bad}");
        }
        let args = DashboardArgs {
            theme: Some("solarized".to_string()),
            ..base_args()
        };
        assert_eq!(run(&args, &ctx).await.unwrap(), 2);
    }
}
