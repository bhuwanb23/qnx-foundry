//! `foundry analyze ...` — §7.0 command interface.
//!
//! Two tools live under `analyze`:
//! - `buildfile` (Tool 7A, §7.1): lint a QNX buildfile for
//!   deprecated components, capability declarations, service
//!   ordering, structure, and best practices; renders the §7.1.5
//!   five-section report (terminal/markdown/html/json).
//! - `logs` (Tool 7B, §7.2): slog2 log analysis — declared here,
//!   built in Phase 7.2; dispatching to it today prints an
//!   explicit not-implemented message and exits 2.
//!
//! `foundry analyze` with no sub-command prints the parent help
//! (both tools + examples) and exits 0.
//!
//! Exit codes (buildfile): interactive runs exit 0 on a rendered
//! report, 2 on unreadable file / bad arguments / invalid
//! capabilities DB. `--ci` forces JSON output and gates:
//! 0 = no ERROR findings, 1 = ERROR findings present,
//! 2 = parser failure (parse errors present, or unreadable file).

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Result;
use clap::{Args, CommandFactory, Subcommand};

use foundry_analyze::abt::LintSeverity;
use foundry_analyze::capabilities::CapabilitiesDb;
use foundry_analyze::engine::run_rules;
use foundry_analyze::output::{
    render_html, render_json, render_markdown, render_terminal, RenderOptions,
};
use foundry_analyze::parser::parse_buildfile;
use foundry_analyze::report::LintReport;
use foundry_analyze::rules::{RuleContext, ServicesProfile, ALL_RULE_IDS};

use crate::commands::Context;

#[derive(Debug, Subcommand)]
pub enum AnalyzeAction {
    /// Lint a QNX buildfile (§7.1, Tool 7A).
    Buildfile(Box<BuildfileArgs>),
    /// Analyze slog2 logs (built in Phase 7.2).
    Logs(Box<LogsArgs>),
}

#[derive(Debug, Args)]
pub struct BuildfileArgs {
    /// Path to the buildfile to lint (any extension).
    pub path: String,

    /// Output format (repeatable): `terminal`, `markdown`, `html`,
    /// `json`. Default: terminal (json when global `--json` set).
    /// `--ci` forces JSON.
    #[arg(long)]
    pub format: Vec<String>,

    /// Write the (single) file-format report to this path instead
    /// of stdout / `buildfile-report.*`.
    #[arg(long)]
    pub output: Option<String>,

    /// Minimum severity to report: `error`, `warning`, `info`,
    /// or `all` (default: `all`). Parse errors are always shown.
    #[arg(long)]
    pub severity: Option<String>,

    /// Restrict to a rule id (repeatable), e.g. `BF-SEC-001`.
    #[arg(long)]
    pub rule: Vec<String>,

    /// CI mode: force JSON output; exit 0 = no ERROR findings,
    /// 1 = ERROR findings present, 2 = parser failure.
    #[arg(long)]
    pub ci: bool,

    /// Include expanded fix hints (before/after) per finding.
    #[arg(long)]
    pub fix_hints: bool,

    /// Path to a TOML capabilities database merged over the
    /// built-in entries.
    #[arg(long)]
    pub capabilities_db: Option<String>,

    /// Services profile: `minimal`, `standard` (default), or
    /// `full`. Gates SVC rules and slogger2-missing severity.
    #[arg(long)]
    pub services_profile: Option<String>,
}

#[derive(Debug, Args)]
pub struct LogsArgs {
    /// Path to a slog2 text log, `.kev` file, or directory.
    pub path: String,

    /// Output format (repeatable): `terminal`, `markdown`, `html`,
    /// `json`.
    #[arg(long)]
    pub format: Vec<String>,

    /// Write the report to this path.
    #[arg(long)]
    pub output: Option<String>,

    /// Analysis window (minutes), e.g. `60`.
    #[arg(long)]
    pub window: Option<String>,

    /// Burst-detection threshold.
    #[arg(long)]
    pub burst_threshold: Option<String>,

    /// Critical-message threshold.
    #[arg(long)]
    pub critical_threshold: Option<String>,

    /// Restrict to a component (repeatable).
    #[arg(long)]
    pub component: Vec<String>,

    /// Only messages since this time (RFC 3339).
    #[arg(long)]
    pub since: Option<String>,

    /// CI mode.
    #[arg(long)]
    pub ci: bool,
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
            Fmt::Json => "buildfile-report.json",
            Fmt::Markdown => "buildfile-report.md",
            Fmt::Html => "buildfile-report.html",
            Fmt::Terminal => "buildfile-report.txt",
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
        eprintln!("analyze: writing {what} report failed: {e}");
        2
    })
}

