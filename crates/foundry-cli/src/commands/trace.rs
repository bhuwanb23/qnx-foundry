//! `foundry trace` subcommands (Phase 9, spec 9.0–9.9).
//!
//! The CLI owns argument shape, progress display, rendering and exit
//! codes; capture orchestration, parsing, summary statistics and the
//! six anomaly checks live in `foundry_core::trace`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use clap::{Args, CommandFactory, Subcommand};
#[cfg(test)]
use foundry_core::config::Config;
use foundry_core::guest;
use foundry_core::proc::SystemRunner;
use foundry_core::qemu::{foundry_state_dir, InstanceStore, PreflightError, SystemBackend, VmBackend};
use foundry_core::ssh::SshExecutor;
use foundry_core::trace::{
    build_summary, capture_explicit, capture_with_executor, default_event_classes,
    large_file_advisory, load_parsed_trace_with_progress, parse_event_class_name,
    parse_host_arg, resolve_traceprinter_env, run_checks, store_verdict_cache,
    traceprinter_not_found_message,
    CaptureOptions, CheckFinding, ParsedTrace,
    Severity, TimelineBucket, TraceCheckReport, TraceSummary, TraceVerdict,
};

use foundry_analyze::log_output::LogReport;
use foundry_analyze::output::RenderOptions;

use super::Context;

/// `foundry trace` subcommands (spec 9.0).
#[derive(Subcommand, Debug)]
pub enum TraceAction {
    /// Capture kernel events from a QEMU instance or explicit host.
    Capture(CaptureArgs),
    /// Statistical summary of a .kev file.
    Summary(SummaryArgs),
    /// Anomaly check on a .kev file (TC-001..TC-006 verdicts).
    Check(CheckArgs),
}

/// `foundry trace capture` flags (spec 9.0/9.2).
#[derive(Args, Debug)]
pub struct CaptureArgs {
    /// QEMU instance name (default: "default"; ignored with --host).
    pub name: Option<String>,
    /// Explicit target `user@host[:port]` instead of a QEMU instance.
    #[arg(long, value_name = "TARGET")]
    pub host: Option<String>,
    /// Capture duration in seconds (1–300, default 10).
    #[arg(long, value_name = "SECS")]
    pub duration: Option<u64>,
    /// Event class to enable (repeatable): SCHEDULER, INTERRUPT,
    /// PROCESS, SYSTEM, KER. Default: SCHEDULER INTERRUPT KER.
    #[arg(long, value_name = "CLASS")]
    pub events: Vec<String>,
    /// Host directory for the retrieved .kev (default: cwd).
    #[arg(long, value_name = "DIR")]
    pub output_dir: Option<PathBuf>,
    /// .kev path on the target (default /tmp/foundry-trace.kev).
    #[arg(long, value_name = "PATH")]
    pub remote_path: Option<String>,
    /// Leave the .kev on the target instead of retrieving it.
    #[arg(long)]
    pub no_retrieve: bool,
    /// Path to the host `traceprinter` binary (informational here;
    /// used by summary/check resolution).
    #[arg(long, value_name = "PATH")]
    pub traceprinter_path: Option<PathBuf>,
    /// Output format: `terminal` (default) or `json`.
    #[arg(long, value_name = "FMT")]
    pub format: Option<String>,
}

/// `foundry trace summary` flags (spec 9.0/9.4).
#[derive(Args, Debug)]
pub struct SummaryArgs {
    /// .kev file to summarize.
    pub kev_file: PathBuf,
    /// Output format: `terminal` (default), `markdown`, or `json`.
    #[arg(long, value_name = "FMT")]
    pub format: Option<String>,
    /// Top event types to list (default 10).
    #[arg(long, value_name = "N")]
    pub top_n: Option<usize>,
    /// slog2 log file to include in a combined report (spec 9.8).
    #[arg(long, value_name = "PATH")]
    pub log_file: Option<PathBuf>,
    /// Path to the host `traceprinter` binary.
    #[arg(long, value_name = "PATH")]
    pub traceprinter_path: Option<PathBuf>,
}

