//! Subcommand dispatch for Phase 0.
//!
//! Every command is a stub in Phase 0. Each stub says which phase
//! builds it. Stubs exit with a clear error, never a silent success.

use anyhow::{bail, Result};

use super::Commands;

pub fn run(command: &Commands, _json: bool) -> Result<()> {
    match command {
        Commands::Doctor => stub("doctor", "Phase 2"),
        Commands::Scaffold => stub("scaffold", "Phase 3"),
        Commands::Port => stub("port", "Phase 5"),
        Commands::Migrate => stub("migrate", "Phase 6"),
        Commands::Analyze => stub("analyze", "Phase 7"),
        Commands::Qemu => stub("qemu", "Phase 8"),
        Commands::Trace => stub("trace", "Phase 9"),
        Commands::Dashboard => stub("dashboard", "Phase 10"),
    }
}

fn stub(name: &str, phase: &str) -> Result<()> {
    bail!("foundry {name} is not implemented yet; it is built in {phase}. See docs/plan/master_plan.md");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stubs_report_not_implemented() {
        let err = stub("doctor", "Phase 2").unwrap_err();
        assert!(err.to_string().contains("not implemented yet"));
    }
}
