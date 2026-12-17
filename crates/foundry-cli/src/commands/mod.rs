//! Subcommand dispatch.

pub mod analyze;
pub mod config;
pub mod dashboard;
pub mod doctor;
pub mod migrate;
pub mod port;
pub mod qemu;
pub mod scaffold;
pub mod trace;

use anyhow::{bail, Result};
use foundry_core::config::Config;

use crate::Commands;

/// Everything a command needs from the environment.
pub struct Context {
    /// Fully resolved configuration.
    pub config: Config,
    /// True when JSON output was requested.
    pub json: bool,
    /// True when only errors should be printed.
    pub quiet: bool,
    /// True when colour should be used.
    pub color: bool,
    /// Raw `--arch` text, kept for scaffold (which also accepts `both`).
    pub arch_raw: Option<String>,
}

/// Runs a command and returns its exit code.
pub async fn run(command: &Commands, ctx: &Context) -> Result<i32> {
    match command {
        Commands::Config { action } => config::run(action, ctx).map(|()| 0),
        Commands::Doctor(args) => doctor::run(args, ctx).await,
        Commands::Scaffold(args) => scaffold::run(args, ctx),
        Commands::Port(args) => port::run(args, ctx).await,
        Commands::Migrate(args) => migrate::run(args, ctx),
        Commands::Analyze { action } => analyze::run(action.as_ref(), ctx),
        Commands::Qemu { action } => qemu::run(action.as_deref(), ctx).await,
        Commands::Trace { action } => trace::run(action.as_deref(), ctx).await,
        Commands::Dashboard(args) => dashboard::run(args, ctx).await,
    }
}

fn stub(name: &str, phase: &str) -> Result<i32> {
    bail!("foundry {name} is not implemented yet; it is built in {phase}. See docs/plan/master_plan.md");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stubs_report_not_implemented() {
        // `analyze buildfile` is built (Phase 7.1); the remaining
        // stub under analyze is `logs` (Phase 7.2).
        let err = stub("analyze logs", "Phase 7.2").unwrap_err();
        assert!(err.to_string().contains("not implemented yet"));
        assert!(err.to_string().contains("Phase 7.2"));
    }

    #[test]
    fn port_command_is_wired_not_stubbed() {
        // `port` has real args now (Phase 5 Stage 1); guard against
        // it silently falling back to the stub dispatch.
        use clap::CommandFactory;
        let cmd = crate::Cli::command();
        let port = cmd.find_subcommand("port").expect("port subcommand exists");
        let names: Vec<&str> = port.get_arguments().map(|a| a.get_id().as_str()).collect();
        for expected in [
            "url",
            "fix_strategy",
            "max_iterations",
            "no_qemu",
            "smoke_test",
            "yes",
            "full_clone",
        ] {
            assert!(
                names.contains(&expected),
                "port is missing --{expected}: {names:?}"
            );
        }
    }
}