/// `foundry trace check` flags (spec 9.0/9.7).
#[derive(Args, Debug)]
pub struct CheckArgs {
    /// .kev file to check.
    pub kev_file: PathBuf,
    /// Output format: `terminal` (default) or `json`.
    #[arg(long, value_name = "FMT")]
    pub format: Option<String>,
    /// Force JSON; exit 0 NORMAL / 1 WARNING / 2 ANOMALY / 3 parse.
    #[arg(long)]
    pub ci: bool,
    /// Path to the host `traceprinter` binary.
    #[arg(long, value_name = "PATH")]
    pub traceprinter_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TraceFormat {
    Terminal,
    Markdown,
    Json,
}

pub async fn run(action: Option<&TraceAction>, ctx: &Context) -> Result<i32> {
    match action {
        None => {
            print_trace_help();
            Ok(0)
        }
        Some(TraceAction::Capture(args)) => run_capture(args, ctx).await,
        Some(TraceAction::Summary(args)) => run_summary(args, ctx).await,
        Some(TraceAction::Check(args)) => run_check(args, ctx).await,
    }
}

fn print_trace_help() {
    let mut cmd = crate::Cli::command();
    if let Some(trace) = cmd.find_subcommand_mut("trace") {
        let _ = trace.print_help();
        println!();
    }
    println!("Examples:");
    println!("  foundry trace capture");
    println!("  foundry trace summary ./trace-default-20261216-091423.kev");
    println!("  foundry trace check ./trace-default-20261216-091423.kev --ci");
}

fn exit_code_for(err: &anyhow::Error) -> i32 {
    if err.downcast_ref::<PreflightError>().is_some() {
        2
    } else {
        1
    }
}

fn pid_alive(pid: u32) -> bool {
    SystemBackend.is_running(pid)
}

/// Resolves `--format` (+ global `--json`): unknown values and
/// `markdown` where disallowed are usage errors (exit 2).
fn resolve_format(
    format: Option<&str>,
    ctx: &Context,
    allow_markdown: bool,
) -> std::result::Result<TraceFormat, i32> {
    match format {
        Some("json") => Ok(TraceFormat::Json),
        Some("terminal") => Ok(TraceFormat::Terminal),
        Some("markdown") if allow_markdown => Ok(TraceFormat::Markdown),
        Some(other) => {
            eprintln!(
                "foundry: unknown --format '{other}' (expected {})",
                if allow_markdown {
                    "terminal, markdown, or json"
                } else {
                    "terminal or json"
                }
            );
            Err(2)
        }
        None => Ok(if ctx.json {
            TraceFormat::Json
        } else {
            TraceFormat::Terminal
        }),
    }
}

fn fmt_num(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn fmt_value(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value:.1}")
    }
}

fn fmt_size(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else if bytes >= 1_000 {
        format!("{:.1} KB", bytes as f64 / 1_000.0)
    } else {
        format!("{bytes} B")
    }
}

fn sanitize_label(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "remote".to_string()
    } else {
        cleaned
    }
}

/// Minimum .kev size for the traceprinter throughput progress bar
/// (spec 9.9 proxy). Below this, parsing is sub-second and a bar is noise.
const PROGRESS_MIN_BYTES: u64 = 10 * 1024 * 1024;

/// Loads + parses a .kev via traceprinter, mapping failures to the
/// caller's exit codes (summary: missing=2, other=1; check: all=3).
/// Emits the spec 9.9 >50MB advisory on stderr (unless quiet) and,
/// for large files on a TTY, a throughput progress bar driven by
/// traceprinter stdout bytes vs the .kev size.
async fn load_parsed(
    kev_file: &Path,
    flag: Option<&Path>,
    missing_code: i32,
    failure_code: i32,
    quiet: bool,
) -> std::result::Result<ParsedTrace, i32> {
    use std::io::IsTerminal;

    if !kev_file.is_file() {
        eprintln!("foundry: kev file not found: {}", kev_file.display());
        return Err(missing_code);
    }
    let size = std::fs::metadata(kev_file).map(|m| m.len()).unwrap_or(0);
    if !quiet {
        if let Some(advisory) = large_file_advisory(size) {
            eprintln!("warning: {advisory}");
        }
    }
    let Some(traceprinter) = resolve_traceprinter_env(flag) else {
        eprintln!("foundry: {}", traceprinter_not_found_message());
        return Err(failure_code);
    };
    let bar = if size > PROGRESS_MIN_BYTES && std::io::stderr().is_terminal() {
        let bar = indicatif::ProgressBar::new(size);
        bar.set_style(
            indicatif::ProgressStyle::default_bar()
                .template("{msg} [{bar:24}] {elapsed_precise}")
                .unwrap_or_else(|_| indicatif::ProgressStyle::default_bar()),
        );
        bar.set_message("Reading trace via traceprinter...");
        Some(bar)
    } else {
        None
    };
    let callback = bar.as_ref().map(|bar| {
        let bar = bar.clone();
        let last = Arc::new(std::sync::Mutex::new(0u64));
        Arc::new(move |total: u64| {
            let mut last = last.lock().unwrap();
            // Throttle redraws to ~64KB steps of stdout consumed.
            if total.saturating_sub(*last) >= 65_536 {
                *last = total;
                let cap = bar.length().unwrap_or(total);
                bar.set_position(total.min(cap));
            }
        }) as Arc<dyn Fn(u64) + Send + Sync>
    });
    let runner: Arc<dyn foundry_core::proc::Runner> = Arc::new(SystemRunner);
    let result =
        load_parsed_trace_with_progress(&runner, &traceprinter, kev_file, callback).await;
    if let Some(bar) = &bar {
        bar.finish_and_clear();
    }
    match result {
        Ok(parsed) => Ok(parsed),
        Err(err) => {
            eprintln!("foundry: {err:#}");
            Err(failure_code)
        }
    }
}

/// Pure countdown mapping for the capture progress ticker (spec 9.2
/// DoD: updates at minimum every 500ms — we tick every 100ms — and
/// reaches the full duration at subprocess exit). Returns
/// `(position_secs, retrieving)` where `retrieving` flips the bar
/// message to the SCP stage once the capture window has elapsed.
fn countdown_tick(elapsed_secs: u64, duration_secs: u64) -> (u64, bool) {
    (
        elapsed_secs.min(duration_secs),
        elapsed_secs >= duration_secs,
    )
}

