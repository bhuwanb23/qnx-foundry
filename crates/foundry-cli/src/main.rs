//! QNX Foundry command line entry point.
//!
//! Phase 1 wires the shared core services and adds `foundry config`.
//! Feature commands (doctor, port, qemu, ...) are still stubs that name
//! the phase which builds them, so a stub can never look like a feature.

use std::io::IsTerminal;
use std::path::PathBuf;

use anyhow::Result;
use clap::{ArgAction, Parser, Subcommand};
use foundry_core::config::{Config, Level, OutputFormat, Overrides};

mod commands;

/// The Missing Developer Platform for QNX 8.0.
#[derive(Parser, Debug)]
#[command(name = "foundry", version, about)]
struct Cli {
    /// Print machine-readable JSON (sets output format to json).
    #[arg(long, global = true)]
    json: bool,

    /// Print errors only.
    #[arg(long, global = true)]
    quiet: bool,

    /// Config file to use instead of the default location.
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Increase log verbosity: -v info, -vv debug, -vvv trace.
    #[arg(short, long, global = true, action = ArgAction::Count)]
    verbose: u8,

    /// Target architecture: x86_64 or aarch64.
    #[arg(long, global = true, value_name = "ARCH")]
    arch: Option<String>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Read, write, and check the configuration (Phase 1).
    Config {
        #[command(subcommand)]
        action: commands::config::ConfigAction,
    },
    /// Check host, SDP, QNX compiler, and QEMU setup (Phase 2).
    Doctor(commands::doctor::DoctorArgs),
    /// Generate a new QNX project from a template (Phase 3).
    Scaffold(Box<commands::scaffold::ScaffoldArgs>),
    /// Port a Linux C/C++ project to QNX 8.0 (Phase 5, star feature;
    /// all 12 stages implemented: clone → detect → build → auto-fix
    /// loop → QEMU deployment → smoke tests → report/PR/patches —
    /// see docs/plan/phase_5.md).
    Port(Box<commands::port::PortArgs>),
    /// Scan a QNX 7.x codebase for 8.0 migration issues (§6.1–§6.5).
    Migrate(Box<commands::migrate::MigrateArgs>),
    /// Lint QNX buildfiles and analyze slog2 logs (Phase 7).
    Analyze {
        #[command(subcommand)]
        action: Option<commands::analyze::AnalyzeAction>,
    },
    /// Boot, deploy to, and stop QNX QEMU instances (Phase 8).
    Qemu {
        #[command(subcommand)]
        action: Option<Box<commands::qemu::QemuAction>>,
    },
    /// Capture and summarize a QNX tracelogger trace (Phase 9).
    Trace {
        #[command(subcommand)]
        action: Option<Box<commands::trace::TraceAction>>,
    },
    /// Live terminal dashboard (Phase 10).
    Dashboard(Box<commands::dashboard::DashboardArgs>),
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    let mut overrides = Overrides {
        config_path: cli.config.clone(),
        ..Overrides::default()
    };
    if let Some(raw) = &cli.arch {
        // Scaffold accepts `both`; every other command uses one arch.
        // Keep the raw text for scaffold and skip the config override
        // for `both` instead of exiting before the command can run.
        let raw_lower = raw.trim().to_ascii_lowercase();
        if raw_lower == "both" && !matches!(&cli.command, Commands::Scaffold(_)) {
            eprintln!("foundry: unknown architecture 'both'; use x86_64 or aarch64");
            std::process::exit(2);
        }
        if raw_lower != "both" {
            match raw.parse() {
                Ok(arch) => overrides.arch = Some(arch),
                Err(err) => {
                    eprintln!("foundry: {err}");
                    std::process::exit(2);
                }
            }
        }
    }
    if cli.json {
        overrides.format = Some(OutputFormat::Json);
    } else if cli.quiet {
        overrides.format = Some(OutputFormat::Quiet);
    }

    let config = match Config::load_with(&overrides) {
        Ok(config) => config,
        Err(err) => {
            eprintln!("foundry: {err:#}");
            std::process::exit(2);
        }
    };

    let level = if cli.quiet {
        Level::Error
    } else {
        config.output.log_level.more_verbose(cli.verbose)
    };
    foundry_core::logging::init(level, cli.json)?;

    let color = config.output.color.enabled(
        std::env::var_os("NO_COLOR").is_some(),
        std::io::stdout().is_terminal(),
    );

    let json = config.output.format == OutputFormat::Json;
    let ctx = commands::Context {
        config,
        json,
        quiet: cli.quiet,
        color,
        arch_raw: cli.arch.clone(),
    };

    let code = commands::run(&cli.command, &ctx).await?;
    if code != 0 {
        std::process::exit(code);
    }
    Ok(())
}
