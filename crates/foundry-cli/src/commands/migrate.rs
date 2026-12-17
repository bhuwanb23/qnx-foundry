//! `foundry migrate <path>` — QNX 7.x → 8.0 migration scanner (§6.0).
//!
//! Scans a source tree for migration patterns (§6.1–§6.6), renders
//! the §6.7 five-section report in terminal/markdown/html/json,
//! supports CI mode (§6.8: findings-gated exit codes + GitHub
//! Actions annotations when `CI` is set) and polling watch mode
//! (§6.9).
//!
//! Exit codes: 0 = scan ran (or, with `--ci`, CLEAN /
//! REVIEW_RECOMMENDED), 1 = `--ci` warnings-only, 2 = bad
//! arguments or (`--ci`) BREAKING findings present, 3 = scanner
//! error (unreadable root, report write failure). Without `--ci`,
//! findings never gate the exit code — interactive/demo use stays
//! exit-0 on a successful scan (deliberate split, see audit).

use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use clap::Args;
use indicatif::{ProgressBar, ProgressStyle};

use foundry_migrate::output::{
    github_annotations, render_checklist, render_html, render_json, render_markdown,
    render_terminal, summary_counts, RenderOptions,
};
use foundry_migrate::patterns::all_patterns;
use foundry_migrate::scan::{scan, ScanOptions};
use foundry_migrate::types::{Category, Severity};

use crate::commands::Context;

#[derive(Debug, Args)]
pub struct MigrateArgs {
    /// Source root to scan for migration patterns.
    pub path: String,

    /// Output format (repeatable): `terminal`, `markdown`, `html`,
    /// `json`. Default: terminal (json when global `--json` set).
    #[arg(long)]
    pub format: Vec<String>,

    /// Write the (single) file-format report to this path instead
    /// of stdout / `migration-report.*`.
    #[arg(long)]
    pub output: Option<String>,

    /// Minimum severity to report: `breaking`, `warning`, `info`,
    /// or `all` (default: `all`).
    #[arg(long)]
    pub severity: Option<String>,

    /// Restrict to a category (repeatable): network, interrupt,
    /// qnet, utilities, libc, procnto, logging, audio, drivers,
    /// misc.
    #[arg(long)]
    pub category: Vec<String>,

    /// CI mode (§6.8): exit 0/1/2 by findings (clean / warnings
    /// only / breaking present); 3 on scanner error.
    #[arg(long)]
    pub ci: bool,

    /// Include expanded fix hints (before/after examples) per
    /// finding.
    #[arg(long)]
    pub fix_hints: bool,

    /// Show comment-region matches (VERY_LOW confidence).
    #[arg(long)]
    pub include_comments: bool,

    /// Render only the migration checklist (§6.7 Section 5).
    #[arg(long)]
    pub checklist: bool,

    /// Watch mode (§6.9): poll for changes, re-scan incrementally,
    /// show session progress and per-cycle deltas. Runs until
    /// Ctrl-C. Ignores --format/--output/--ci.
    #[arg(long)]
    pub watch: bool,

    /// Follow symbolic links while walking the scan tree
    /// (spec 16.4.5). Off by default: circular link structures
    /// are skipped instead of looping. With this flag, circular
    /// structures may still confuse the walker — use it only
    /// when targets live outside the scan root.
    #[arg(long)]
    pub follow_links: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Fmt {
    Terminal,
    Json,
    Markdown,
    Html,
}

impl Fmt {
    fn default_filename(self) -> &'static str {
        match self {
            Fmt::Json => "migration-report.json",
            Fmt::Markdown => "migration-report.md",
            Fmt::Html => "migration-report.html",
            Fmt::Terminal => "migration-report.txt",
        }
    }
    fn label(self) -> &'static str {
        match self {
            Fmt::Terminal => "terminal",
            Fmt::Json => "JSON",
            Fmt::Markdown => "Markdown",
            Fmt::Html => "HTML",
        }
    }
}

fn out(s: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(s.as_bytes());
    let _ = stdout.write_all(b"\n");
}

fn write_file(path: &str, text: &str, what: &str) -> Result<(), i32> {
    std::fs::write(path, text).map_err(|e| {
        eprintln!("migrate: writing {what} report failed: {e}");
        3
    })
}