async fn run_capture(args: &CaptureArgs, ctx: &Context) -> Result<i32> {
    let duration = args.duration.unwrap_or(10);
    if duration == 0 || duration > 300 {
        eprintln!("foundry: --duration must be between 1 and 300 seconds (got {duration})");
        return Ok(2);
    }
    if duration > 60 {
        eprintln!(
            "warning: Long captures produce large .kev files. Consider using \
             --duration 10 for initial diagnostic captures."
        );
    }
    let mut event_classes = Vec::new();
    if args.events.is_empty() {
        event_classes = default_event_classes();
    } else {
        for raw in &args.events {
            match parse_event_class_name(raw) {
                Some(class) => {
                    if !event_classes.contains(&class) {
                        event_classes.push(class);
                    }
                }
                None => {
                    eprintln!(
                        "foundry: unknown event class '{raw}' (expected SCHEDULER, \
                         INTERRUPT, PROCESS, SYSTEM, or KER)"
                    );
                    return Ok(2);
                }
            }
        }
    }
    let format = match resolve_format(args.format.as_deref(), ctx, false) {
        Ok(f) => f,
        Err(code) => return Ok(code),
    };
    let is_json = format == TraceFormat::Json;

    // Resolve the target before showing any progress.
    let explicit = match &args.host {
        Some(raw) => match parse_host_arg(raw) {
            Ok(target) => Some(target),
            Err(err) => {
                eprintln!("foundry: {err:#}");
                return Ok(2);
            }
        },
        None => None,
    };
    let instance = args.name.clone().unwrap_or_else(|| "default".to_string());
    let label = match &explicit {
        Some(target) => sanitize_label(&target.host),
        None => instance.clone(),
    };
    let opts = CaptureOptions {
        instance: label.clone(),
        duration_secs: duration,
        event_classes,
        remote_path: args
            .remote_path
            .clone()
            .unwrap_or_else(|| "/tmp/foundry-trace.kev".to_string()),
        output_dir: args
            .output_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from(".")),
        retrieve: !args.no_retrieve,
    };

    // QEMU path: preflight + executor (before progress starts).
    let executor = if explicit.is_none() {
        let store = InstanceStore::new(InstanceStore::default_dir());
        let state = match guest::require_running_instance(&store, &instance, pid_alive) {
            Ok(state) => state,
            Err(err) => {
                eprintln!("foundry: {err:#}");
                return Ok(exit_code_for(&err));
            }
        };
        let mut config = ctx.config.clone();
        config.ssh.user = config
            .qemu
            .default_user
            .clone()
            .unwrap_or_else(|| config.ssh.user.clone());
        if config.ssh.user.is_empty() {
            config.ssh.user = "root".to_string();
        }
        config.ssh.connect_timeout_secs = 5;
        match SshExecutor::new(&config, state.ssh_port, Arc::new(SystemRunner)) {
            Ok(executor) => Some(executor),
            Err(err) => {
                eprintln!("foundry: {err:#}");
                return Ok(exit_code_for(&err));
            }
        }
    } else {
        None
    };

    // Time-based countdown while the capture future runs (spec 9.2).
    let bar = if !ctx.quiet && !is_json {
        let bar = indicatif::ProgressBar::new(duration);
        bar.set_style(
            indicatif::ProgressStyle::default_bar()
                .template("{msg} [{bar:24}] {elapsed_precise}")
                .unwrap_or_else(|_| indicatif::ProgressStyle::default_bar()),
        );
        bar.set_message(format!(
            "Capturing kernel events on instance '{label}' ({duration} seconds)"
        ));
        Some(bar)
    } else {
        None
    };
    let ticker = bar.as_ref().map(|bar| {
        let bar = bar.clone();
        let started = Instant::now();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(100)).await;
                let elapsed = started.elapsed().as_secs();
                let (position, retrieving) = countdown_tick(elapsed, duration);
                bar.set_position(position);
                if retrieving {
                    bar.set_message("Retrieving .kev via SCP...");
                }
            }
        })
    });

    let result = match (&executor, &explicit) {
        (Some(executor), _) => capture_with_executor(executor, &opts).await,
        (None, Some(target)) => {
            capture_explicit(Arc::new(SystemRunner), target, &opts).await
        }
        (None, None) => unreachable!("executor built for QEMU path"),
    };

    if let Some(ticker) = ticker {
        ticker.abort();
    }
    if let Some(bar) = &bar {
        bar.finish_and_clear();
    }

    match result {
        Ok(report) => {
            for warning in &report.warnings {
                eprintln!("warning: {warning}");
            }
            if is_json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else if !ctx.quiet {
                println!("Capture complete");
                println!("   Duration:    {:.1} seconds", report.capture_duration_s);
                println!("   File:        {}", report.kev_file);
                println!(
                    "   Size:        {} ({} bytes)",
                    fmt_size(report.size_bytes),
                    fmt_num(report.size_bytes)
                );
                if opts.retrieve {
                    println!(
                        "   Retrieved:   {:.2}s via SCP",
                        report.retrieval_duration_ms as f64 / 1000.0
                    );
                } else {
                    println!("   Left on target: {}", report.kev_file);
                }
                println!();
                println!("   Next steps:");
                println!("     foundry trace summary {}", report.kev_file);
                println!("     foundry trace check   {}", report.kev_file);
            }
            Ok(0)
        }
        Err(err) => {
            eprintln!("foundry: {err:#}");
            Ok(exit_code_for(&err))
        }
    }
}