pub fn run(action: Option<&AnalyzeAction>, ctx: &Context) -> Result<i32> {
    match action {
        None => {
            // Parent help: both tools, descriptions, examples.
            let mut cmd = crate::Cli::command();
            let help = match cmd.find_subcommand_mut("analyze") {
                Some(sub) => sub.render_long_help().to_string(),
                None => cmd.render_long_help().to_string(),
            };
            out(&help);
            out(
                "Examples:\n  \
                 foundry analyze buildfile image.buildfile\n  \
                 foundry analyze buildfile image.buildfile --ci\n  \
                 foundry analyze buildfile image.buildfile --format json --output report.json\n  \
                 foundry analyze logs slog2.log --component io-sock",
            );
            Ok(0)
        }
        Some(AnalyzeAction::Logs(_args)) => {
            // Declared per §7.0; the analyzer itself is §7.2.
            eprintln!(
                "foundry analyze logs is not implemented yet; it is built in Phase 7.2. See docs/plan/phase_7.md"
            );
            Ok(2)
        }
        Some(AnalyzeAction::Buildfile(args)) => run_buildfile(args, ctx),
    }
}

fn run_buildfile(args: &BuildfileArgs, ctx: &Context) -> Result<i32> {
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
                    "analyze: unknown --format '{other}' (expected terminal, markdown, html, or json)"
                );
                return Ok(2);
            }
        };
        if !formats.contains(&fmt) {
            formats.push(fmt);
        }
    }
    if args.ci {
        // §7.0: --ci forces JSON.
        formats = vec![Fmt::Json];
    } else if formats.is_empty() {
        formats.push(if ctx.json { Fmt::Json } else { Fmt::Terminal });
    }
    let file_formats: Vec<Fmt> = formats
        .iter()
        .copied()
        .filter(|f| *f != Fmt::Terminal)
        .collect();
    if args.output.is_some() && file_formats.len() > 1 {
        eprintln!(
            "analyze: --output accepts a single file format, but {} file formats were requested",
            file_formats.len()
        );
        return Ok(2);
    }

    // --- validate severity --------------------------------------------------
    let min_severity: Option<LintSeverity> = match args.severity.as_deref() {
        None => None,
        Some(s) => match LintSeverity::from_cli(s) {
            Some(v) => v,
            None => {
                eprintln!("analyze: unknown --severity '{s}' (expected error|warning|info|all)");
                return Ok(2);
            }
        },
    };

    // --- validate rule filter ----------------------------------------------
    let mut rule_filter: HashSet<&'static str> = HashSet::new();
    for r in &args.rule {
        let normalized = r.to_ascii_uppercase();
        match ALL_RULE_IDS.iter().find(|id| **id == normalized) {
            Some(id) => {
                rule_filter.insert(id);
            }
            None => {
                eprintln!("analyze: unknown --rule '{r}' (expected a BF-* rule id)");
                return Ok(2);
            }
        }
    }

    // --- validate services profile ------------------------------------------
    let profile = match args.services_profile.as_deref() {
        None => ServicesProfile::Standard,
        Some(s) => match ServicesProfile::parse(s) {
            Some(p) => p,
            None => {
                eprintln!(
                    "analyze: unknown --services-profile '{s}' (expected minimal|standard|full)"
                );
                return Ok(2);
            }
        },
    };

    // --- capabilities database ----------------------------------------------
    let mut db = CapabilitiesDb::builtin();
    if let Some(db_path) = &args.capabilities_db {
        match db.with_toml_file(Path::new(db_path)) {
            Ok(merged) => db = merged,
            Err(e) => {
                eprintln!("analyze: invalid capabilities database '{db_path}': {e}");
                return Ok(2);
            }
        }
    }

    // --- parse ---------------------------------------------------------------
    let path = Path::new(&args.path);
    let outcome = match parse_buildfile(path) {
        Ok(o) => o,
        Err(e) => {
            // Unreadable root file: hard error in both modes
            // (--ci parser failure is also exit 2).
            eprintln!("analyze: {e}");
            return Ok(2);
        }
    };

    // --- lint -----------------------------------------------------------------
    let mut rule_ctx = RuleContext::new(profile, path.display().to_string());
    rule_ctx.arch = ctx
        .arch_raw
        .as_ref()
        .map(|a| a.trim().to_ascii_lowercase())
        .filter(|a| !a.is_empty() && a != "both");
    rule_ctx.qnx_target = std::env::var_os("QNX_TARGET")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let all_findings = run_rules(&outcome.root, &db, &rule_ctx);
    let findings: Vec<_> = all_findings
        .into_iter()
        .filter(|f| rule_filter.is_empty() || rule_filter.contains(f.rule_id))
        .filter(|f| min_severity.is_none_or(|min| f.severity.rank() >= min.rank()))
        .collect();
    let report = LintReport::new(outcome, findings, profile);

    // --- GitHub Actions annotations (CI env gate) -----------------------------
    if std::env::var_os("CI").is_some_and(|v| !v.is_empty()) {
        for line in ci_annotations(&report) {
            eprintln!("{line}");
        }
    }

    // --- render + route -------------------------------------------------------
    let render_opts = RenderOptions {
        color: ctx.color && formats.contains(&Fmt::Terminal),
        fix_hints: args.fix_hints,
    };
    let only_format = formats.len() == 1;
    for fmt in &formats {
        let text = match fmt {
            Fmt::Terminal => render_terminal(&report, &db, &render_opts),
            Fmt::Json => render_json(&report, &db),
            Fmt::Markdown => render_markdown(&report, &db, &render_opts),
            Fmt::Html => render_html(&report, &db, &render_opts),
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
                    Some(dest_path) => {
                        if let Err(code) = write_file(&dest_path, &text, file_fmt.label()) {
                            return Ok(code);
                        }
                        eprintln!("analyze: {} report written to {dest_path}", file_fmt.label());
                    }
                    None => out(&text),
                }
            }
        }
    }

    // --- exit codes ------------------------------------------------------------
    if args.ci {
        // 2 = parser failure, 1 = ERROR findings, 0 = clean.
        if !report.parse_errors.is_empty() {
            return Ok(2);
        }
        if report.has_error_finding() {
            return Ok(1);
        }
    }
    Ok(0)
}

