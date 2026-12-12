//! QNX Foundry command line entry point.
//!
//! Phase 0 skeleton: command list only. Each subcommand stub prints
//! a "not implemented yet" notice and exits with code 2, so nobody
//! mistakes a stub for a working feature. Feature logic lands in
//! Phases 2-10. See `docs/plan/master_plan.md`.

use anyhow::Result;
use clap::{Parser, Subcommand};

mod commands;

/// The Missing Developer Platform for QNX 8.0.
#[derive(Parser, Debug)]
#[command(name = "foundry", version, about)]
struct Cli {
    /// Print machine-readable JSON output (where supported).
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Check host, SDP, QNX compiler, and QEMU setup (Phase 2).
    Doctor,
    /// Generate a new QNX project from a template (Phase 3).
    Scaffold,
    /// Port a Linux C/C++ project to QNX 8.0 (Phase 5, star feature).
    Port,
    /// Scan a QNX 7.x codebase for 8.0 migration issues (Phase 6).
    Migrate,
    /// Lint QNX buildfiles and analyze slog2 logs (Phase 7).
    Analyze,
    /// Boot, deploy to, and stop QNX QEMU instances (Phase 8).
    Qemu,
    /// Capture and summarize a QNX tracelogger trace (Phase 9).
    Trace,
    /// Live terminal dashboard (Phase 10).
    Dashboard,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    commands::run(&cli.command, cli.json)
}