/// Loads the optional slog2 log for `summary --log-file` (spec 9.8),
/// mapping failures to summary exit codes: missing file = 2 (usage),
/// unparseable content = 1 (runtime). Runs before any traceprinter
/// work so bad inputs fail fast.
fn load_log_report(path: &Path) -> std::result::Result<LogReport, i32> {
    if !path.is_file() {
        eprintln!("foundry: log file not found: {}", path.display());
        return Err(2);
    }
    // boot_epoch stays None: trace session timestamps are QNX
    // monotonic nanoseconds, not unix epoch, so they cannot seed
    // slog2 wall-clock conversion.
    match foundry_analyze::analyze_logs(
        path,
        &foundry_analyze::loganalysis::AnalysisOptions::default(),
        None,
    ) {
        Ok(report) => Ok(report),
        Err(err) => {
            eprintln!("foundry: {err}");
            Err(1)
        }
    }
}

/// Appends the slog2 terminal section to a trace summary (spec 9.8
/// combined report); returns the base text unchanged without a log.
fn append_log_terminal(base: String, report: Option<&LogReport>, opts: &RenderOptions) -> String {
    match report {
        Some(report) => format!(
            "{base}\n{}",
            foundry_analyze::log_output::render_terminal(report, opts)
        ),
        None => base,
    }
}

/// Markdown twin of [`append_log_terminal`].
fn append_log_markdown(base: String, report: Option<&LogReport>, opts: &RenderOptions) -> String {
    match report {
        Some(report) => format!(
            "{base}\n{}",
            foundry_analyze::log_output::render_markdown(report, opts)
        ),
        None => base,
    }
}

/// Embeds the slog2 analysis as `log_analysis` in summary JSON,
/// reusing the analyze renderer's JSON document verbatim.
fn insert_log_analysis(value: &mut serde_json::Value, report: &LogReport) {
    let parsed: serde_json::Value =
        serde_json::from_str(&foundry_analyze::log_output::render_json(report))
            .unwrap_or(serde_json::Value::Null);
    value["log_analysis"] = parsed;
}

async fn run_summary(args: &SummaryArgs, ctx: &Context) -> Result<i32> {
    let format = match resolve_format(args.format.as_deref(), ctx, true) {
        Ok(f) => f,
        Err(code) => return Ok(code),
    };
    let log_report = match &args.log_file {
        Some(path) => match load_log_report(path) {
            Ok(report) => Some(report),
            Err(code) => return Ok(code),
        },
        None => None,
    };
    let parsed = match load_parsed(&args.kev_file, args.traceprinter_path.as_deref(), 2, 1, ctx.quiet).await {
        Ok(parsed) => parsed,
        Err(code) => return Ok(code),
    };
    let file_name = args
        .kev_file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| args.kev_file.display().to_string());
    let summary = build_summary(&parsed, &file_name, args.top_n.unwrap_or(10));
    let render_opts = RenderOptions {
        color: ctx.color && format == TraceFormat::Terminal,
        fix_hints: false,
    };
    match format {
        TraceFormat::Json => {
            let mut value = summary_json(&summary);
            if let Some(report) = &log_report {
                insert_log_analysis(&mut value, report);
            }
            println!("{}", serde_json::to_string_pretty(&value)?);
        }
        TraceFormat::Markdown => {
            if !ctx.quiet {
                println!(
                    "{}",
                    append_log_markdown(
                        render_summary_markdown(&summary),
                        log_report.as_ref(),
                        &render_opts,
                    )
                );
            }
        }
        TraceFormat::Terminal => {
            if !ctx.quiet {
                print!(
                    "{}",
                    append_log_terminal(
                        render_summary_terminal(&summary),
                        log_report.as_ref(),
                        &render_opts,
                    )
                );
            }
        }
    }
    Ok(0)
}

async fn run_check(args: &CheckArgs, ctx: &Context) -> Result<i32> {
    let format = if args.ci {
        TraceFormat::Json
    } else {
        match resolve_format(args.format.as_deref(), ctx, false) {
            Ok(f) => f,
            Err(code) => return Ok(code),
        }
    };
    let parsed = match load_parsed(&args.kev_file, args.traceprinter_path.as_deref(), 3, 3, ctx.quiet).await {
        Ok(parsed) => parsed,
        Err(code) => return Ok(code),
    };
    let file_name = args
        .kev_file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| args.kev_file.display().to_string());
    let report = run_checks(&parsed, &file_name);
    if args.ci && std::env::var("CI").ok().as_deref() == Some("true") {
        for finding in &report.findings {
            eprintln!("{}", annotation_line(finding));
        }
    }
    match format {
        TraceFormat::Json => {
            println!("{}", serde_json::to_string_pretty(&check_json(&report))?)
        }
        _ => {
            if !ctx.quiet {
                print!("{}", render_check_terminal(&report));
            }
        }
    }
    // Spec 9.8: persist the verdict for the Phase 10 dashboard.
    // Best-effort: a failed write warns but never changes the exit code.
    if let Err(err) = store_verdict_cache(&foundry_state_dir(), &report) {
        if !ctx.quiet {
            eprintln!("warning: could not write trace verdict cache: {err:#}");
        }
    }
    Ok(match report.verdict {
        TraceVerdict::Normal => 0,
        TraceVerdict::Warning => 1,
        TraceVerdict::Anomaly => 2,
    })
}

