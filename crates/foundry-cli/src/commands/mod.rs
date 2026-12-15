//! Subcommand dispatch.

pub mod config;
pub mod doctor;
pub mod scaffold;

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
        Commands::Port => stub("port", "Phase 5"),
        Commands::Migrate => stub("migrate", "Phase 6"),
        Commands::Analyze => stub("analyze", "Phase 7"),
        Commands::Qemu => stub("qemu", "Phase 8"),
        Commands::Trace => stub("trace", "Phase 9"),
        Commands::Dashboard => stub("dashboard", "Phase 10"),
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
        let err = stub("port", "Phase 5").unwrap_err();
        assert!(err.to_string().contains("not implemented yet"));
        assert!(err.to_string().contains("Phase 5"));
    }
}