/// GitHub Actions workflow commands: `::error` for ERROR findings
/// and parse errors, `::warning` for WARNING findings. INFO
/// findings are not annotated (per the §7.0 protocol surface).
fn ci_annotations(report: &LintReport) -> Vec<String> {
    let mut lines = Vec::new();
    for e in &report.parse_errors {
        lines.push(format!(
            "::error file={},line={}::parse error — expected {}, found {}: {}",
            e.file,
            e.physical_line,
            e.expected,
            e.found,
            escape_annotation(&e.raw)
        ));
    }
    for f in &report.findings {
        let level = match f.severity {
            LintSeverity::Error => "::error",
            LintSeverity::Warning => "::warning",
            LintSeverity::Info => continue,
        };
        lines.push(format!(
            "{level} file={},line={}::{}: {}",
            f.file,
            f.physical_line,
            f.rule_id,
            escape_annotation(&f.description)
        ));
    }
    lines
}

fn escape_annotation(s: &str) -> String {
    s.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Commands;
    use clap::Parser;

    /// §7.0 wiring: analyze exposes buildfile + logs with their
    /// flag ids (guards against silently returning to the stub).
    #[test]
    fn analyze_exposes_buildfile_and_logs_subcommands() {
        let cmd = crate::Cli::command();
        let analyze = cmd
            .find_subcommand("analyze")
            .expect("analyze subcommand exists");
        let bf = analyze
            .find_subcommand("buildfile")
            .expect("analyze buildfile subcommand exists");
        let bf_ids: Vec<&str> = bf.get_arguments().map(|a| a.get_id().as_str()).collect();
        for expected in [
            "path",
            "format",
            "output",
            "severity",
            "rule",
            "ci",
            "fix_hints",
            "capabilities_db",
            "services_profile",
        ] {
            assert!(
                bf_ids.contains(&expected),
                "analyze buildfile must expose '{expected}' argument; got {bf_ids:?}"
            );
        }
        let logs = analyze
            .find_subcommand("logs")
            .expect("analyze logs subcommand exists");
        let logs_ids: Vec<&str> = logs.get_arguments().map(|a| a.get_id().as_str()).collect();
        for expected in [
            "path",
            "format",
            "output",
            "window",
            "burst_threshold",
            "critical_threshold",
            "component",
            "since",
            "ci",
        ] {
            assert!(
                logs_ids.contains(&expected),
                "analyze logs must expose '{expected}' argument; got {logs_ids:?}"
            );
        }
    }

    /// No sub-command parses to `Analyze { action: None }` — the
    /// parent-help path in `run`.
    #[test]
    fn analyze_without_subcommand_parses_to_none() {
        let cli = crate::Cli::try_parse_from(["foundry", "analyze"]).unwrap();
        assert!(matches!(cli.command, Commands::Analyze { action: None }));
        let cli =
            crate::Cli::try_parse_from(["foundry", "analyze", "buildfile", "x.buildfile"])
                .unwrap();
        assert!(matches!(
            cli.command,
            Commands::Analyze {
                action: Some(AnalyzeAction::Buildfile(_))
            }
        ));
    }
}