/// GitHub Actions annotation for one finding (spec 9.7 DoD).
fn annotation_line(finding: &CheckFinding) -> String {
    let level = match finding.severity {
        Severity::Warning => "warning",
        Severity::Anomaly => "error",
        Severity::Info => "notice",
    };
    let detail = finding.detail.lines().next().unwrap_or_default();
    format!(
        "::{level} title=[{}] {}::{detail}",
        finding.check_id, finding.title
    )
}

fn sparkline(buckets: &[TimelineBucket]) -> String {
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    buckets
        .iter()
        .map(|b| BLOCKS[(b.height.clamp(1, 8) - 1) as usize])
        .collect()
}

fn bar_str(count: u64, max: u64) -> String {
    if max == 0 || count == 0 {
        return String::new();
    }
    "█".repeat(((count as f64 / max as f64) * 40.0).round() as usize)
}

/// Summary JSON in the exact spec 9.4 shape (timeline = heights).
fn summary_json(summary: &TraceSummary) -> serde_json::Value {
    serde_json::json!({
        "file": summary.file,
        "duration_ns": summary.duration_ns,
        "duration_s": summary.duration_s,
        "total_events": summary.total_events,
        "events_per_second": summary.events_per_second,
        "cpu_count": summary.cpu_count,
        "classes_seen": summary.classes_seen.iter().map(|c| c.as_str()).collect::<Vec<_>>(),
        "malformed_lines": summary.malformed_lines,
        "parse_warning": summary.parse_warning,
        "top_event_types": summary.top_event_types.iter().map(|t| serde_json::json!({
            "class": t.class.as_str(),
            "type": t.event_type,
            "count": t.count,
            "pct": t.pct,
        })).collect::<Vec<_>>(),
        "timeline_buckets": summary.timeline_buckets.iter().map(|b| b.height).collect::<Vec<_>>(),
        "per_cpu": summary.per_cpu.iter().map(|c| serde_json::json!({
            "cpu_id": c.cpu_id,
            "count": c.count,
            "pct": c.pct,
        })).collect::<Vec<_>>(),
    })
}

/// Check JSON in the exact spec 9.7 shape.
fn check_json(report: &TraceCheckReport) -> serde_json::Value {
    serde_json::json!({
        "file": report.file,
        "duration_s": report.duration_s,
        "total_events": report.total_events,
        "checks_run": report.checks_run,
        "verdict": report.verdict,
        "findings": report.findings.iter().map(|f| serde_json::json!({
            "check_id": f.check_id,
            "severity": f.severity,
            "title": f.title,
            "detail": f.detail,
            "threshold_value": f.threshold_value,
            "observed_value": f.observed_value,
            "unit": f.unit,
        })).collect::<Vec<_>>(),
        "passed_checks": report.passed_checks.iter().map(|p| serde_json::json!({
            "check_id": p.check_id,
            "title": p.title,
            "detail": p.detail,
        })).collect::<Vec<_>>(),
    })
}