pub fn run(args: &MigrateArgs, ctx: &Context) -> Result<i32> {
    // --- validate formats ---------------------------------------------------
    let mut formats: Vec<Fmt> = Vec::new();
    for f in &args.format {
        let fmt = match f.to_ascii_lowercase().as_str() {
            "terminal" => Fmt::Terminal,
            "json" => Fmt::Json,
            "markdown" => Fmt::Markdown,
            "html" => Fmt::Html,
            other => {
                eprintln!(
                    "migrate: unknown --format '{other}' (expected terminal, markdown, html, or json)"
                );
                return Ok(2);
            }
        };
        if !formats.contains(&fmt) {
            formats.push(fmt);
        }
    }
    if formats.is_empty() {
        formats.push(if ctx.json { Fmt::Json } else { Fmt::Terminal });
    }
    let file_formats: Vec<Fmt> = formats
        .iter()
        .copied()
        .filter(|f| *f != Fmt::Terminal)
        .collect();
    if args.output.is_some() && file_formats.len() > 1 {
        eprintln!(
            "migrate: --output accepts a single file format, but {} file formats were requested",
            file_formats.len()
        );
        return Ok(2);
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

    let root = Path::new(&args.path);
    if args.follow_links {
        eprintln!(
            "migrate: warning: following symlinks (--follow-links); circular link structures may confuse the walker"
        );
    }

    // --- watch mode (§6.9) ---------------------------------------------------
    if args.watch {
        let options = ScanOptions {
            categories: category_filter,
            include_comments: args.include_comments,
            follow_links: args.follow_links,
            ..ScanOptions::default()
        };
        let in_place = ctx.color;
        let first = std::cell::Cell::new(true);
        let result = foundry_migrate::watch::run_watch(
            root,
            &options,
            min_severity,
            Duration::from_millis(500),
            None,
            &|event| {
                let text = foundry_migrate::watch::format_event(event, first.get(), in_place);
                first.set(false);
                print!("{text}");
                let _ = std::io::stdout().flush();
            },
        );
        return match result {
            Ok(()) => Ok(0),
            Err(e) => {
                eprintln!("migrate: watch failed: {e}");
                Ok(3)
            }
        };
    }

    // --- scan (with optional §6.10 progress bar) ----------------------------
    let want_terminal = formats.contains(&Fmt::Terminal);
    let show_bar = want_terminal && !ctx.quiet;
    let bar = show_bar.then(|| {
        let bar = ProgressBar::new(0);
        if let Ok(style) =
            ProgressStyle::with_template("{msg} {bar:40.cyan/blue} {pos}/{len} files")
        {
            bar.set_style(style);
        }
        bar.set_message("Scanning");
        bar
    });
    let mut options = ScanOptions {
        categories: category_filter,
        include_comments: args.include_comments,
        follow_links: args.follow_links,
        ..ScanOptions::default()
    };
    if let Some(bar) = &bar {
        let bar = bar.clone();
        options.on_file_scanned = Some(Arc::new(move |done, total| {
            bar.set_length(total as u64);
            bar.set_position(done as u64);
        }));
    }
    let report = match scan(root, &options) {
        Ok(r) => r,
        Err(e) => {
            if let Some(bar) = &bar {
                bar.finish_and_clear();
            }
            eprintln!("migrate: scan failed: {e}");
            return Ok(3);
        }
    };
    if let Some(bar) = &bar {
        bar.finish_and_clear();
    }
    let patterns = all_patterns();

    // --- GitHub Actions annotations (§6.8, CI env gate) ---------------------
    if std::env::var_os("CI").is_some_and(|v| !v.is_empty()) {
        for line in github_annotations(&report, &patterns, min_severity, args.include_comments) {
            eprintln!("{line}");
        }
    }

    // --- render + route -----------------------------------------------------
    let render_opts = RenderOptions {
        color: ctx.color,
        fix_hints: args.fix_hints,
        include_comments: args.include_comments,
    };

    if args.checklist {
        let text = render_checklist(&report, min_severity, args.include_comments);
        match &args.output {
            Some(p) => {
                if let Err(code) = write_file(p, &text, "checklist") {
                    return Ok(code);
                }
            }
            None => out(&text),
        }
        return Ok(exit_code(&report, args, min_severity));
    }

    let only_format = formats.len() == 1;
    for fmt in &formats {
        let text = match fmt {
            Fmt::Terminal => render_terminal(&report, &patterns, min_severity, &render_opts),
            Fmt::Json => render_json(&report, &patterns, min_severity, &render_opts),
            Fmt::Markdown => render_markdown(&report, &patterns, min_severity, &render_opts),
            Fmt::Html => render_html(&report, &patterns, min_severity, &render_opts),
        };
        match fmt {
            Fmt::Terminal => {
                if only_format {
                    match &args.output {
                        Some(p) => {
                            if let Err(code) = write_file(p, &text, "terminal") {
                                return Ok(code);
                            }
                        }
                        None => out(&text),
                    }
                } else {
                    out(&text);
                }
            }
            file_fmt => {
                let dest: Option<String> = match &args.output {
                    Some(p) => Some(p.clone()),
                    None if only_format => None, // stdout
                    None => Some(file_fmt.default_filename().to_string()),
                };
                match dest {
                    Some(path) => {
                        if let Err(code) = write_file(&path, &text, file_fmt.label()) {
                            return Ok(code);
                        }
                        eprintln!("migrate: {} report written to {path}", file_fmt.label());
                    }
                    None => out(&text),
                }
            }
        }
    }

    Ok(exit_code(&report, args, min_severity))
}

/// §6.8 exit codes under `--ci` (findings-gated on the visible
/// set); interactive success is always 0.
fn exit_code(
    report: &foundry_migrate::scan::ScanReport,
    args: &MigrateArgs,
    min_severity: Severity,
) -> i32 {
    if !args.ci {
        return 0;
    }
    let (breaking, warning, _) = summary_counts(report, min_severity, args.include_comments);
    if breaking > 0 {
        2
    } else if warning > 0 {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    /// The `migrate` subcommand must be wired with its Phase 6
    /// arguments and no longer dispatched to the stub.
    #[test]
    fn migrate_command_is_wired_not_stubbed() {
        let cmd = crate::Cli::command();
        let sub = cmd
            .find_subcommand("migrate")
            .expect("migrate subcommand exists");
        let ids: Vec<&str> = sub.get_arguments().map(|a| a.get_id().as_str()).collect();
        for expected in [
            "path",
            "format",
            "output",
            "severity",
            "category",
            "ci",
            "fix_hints",
            "include_comments",
            "checklist",
            "watch",
        ] {
            assert!(
                ids.contains(&expected),
                "migrate must expose '{expected}' argument; got {ids:?}"
            );
        }
    }
}
