//! `foundry migrate <path>` — Phase 6 basic surface (§6.0 subset).
//!
//! Scans a source tree for QNX 7.x → 8.0 migration patterns (§6.1–§6.5) and
//! renders a terminal report and/or JSON. §6.6 confidence modifiers, §6.7/§6.10
//! full renderers, §6.8 CI mode (findings-based gating) and §6.9 watch mode
//! are deferred to a follow-up plan.
//!
//! Exit codes (this phase): 0 = scan ran, 2 = bad arguments/valiation,
//! 3 = unreadable scan root. Findings do not affect the exit code yet —
//! findings-based 0/1/2 gating is §6.8 deferred work.

use std::collections::HashSet;
use std::io::Write;
use std::path::Path;

use anyhow::Result;
use clap::Args;

use foundry_migrate::output::{render_json, render_terminal};
use foundry_migrate::patterns::all_patterns;
use foundry_migrate::scan::{scan, ScanOptions};
use foundry_migrate::types::{Category, Severity};

use crate::commands::Context;

#[derive(Debug, Args)]
pub struct MigrateArgs {
    /// Source root to scan for migration patterns.
    pub path: String,

    /// Output format: `terminal` and/or `json` (repeatable; default: terminal,
    /// or json when the global `--json` flag is set).
    #[arg(long)]
    pub format: Vec<String>,

    /// Write report to a file instead of stdout (with both formats: JSON to
    /// the file, terminal report to stdout).
    #[arg(long)]
    pub output: Option<String>,

    /// Minimum severity to report: `breaking`, `warning`, `info`, or `all`
    /// (default: `all`).
    #[arg(long)]
    pub severity: Option<String>,

    /// Restrict to a category (repeatable): network, interrupt, qnet,
    /// utilities, libc, procnto, logging, audio, drivers, misc.
    #[arg(long)]
    pub category: Vec<String>,
}

fn out(s: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(s.as_bytes());
    let _ = stdout.write_all(b"\n");
}

pub fn run(args: &MigrateArgs, ctx: &Context) -> Result<i32> {
    // --- validate formats ---------------------------------------------------
    let mut want_terminal = false;
    let mut want_json = false;
    for f in &args.format {
        match f.to_ascii_lowercase().as_str() {
            "terminal" => want_terminal = true,
            "json" => want_json = true,
            other => {
                eprintln!("migrate: unknown --format '{other}' (expected 'terminal' or 'json')");
                return Ok(2);
            }
        }
    }
    if args.format.is_empty() {
        if ctx.json {
            want_json = true;
        } else {
            want_terminal = true;
        }
    }

    // --- validate severity --------------------------------------------------
    let min_severity = match args.severity.as_deref() {
        None | Some("all") => Severity::Info,
        Some("breaking") => Severity::Breaking,
        Some("warning") => Severity::Warning,
        Some("info") => Severity::Info,
        Some(other) => {
            eprintln!("migrate: unknown --severity '{other}' (expected breaking|warning|info|all)");
            return Ok(2);
        }
    };

    // --- validate categories ------------------------------------------------
    let mut categories: HashSet<Category> = HashSet::new();
    for c in &args.category {
        match Category::from_cli_name(c) {
            Some(cat) => {
                categories.insert(cat);
            }
            None => {
                eprintln!(
                    "migrate: unknown --category '{c}' (expected one of: {})",
                    Category::ALL
                        .iter()
                        .map(|cat| cat.cli_name())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                return Ok(2);
            }
        }
    }
    let category_filter = if categories.is_empty() {
        None
    } else {
        Some(categories)
    };

    // --- scan ---------------------------------------------------------------
    let root = Path::new(&args.path);
    let options = ScanOptions {
        categories: category_filter,
        include_comments: false,
    };
    let report = match scan(root, &options) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("migrate: scan failed: {e}");
            return Ok(3);
        }
    };
    let patterns = all_patterns();

    // --- render + route -----------------------------------------------------
    let terminal_text = if want_terminal {
        Some(render_terminal(&report, &patterns, min_severity))
    } else {
        None
    };
    let json_text = if want_json {
        Some(render_json(&report, &patterns, min_severity))
    } else {
        None
    };

    match (want_terminal, want_json) {
        (true, true) => {
            out(&terminal_text.expect("dual render"));
            let json_path = match &args.output {
                Some(p) => p.clone(),
                None => "migration-report.json".to_string(),
            };
            if let Err(e) = std::fs::write(&json_path, json_text.unwrap_or_default()) {
                eprintln!("migrate: writing JSON report failed: {e}");
                return Ok(3);
            }
            eprintln!("migrate: JSON report written to {json_path}");
        }
        (true, false) => {
            let text = terminal_text.expect("terminal render");
            match &args.output {
                Some(p) => {
                    if let Err(e) = std::fs::write(p, text) {
                        eprintln!("migrate: writing report failed: {e}");
                        return Ok(3);
                    }
                }
                None => out(&text),
            }
        }
        (false, true) => {
            let text = json_text.expect("json render");
            match &args.output {
                Some(p) => {
                    if let Err(e) = std::fs::write(p, text) {
                        eprintln!("migrate: writing report failed: {e}");
                        return Ok(3);
                    }
                }
                None => out(&text),
            }
        }
        (false, false) => unreachable!("defaults ensure at least one format"),
    }

    Ok(0)
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    /// The `migrate` subcommand must be wired with its Phase 6 arguments
    /// (path positional, --format/--output/--severity/--category flags) and
    /// no longer dispatched to the not-implemented stub.
    #[test]
    fn migrate_command_is_wired_not_stubbed() {
        let cmd = crate::Cli::command();
        let sub = cmd
            .find_subcommand("migrate")
            .expect("migrate subcommand exists");
        let ids: Vec<&str> = sub.get_arguments().map(|a| a.get_id().as_str()).collect();
        for expected in ["path", "format", "output", "severity", "category"] {
            assert!(
                ids.contains(&expected),
                "migrate must expose '{expected}' argument; got {ids:?}"
            );
        }
    }
}