fn render_summary_terminal(summary: &TraceSummary) -> String {
    let mut out = String::new();
    out.push_str("QNX Kernel Trace Summary\n");
    out.push_str(&format!("File:        {}\n", summary.file));
    out.push_str(&format!(
        "Duration:    {:.3} seconds\n",
        summary.duration_s
    ));
    out.push_str(&format!(
        "Events:      {} total ({} events/sec)\n",
        fmt_num(summary.total_events),
        fmt_num(summary.events_per_second.round() as u64)
    ));
    match (summary.cpu_ids.first(), summary.cpu_ids.last()) {
        (Some(lo), Some(hi)) => {
            out.push_str(&format!(
                "CPUs:        {} (IDs {}-{})\n",
                summary.cpu_count, lo, hi
            ));
        }
        _ => out.push_str(&format!("CPUs:        {}\n", summary.cpu_count)),
    }
    out.push_str(&format!(
        "Classes:     {}\n",
        summary
            .classes_seen
            .iter()
            .map(|c| c.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    if let Some(warning) = &summary.parse_warning {
        out.push_str(&format!("Warning:     {warning}\n"));
    }
    out.push('\n');
    out.push_str(&format!(
        "Event Type Breakdown (top {}):\n",
        summary.top_event_types.len()
    ));
    let class_w = summary
        .top_event_types
        .iter()
        .map(|t| t.class.as_str().len())
        .max()
        .unwrap_or(5)
        .max(5);
    let type_w = summary
        .top_event_types
        .iter()
        .map(|t| t.event_type.len())
        .max()
        .unwrap_or(4)
        .max(4);
    out.push_str(&format!(
        "  {:>3}  {:<class_w$}  {:<type_w$}  {:>10}  {:>5}  Bar\n",
        "#", "Class", "Type", "Count", "Pct"
    ));
    let max_count = summary.top_event_types.first().map(|t| t.count).unwrap_or(0);
    for (i, row) in summary.top_event_types.iter().enumerate() {
        out.push_str(&format!(
            "  {:>3}  {:<class_w$}  {:<type_w$}  {:>10}  {:>5.1}%  {}\n",
            i + 1,
            row.class.as_str(),
            row.event_type,
            fmt_num(row.count),
            row.pct,
            bar_str(row.count, max_count)
        ));
    }
    out.push('\n');
    let bucket_s = summary.duration_s / 10.0;
    out.push_str(&format!(
        "Timeline (10 equal buckets, {bucket_s:.3}s each):\n"
    ));
    let peak = summary
        .timeline_buckets
        .iter()
        .max_by_key(|b| b.count)
        .map(|b| b.index)
        .unwrap_or(0);
    out.push_str(&format!(
        "  [{}]  peak: bucket {} ({:.2}-{:.2}s)\n",
        sparkline(&summary.timeline_buckets),
        peak + 1,
        peak as f64 * bucket_s,
        (peak + 1) as f64 * bucket_s
    ));
    out.push('\n');
    out.push_str("Per-CPU Distribution:\n");
    for cpu in &summary.per_cpu {
        out.push_str(&format!(
            "  CPU {}:  {} events ({:.1}%)\n",
            cpu.cpu_id,
            fmt_num(cpu.count),
            cpu.pct
        ));
    }
    out
}

fn render_summary_markdown(summary: &TraceSummary) -> String {
    let mut out = String::new();
    out.push_str("# QNX Kernel Trace Summary\n\n");
    out.push_str(&format!("- File: {}\n", summary.file));
    out.push_str(&format!("- Duration: {:.3} seconds\n", summary.duration_s));
    out.push_str(&format!(
        "- Events: {} total ({} events/sec)\n",
        fmt_num(summary.total_events),
        fmt_num(summary.events_per_second.round() as u64)
    ));
    out.push_str(&format!("- CPUs: {}\n", summary.cpu_count));
    out.push_str(&format!(
        "- Classes: {}\n",
        summary
            .classes_seen
            .iter()
            .map(|c| c.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    if let Some(warning) = &summary.parse_warning {
        out.push_str(&format!("- Warning: {warning}\n"));
    }
    out.push_str("\n## Event Type Breakdown\n\n");
    out.push_str("| # | Class | Type | Count | Pct |\n");
    out.push_str("|---|-------|------|------:|----:|\n");
    for (i, row) in summary.top_event_types.iter().enumerate() {
        out.push_str(&format!(
            "| {} | {} | {} | {} | {:.1}% |\n",
            i + 1,
            row.class.as_str(),
            row.event_type,
            fmt_num(row.count),
            row.pct
        ));
    }
    out.push_str("\n## Timeline (10 equal buckets)\n\n");
    out.push_str(&format!("`{}`\n\n", sparkline(&summary.timeline_buckets)));
    out.push_str("## Per-CPU Distribution\n\n");
    for cpu in &summary.per_cpu {
        out.push_str(&format!(
            "- CPU {}: {} events ({:.1}%)\n",
            cpu.cpu_id,
            fmt_num(cpu.count),
            cpu.pct
        ));
    }
    out
}

fn render_check_terminal(report: &TraceCheckReport) -> String {
    let mut out = String::new();
    out.push_str("QNX Kernel Trace Anomaly Check\n");
    out.push_str(&format!("File:        {}\n", report.file));
    out.push_str(&format!("Duration:    {:.3} seconds\n", report.duration_s));
    out.push_str(&format!("Events:      {}\n", fmt_num(report.total_events)));
    out.push_str(&format!("Checks run:  {}\n", report.checks_run));
    out.push_str(&format!(
        "\nVerdict:  {}\n",
        match report.verdict {
            TraceVerdict::Normal => "NORMAL",
            TraceVerdict::Warning => "WARNING",
            TraceVerdict::Anomaly => "ANOMALY",
        }
    ));
    if report.findings.is_empty() {
        out.push_str("\nNo anomalies detected.\n");
    } else {
        out.push_str("\nFindings\n");
        for finding in &report.findings {
            let sev = match finding.severity {
                Severity::Warning => "WARNING",
                Severity::Anomaly => "ANOMALY",
                Severity::Info => "INFO",
            };
            out.push_str(&format!(
                "\n{}  [{}]  {}\n",
                sev, finding.check_id, finding.title
            ));
            for line in finding.detail.lines() {
                out.push_str(&format!("   {line}\n"));
            }
            if let (Some(threshold), Some(observed)) =
                (finding.threshold_value, finding.observed_value)
            {
                let unit = finding.unit.as_deref().unwrap_or("");
                out.push_str(&format!(
                    "   Threshold: {} {}\n",
                    fmt_value(threshold),
                    unit
                ));
                out.push_str(&format!(
                    "   Observed:  {} {}\n",
                    fmt_value(observed),
                    unit
                ));
            }
            for event in &finding.events {
                out.push_str(&format!("   {event}\n"));
            }
        }
    }
    out.push_str("\nPassed Checks (no findings)\n");
    for passed in &report.passed_checks {
        out.push_str(&format!(
            "OK   [{}]  {}: {}\n",
            passed.check_id, passed.title, passed.detail
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use foundry_core::trace::{build_summary, parse_traceprinter_output, run_checks};

    fn test_ctx() -> Context {
        Context {
            config: Config::default(),
            json: false,
            quiet: false,
            color: false,
            arch_raw: None,
        }
    }

    fn sample_parsed() -> ParsedTrace {
        parse_traceprinter_output(
            "# start: 0\n# end: 10000000000\n\
             0 0 SCHED RUNNING\n100 0 SCHED WAIT\n200 0 KER ERROR pid=7 code=EPERM\n",
        )
    }

    #[test]
    fn trace_tree_declares_three_subcommands_with_spec_flags() {
        let cmd = crate::Cli::command();
        let trace = cmd.find_subcommand("trace").expect("trace subcommand exists");
        for sub in ["capture", "summary", "check"] {
            assert!(
                trace.find_subcommand(sub).is_some(),
                "trace is missing {sub}"
            );
        }
        let capture = trace.find_subcommand("capture").unwrap();
        let names: Vec<&str> = capture
            .get_arguments()
            .map(|a| a.get_id().as_str())
            .collect();
        for expected in [
            "name",
            "host",
            "duration",
            "events",
            "output_dir",
            "remote_path",
            "no_retrieve",
            "traceprinter_path",
            "format",
        ] {
            assert!(names.contains(&expected), "capture missing {expected}: {names:?}");
        }
        let check = trace.find_subcommand("check").unwrap();
        let names: Vec<&str> = check.get_arguments().map(|a| a.get_id().as_str()).collect();
        for expected in ["kev_file", "format", "ci", "traceprinter_path"] {
            assert!(names.contains(&expected), "check missing {expected}: {names:?}");
        }
        let summary_cmd = trace.find_subcommand("summary").unwrap();
        let names: Vec<&str> = summary_cmd
            .get_arguments()
            .map(|a| a.get_id().as_str())
            .collect();
        for expected in ["kev_file", "format", "top_n", "log_file", "traceprinter_path"] {
            assert!(names.contains(&expected), "summary missing {expected}: {names:?}");
        }
    }

    #[test]
    fn countdown_tick_clamps_and_switches_at_duration() {
        assert_eq!(countdown_tick(0, 10), (0, false));
        assert_eq!(countdown_tick(5, 10), (5, false));
        assert_eq!(countdown_tick(9, 10), (9, false));
        assert_eq!(countdown_tick(10, 10), (10, true));
        assert_eq!(
            countdown_tick(25, 10),
            (10, true),
            "position clamps at the capture duration"
        );
    }

    #[test]
    fn summary_log_file_combined_rendering_and_errors() {
        let dir = tempfile::tempdir().unwrap();
        let log_path = dir.path().join("slog2.txt");
        std::fs::write(
            &log_path,
            "1700000000000 cameralib:42 I capture started\n\
             1700000001000 cameralib:42 W frame dropped\n\
             garbage line that is not slog2\n",
        )
        .unwrap();
        let report = load_log_report(&log_path).unwrap();
        let opts = RenderOptions {
            color: false,
            fix_hints: false,
        };

        let terminal = append_log_terminal("TRACE-BASE\n".to_string(), Some(&report), &opts);
        assert!(terminal.starts_with("TRACE-BASE"), "{terminal}");
        assert!(terminal.contains("Slog2 log analysis"), "{terminal}");
        assert_eq!(
            append_log_terminal("BASE\n".to_string(), None, &opts),
            "BASE\n",
            "no log must leave the base text untouched"
        );

        let markdown = append_log_markdown("# Trace\n".to_string(), Some(&report), &opts);
        assert!(markdown.contains("Slog2 log analysis"), "{markdown}");

        let mut value = serde_json::json!({"file": "x.kev"});
        insert_log_analysis(&mut value, &report);
        let log_analysis = value.get("log_analysis").expect("log_analysis inserted");
        assert!(log_analysis.get("verdict").is_some(), "{log_analysis}");
        assert!(log_analysis.get("summary").is_some(), "{log_analysis}");
        assert_eq!(log_analysis["summary"]["entries"], 2);

        // Missing log file -> usage code 2; unparseable -> runtime code 1.
        // (.err() rather than .unwrap_err(): LogReport has no Debug.)
        assert_eq!(load_log_report(&dir.path().join("nope.txt")).err().unwrap(), 2);
        let garbage = dir.path().join("garbage.txt");
        std::fs::write(&garbage, "nothing parseable here\n").unwrap();
        assert_eq!(load_log_report(&garbage).err().unwrap(), 1);
    }

    #[test]
    fn sparkline_maps_heights_to_blocks() {
        let buckets: Vec<TimelineBucket> = (1..=8u8)
            .map(|h| TimelineBucket {
                index: (h - 1) as usize,
                count: 0,
                height: h,
            })
            .collect();
        assert_eq!(sparkline(&buckets), "▁▂▃▄▅▆▇█");
    }

    #[test]
    fn summary_json_and_terminal_rendering() {
        let parsed = sample_parsed();
        let summary = build_summary(&parsed, "trace-default-x.kev", 10);
        let value = summary_json(&summary);
        for field in [
            "file",
            "duration_ns",
            "duration_s",
            "total_events",
            "events_per_second",
            "cpu_count",
            "classes_seen",
            "top_event_types",
            "timeline_buckets",
            "per_cpu",
        ] {
            assert!(value.get(field).is_some(), "missing {field}");
        }
        assert_eq!(value["timeline_buckets"].as_array().unwrap().len(), 10);
        let terminal = render_summary_terminal(&summary);
        assert!(terminal.contains("QNX Kernel Trace Summary"), "{terminal}");
        assert!(terminal.contains("Event Type Breakdown"), "{terminal}");
        assert!(terminal.contains("RUNNING"), "{terminal}");
        let markdown = render_summary_markdown(&summary);
        assert!(markdown.contains("# QNX Kernel Trace Summary"), "{markdown}");
        assert!(markdown.contains("| Class | Type |"), "{markdown}");
    }

    #[test]
    fn check_rendering_annotations_and_json() {
        let parsed = sample_parsed();
        let report = run_checks(&parsed, "trace-default-x.kev");
        assert_eq!(report.verdict, TraceVerdict::Anomaly);
        let terminal = render_check_terminal(&report);
        assert!(terminal.contains("Verdict:  ANOMALY"), "{terminal}");
        assert!(terminal.contains("[TC-001]"), "{terminal}");
        assert!(terminal.contains("foundry analyze buildfile"), "{terminal}");
        assert!(terminal.contains("code=EPERM"), "{terminal}");
        let value = check_json(&report);
        assert_eq!(value["verdict"], "ANOMALY");
        assert_eq!(value["checks_run"], 6);
        let finding = &report.findings[0];
        let annotation = annotation_line(finding);
        assert!(annotation.starts_with("::error"), "{annotation}");
        assert!(annotation.contains("[TC-001]"), "{annotation}");
    }

    #[tokio::test]
    async fn capture_preflight_and_validation_exit_codes() {
        let ctx = test_ctx();
        // Unknown instance: preflight exit 2, no SSH attempted.
        let action = TraceAction::Capture(CaptureArgs {
            name: Some("definitely-not-there-xyz".to_string()),
            host: None,
            duration: None,
            events: Vec::new(),
            output_dir: None,
            remote_path: None,
            no_retrieve: false,
            traceprinter_path: None,
            format: None,
        });
        assert_eq!(run(Some(&action), &ctx).await.unwrap(), 2);
        fn base_capture_args() -> CaptureArgs {
            CaptureArgs {
                name: None,
                host: None,
                duration: None,
                events: Vec::new(),
                output_dir: None,
                remote_path: None,
                no_retrieve: false,
                traceprinter_path: None,
                format: None,
            }
        }
        // Bad duration: usage exit 2 before any target work.
        let action = TraceAction::Capture(CaptureArgs {
            duration: Some(0),
            ..base_capture_args()
        });
        assert_eq!(run(Some(&action), &ctx).await.unwrap(), 2);
        // Bad event class: usage exit 2.
        let action = TraceAction::Capture(CaptureArgs {
            events: vec!["BOGUS".to_string()],
            ..base_capture_args()
        });
        assert_eq!(run(Some(&action), &ctx).await.unwrap(), 2);
        // Bad --host shape: usage exit 2.
        let action = TraceAction::Capture(CaptureArgs {
            host: Some("no-at-sign".to_string()),
            ..base_capture_args()
        });
        assert_eq!(run(Some(&action), &ctx).await.unwrap(), 2);
    }

    #[tokio::test]
    async fn summary_missing_file_and_bad_format_exit_codes() {
        let ctx = test_ctx();
        let action = TraceAction::Summary(SummaryArgs {
            kev_file: PathBuf::from("definitely-not-there-xyz.kev"),
            format: None,
            top_n: None,
            log_file: None,
            traceprinter_path: None,
        });
        assert_eq!(run(Some(&action), &ctx).await.unwrap(), 2);
        let action = TraceAction::Summary(SummaryArgs {
            format: Some("html".to_string()),
            ..SummaryArgs {
                kev_file: PathBuf::from("x.kev"),
                format: None,
                top_n: None,
                log_file: None,
                traceprinter_path: None,
            }
        });
        assert_eq!(run(Some(&action), &ctx).await.unwrap(), 2);
        // check: missing file -> parse-failure code 3.
        let action = TraceAction::Check(CheckArgs {
            kev_file: PathBuf::from("definitely-not-there-xyz.kev"),
            format: None,
            ci: true,
            traceprinter_path: None,
        });
        assert_eq!(run(Some(&action), &ctx).await.unwrap(), 3);
    }
}
