//! `foundry config` — init, show, validate.
//!
//! This is the debugging surface for the four-layer config: users can see
//! exactly what was resolved and which layer won.

use anyhow::{bail, Result};
use clap::Subcommand;
use foundry_core::config::{template, IssueSeverity};

use super::Context;

#[derive(Subcommand, Debug)]
pub enum ConfigAction {
    /// Write a commented config file with all defaults shown.
    Init {
        /// Overwrite an existing file.
        #[arg(long)]
        force: bool,
    },
    /// Print the fully resolved configuration.
    Show,
    /// Check paths and value ranges; exit 1 on errors.
    Validate,
}

pub fn run(action: &ConfigAction, ctx: &Context) -> Result<()> {
    match action {
        ConfigAction::Init { force } => init(*force, ctx),
        ConfigAction::Show => show(ctx),
        ConfigAction::Validate => validate(ctx),
    }
}

fn config_path(ctx: &Context) -> Result<std::path::PathBuf> {
    ctx.config
        .source
        .file
        .clone()
        .ok_or_else(|| anyhow::anyhow!("could not determine the config file path"))
}

fn init(force: bool, ctx: &Context) -> Result<()> {
    let path = config_path(ctx)?;
    template::reject_directory(&path)?;

    let written = template::write_template(&path, force)?;
    if ctx.json {
        println!(
            "{}",
            serde_json::json!({
                "config_path": path.display().to_string(),
                "written": written,
            })
        );
        return Ok(());
    }

    if written {
        println!("wrote {}", path.display());
        println!("edit it, or override values with FOUNDRY_* environment variables");
    } else if !ctx.quiet {
        println!(
            "{} already exists; use --force to overwrite",
            path.display()
        );
    }
    Ok(())
}

fn show(ctx: &Context) -> Result<()> {
    if ctx.json {
        println!("{}", serde_json::to_string_pretty(&ctx.config)?);
        return Ok(());
    }
    println!("{}", ctx.config.to_toml()?);

    if !ctx.quiet {
        match &ctx.config.source.file {
            Some(path) if ctx.config.source.file_loaded => {
                eprintln!("# loaded from {}", path.display());
            }
            Some(path) => {
                eprintln!("# no config file at {} (defaults in use)", path.display());
            }
            None => {}
        }
        if !ctx.config.source.env_overrides.is_empty() {
            eprintln!(
                "# environment overrides: {}",
                ctx.config.source.env_overrides.join(", ")
            );
        }
        if !ctx.config.source.cli_overrides.is_empty() {
            eprintln!(
                "# command line overrides: {}",
                ctx.config.source.cli_overrides.join(", ")
            );
        }
    }
    Ok(())
}

fn validate(ctx: &Context) -> Result<()> {
    let report = ctx.config.validate();

    if ctx.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else if report.is_ok() && report.issues.is_empty() {
        println!("config is valid");
    } else {
        for issue in &report.issues {
            let (level, code) = match issue.severity {
                IssueSeverity::Error => ("error", "\x1b[1;31m"),
                IssueSeverity::Warning => ("warning", "\x1b[33m"),
            };
            let label = if ctx.color {
                format!("{code}{level}\x1b[0m")
            } else {
                level.to_string()
            };
            println!("{label}: {}: {}", issue.setting, issue.problem);
            println!("       fix: {}", issue.fix);
        }
        if report.is_ok() {
            println!("config is usable ({} warning(s))", report.issues.len());
        } else {
            bail!(
                "{} config error(s); see the fixes above",
                report.error_count()
            );
        }
    }

    if !report.is_ok() {
        std::process::exit(1);
    }
    Ok(())
}
