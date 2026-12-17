//! `foundry trace` core (Phase 9, spec 9.1–9.7): tracelogger capture
//! orchestration over SSH/SCP, `traceprinter` resolution + streaming
//! invocation, the traceprinter line parser, the statistical summary
//! builder, and the TC-001..TC-006 anomaly checks with verdict
//! aggregation. Everything external sits behind the [`Runner`] /
//! [`SshExecutor`] seams, so tests script fake runners and synthetic
//! traceprinter output instead of needing a QNX target or SDP.
//!
//! The one deliberate gap: the spec asserts `.kev` files start with a
//! "known" 4-byte magic but never states the values, and no sample
//! `.kev` exists in this repo to derive them from. [`KEV_MAGIC`] is the
//! single place to set them once an SDP host provides real bytes; until
//! then files are checked for non-empty/≥4 bytes only and `traceprinter`
//! is the real validator.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{bail, Context, Result};
use serde::Serialize;

use crate::proc::{CommandSpec, ProcessOutput, Runner};
use crate::ssh::{shell_quote, SshExecutor};

/// Magic bytes of a QNX `.kev` file, once known from a real SDP sample.
/// `None` disables strict magic checking (see module docs).
pub const KEV_MAGIC: Option<[u8; 4]> = None;

/// Validates that `path` is plausibly a `.kev` file: readable, at
/// least 4 bytes, and — once [`KEV_MAGIC`] is known — carrying the
/// QNX kernel-event magic.
pub fn validate_kev_header(path: &Path) -> Result<()> {
    let mut file = std::fs::File::open(path)
        .with_context(|| format!("could not open {}", path.display()))?;
    let mut magic = [0u8; 4];
    match file.read_exact(&mut magic) {
        Ok(()) => {}
        Err(_) => bail!(
            "file '{}' is too small to be a QNX kernel event (.kev) file",
            path.display()
        ),
    }
    if let Some(expected) = KEV_MAGIC {
        if magic != expected {
            bail!(
                "file '{}' does not start with the QNX kernel event file magic bytes; \
                 it is not a valid .kev file",
                path.display()
            );
        }
    }
    Ok(())
}

/// The spec 9.3 "traceprinter not found" message (text-only house style).
pub fn traceprinter_not_found_message() -> String {
    "traceprinter not found.\n\n   \
     traceprinter is a QNX SDP host tool required to decode .kev files.\n   \
     It is included with QNX SDP 8.0 at: $QNX_HOST/usr/bin/traceprinter\n\n   \
     Run `foundry doctor` to check your QNX SDP installation.\n   \
     Or specify the path explicitly: --traceprinter-path /path/to/traceprinter"
        .to_string()
}

fn executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path).map_or(false, |m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn traceprinter_candidates() -> Vec<&'static str> {
    if cfg!(windows) {
        vec!["traceprinter.exe", "traceprinter.bat", "traceprinter.cmd", "traceprinter"]
    } else {
        vec!["traceprinter"]
    }
}

/// Resolves the `traceprinter` binary in spec order: explicit flag
/// (exclusive — a bad explicit path fails rather than falling through),
/// `$QNX_TRACEPRINTER`, `$QNX_HOST/usr/bin/traceprinter`, then PATH.
pub fn resolve_traceprinter(
    flag: Option<&Path>,
    env_traceprinter: Option<&str>,
    env_qnx_host: Option<&str>,
    path_var: Option<&OsStr>,
) -> Option<PathBuf> {
    if let Some(flag) = flag {
        return executable_file(flag).then(|| flag.to_path_buf());
    }
    if let Some(dir) = env_traceprinter.filter(|s| !s.is_empty()) {
        let path = PathBuf::from(dir);
        if executable_file(&path) {
            return Some(path);
        }
    }
    if let Some(host) = env_qnx_host.filter(|s| !s.is_empty()) {
        let bin = Path::new(host).join("usr").join("bin");
        for name in traceprinter_candidates() {
            let candidate = bin.join(name);
            if executable_file(&candidate) {
                return Some(candidate);
            }
        }
    }
    if let Some(path_var) = path_var {
        for dir in std::env::split_paths(path_var) {
            for name in traceprinter_candidates() {
                let candidate = dir.join(name);
                if executable_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// [`resolve_traceprinter`] reading the real environment.
pub fn resolve_traceprinter_env(flag: Option<&Path>) -> Option<PathBuf> {
    resolve_traceprinter(
        flag,
        std::env::var("QNX_TRACEPRINTER").ok().as_deref(),
        std::env::var("QNX_HOST").ok().as_deref(),
        std::env::var_os("PATH").as_deref(),
    )
}

/// Kernel event class (spec 9.1). `Unknown` covers traceprinter tokens
/// this build does not recognise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum TraceEventClass {
    /// Context switches, thread state transitions, CPU idle.
    Scheduler,
    /// Interrupt arrivals and handler completions.
    Interrupt,
    /// Process creation/destruction/exec.
    Process,
    /// System calls, timers, pulses.
    System,
    /// Kernel error events.
    Ker,
    /// Unrecognised class token from traceprinter.
    Unknown,
}

impl TraceEventClass {
    /// Canonical uppercase name used in reports.
    pub fn as_str(self) -> &'static str {
        match self {
            TraceEventClass::Scheduler => "SCHEDULER",
            TraceEventClass::Interrupt => "INTERRUPT",
            TraceEventClass::Process => "PROCESS",
            TraceEventClass::System => "SYSTEM",
            TraceEventClass::Ker => "KER",
            TraceEventClass::Unknown => "UNKNOWN",
        }
    }

    /// Maps a traceprinter class token (`SCHED`, `INTR`, …) to a class.
    pub fn from_printer_token(token: &str) -> Self {
        match token.to_ascii_uppercase().as_str() {
            "SCHED" | "SCHEDULER" => TraceEventClass::Scheduler,
            "INTR" | "INTERRUPT" => TraceEventClass::Interrupt,
            "PROC" | "PROCESS" => TraceEventClass::Process,
            "SYSTEM" | "SYS" => TraceEventClass::System,
            "KER" | "KERNEL" => TraceEventClass::Ker,
            _ => TraceEventClass::Unknown,
        }
    }
}

/// Parses a `--events` class name (canonical or short alias, any case).
pub fn parse_event_class_name(name: &str) -> Option<TraceEventClass> {
    let class = TraceEventClass::from_printer_token(name);
    (class != TraceEventClass::Unknown).then_some(class)
}

/// Event type within a class. Known names map to variants; anything
/// else collapses to `UnknownInClass` per spec 9.3.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TraceEventType {
    Running,
    Wait,
    Dead,
    Idle,
    HandlerEnter,
    HandlerExit,
    Entry,
    Exit,
    Error,
    Fault,
    Violation,
    CapabilityViolation,
    CallEntry,
    CallExit,
    UnknownInClass(TraceEventClass),
}

impl TraceEventType {
    /// Maps a traceprinter type token to a type within `class`.
    pub fn from_printer_token(token: &str, class: TraceEventClass) -> Self {
        match token.to_ascii_uppercase().as_str() {
            "RUNNING" => TraceEventType::Running,
            "WAIT" => TraceEventType::Wait,
            "DEAD" => TraceEventType::Dead,
            "IDLE" => TraceEventType::Idle,
            "HANDLER_ENTER" => TraceEventType::HandlerEnter,
            "HANDLER_EXIT" => TraceEventType::HandlerExit,
            "ENTRY" => TraceEventType::Entry,
            "EXIT" => TraceEventType::Exit,
            "ERROR" => TraceEventType::Error,
            "FAULT" => TraceEventType::Fault,
            "VIOLATION" => TraceEventType::Violation,
            "CAPABILITY_VIOLATION" => TraceEventType::CapabilityViolation,
            "CALL_ENTRY" => TraceEventType::CallEntry,
            "CALL_EXIT" => TraceEventType::CallExit,
            _ => TraceEventType::UnknownInClass(class),
        }
    }

    /// Display token used in reports (`RUNNING`, `UNKNOWN_IN_SCHEDULER`, …).
    pub fn token(&self) -> String {
        match self {
            TraceEventType::Running => "RUNNING",
            TraceEventType::Wait => "WAIT",
            TraceEventType::Dead => "DEAD",
            TraceEventType::Idle => "IDLE",
            TraceEventType::HandlerEnter => "HANDLER_ENTER",
            TraceEventType::HandlerExit => "HANDLER_EXIT",
            TraceEventType::Entry => "ENTRY",
            TraceEventType::Exit => "EXIT",
            TraceEventType::Error => "ERROR",
            TraceEventType::Fault => "FAULT",
            TraceEventType::Violation => "VIOLATION",
            TraceEventType::CapabilityViolation => "CAPABILITY_VIOLATION",
            TraceEventType::CallEntry => "CALL_ENTRY",
            TraceEventType::CallExit => "CALL_EXIT",
            TraceEventType::UnknownInClass(class) => {
                return format!("UNKNOWN_IN_{}", class.as_str());
            }
        }
        .to_string()
    }
}

impl Serialize for TraceEventType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.token())
    }
}

/// One parsed traceprinter event line (spec 9.3).
#[derive(Debug, Clone, PartialEq)]
pub struct TraceEvent {
    pub timestamp_ns: u64,
    pub cpu_id: u8,
    pub event_class: TraceEventClass,
    pub event_type: TraceEventType,
    pub payload_raw: String,
}

/// Result of parsing a whole traceprinter stream.
#[derive(Debug, Clone, Default)]
pub struct ParsedTrace {
    pub events: Vec<TraceEvent>,
    pub header_start_ns: Option<u64>,
    pub header_end_ns: Option<u64>,
    pub header_cpu_count: Option<u32>,
    pub version: Option<String>,
    /// Lines that looked like events but failed to parse.
    pub malformed_lines: usize,
    /// Non-header candidate lines (parsed events + malformed).
    pub candidate_lines: usize,
}

impl ParsedTrace {
    pub fn session_start_ns(&self) -> u64 {
        match (self.header_start_ns, self.events.first()) {
            (Some(start), _) => start,
            (None, Some(first)) => first.timestamp_ns,
            (None, None) => 0,
        }
    }

    pub fn session_end_ns(&self) -> u64 {
        match (self.header_end_ns, self.events.last()) {
            (Some(end), _) => end,
            (None, Some(last)) => last.timestamp_ns,
            (None, None) => self.session_start_ns(),
        }
    }

    pub fn duration_ns(&self) -> u64 {
        self.session_end_ns()
            .saturating_sub(self.session_start_ns())
    }

    pub fn duration_s(&self) -> f64 {
        self.duration_ns() as f64 / 1_000_000_000.0
    }

    /// True when the header carried no end timestamp (capture killed
    /// before flush) — used by TC-002 severity.
    pub fn truncated(&self) -> bool {
        self.header_end_ns.is_none()
    }

    pub fn malformed_pct(&self) -> f64 {
        if self.candidate_lines == 0 {
            0.0
        } else {
            self.malformed_lines as f64 / self.candidate_lines as f64 * 100.0
        }
    }

    /// Spec 9.3 warning when >5% of candidate lines are malformed.
    pub fn parse_warning(&self) -> Option<String> {
        if self.malformed_pct() > 5.0 {
            Some(format!(
                "traceprinter output contains {:.1}% malformed lines — results may be incomplete",
                self.malformed_pct()
            ))
        } else {
            None
        }
    }

    /// Distinct CPU ids seen, ascending.
    pub fn cpu_ids(&self) -> Vec<u8> {
        self.events
            .iter()
            .map(|e| e.cpu_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

fn parse_event_line(line: &str) -> Option<TraceEvent> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if fields.len() < 4 {
        return None;
    }
    let timestamp_ns: u64 = fields[0].parse().ok()?;
    let cpu_id: u32 = fields[1].parse().ok()?;
    if cpu_id > u32::from(u8::MAX) {
        return None;
    }
    let event_class = TraceEventClass::from_printer_token(fields[2]);
    let event_type = TraceEventType::from_printer_token(fields[3], event_class);
    Some(TraceEvent {
        timestamp_ns,
        cpu_id: cpu_id as u8,
        event_class,
        event_type,
        payload_raw: fields[4..].join(" "),
    })
}

/// Streaming line parser (spec 9.3 state machine): header metadata
/// until the first event line, then events; blank/separator/`#` lines
/// are skipped, unparseable candidate lines counted malformed.
#[derive(Debug, Default)]
pub struct TraceLineParser {
    parsed: ParsedTrace,
    in_events: bool,
}

impl TraceLineParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed_line(&mut self, line: &str) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.chars().all(|c| c == '-') {
            return;
        }
        if let Some(rest) = trimmed.strip_prefix('#') {
            if !self.in_events {
                self.parse_header(rest.trim());
            }
            return;
        }
        self.parsed.candidate_lines += 1;
        match parse_event_line(trimmed) {
            Some(event) => {
                self.in_events = true;
                self.parsed.events.push(event);
            }
            None => self.parsed.malformed_lines += 1,
        }
    }

    fn parse_header(&mut self, text: &str) {
        let Some((key, value)) = text.split_once(':') else {
            return;
        };
        let value = value.trim();
        match key.trim() {
            "start" => self.parsed.header_start_ns = value.parse().ok(),
            "end" => self.parsed.header_end_ns = value.parse().ok(),
            "cpus" => self.parsed.header_cpu_count = value.parse().ok(),
            "version" => self.parsed.version = Some(value.to_string()),
            _ => {}
        }
    }

    pub fn finish(self) -> ParsedTrace {
        self.parsed
    }
}

/// Parses complete traceprinter output text (tests, small files).
pub fn parse_traceprinter_output(text: &str) -> ParsedTrace {
    let mut parser = TraceLineParser::new();
    for line in text.lines() {
        parser.feed_line(line);
    }
    parser.finish()
}

/// `.kev` size above which summary/check emit the spec 9.9 advisory.
pub const LARGE_KEV_ADVISORY_BYTES: u64 = 50 * 1024 * 1024;

/// Spec 9.9 file-size advisory: `Some(message)` when `bytes` exceeds
/// 50MB, `None` otherwise. Pure; the caller decides when to print it.
pub fn large_file_advisory(bytes: u64) -> Option<String> {
    if bytes > LARGE_KEV_ADVISORY_BYTES {
        Some(format!(
            "Large trace file detected ({:.1} MB). Analysis may take 30+ seconds. \
             For faster checks, use shorter capture durations (--duration 10).",
            bytes as f64 / 1_048_576.0
        ))
    } else {
        None
    }
}

/// Runs `traceprinter -l <kev>` through the Runner seam, streaming
/// stdout lines into the parser. Header-validates the `.kev` first.
pub async fn load_parsed_trace(
    runner: &Arc<dyn Runner>,
    traceprinter: &Path,
    kev: &Path,
) -> Result<ParsedTrace> {
    load_parsed_trace_with_progress(runner, traceprinter, kev, None).await
}

/// Like [`load_parsed_trace`], but invokes `on_stdout_bytes` with the
/// cumulative traceprinter stdout byte count as lines stream in (spec
/// 9.9 throughput proxy: stdout bytes vs the known `.kev` size). The
/// count is approximate — each line contributes `len + 1` for its
/// newline, and `\r` line endings are not reconstructed.
pub async fn load_parsed_trace_with_progress(
    runner: &Arc<dyn Runner>,
    traceprinter: &Path,
    kev: &Path,
    on_stdout_bytes: Option<Arc<dyn Fn(u64) + Send + Sync>>,
) -> Result<ParsedTrace> {
    validate_kev_header(kev)?;
    let spec = CommandSpec::new(traceprinter).arg("-l").arg_path(kev);
    let parser = Arc::new(Mutex::new(TraceLineParser::new()));
    let stderr_lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let stdout_bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let parser_sink = Arc::clone(&parser);
    let stderr_sink = Arc::clone(&stderr_lines);
    let bytes_sink = Arc::clone(&stdout_bytes);
    let mut sink = move |is_stderr: bool, line: &str| {
        if is_stderr {
            stderr_sink.lock().unwrap().push(line.to_string());
        } else {
            parser_sink.lock().unwrap().feed_line(line);
            let total = bytes_sink.fetch_add(
                line.len() as u64 + 1,
                std::sync::atomic::Ordering::Relaxed,
            ) + line.len() as u64
                + 1;
            if let Some(callback) = &on_stdout_bytes {
                callback(total);
            }
        }
    };
    let out = runner.run_streaming_tagged(&spec, &mut sink).await?;
    if !out.success() {
        let tail = stderr_lines.lock().unwrap().join("\n");
        bail!(
            "traceprinter failed on '{}' (exit {}): {}",
            kev.display(),
            out.exit_label(),
            tail.trim()
        );
    }
    let mut guard = parser.lock().unwrap();
    let taken = std::mem::take(&mut *guard);
    drop(guard);
    Ok(taken.finish())
}

/// Session-scoped verdict cache written by `trace check` on
/// completion and read by the Phase 10 dashboard Build Results
/// panel (spec 9.8). A single JSON file (`trace-verdict.json`) in
/// the foundry state dir, overwritten on every successful check.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TraceVerdictCache {
    pub kev_file: String,
    pub verdict: TraceVerdict,
    pub checked_at_utc: String,
    pub duration_s: f64,
    pub total_events: u64,
    pub warning_count: usize,
    pub anomaly_count: usize,
}

impl TraceVerdictCache {
    /// Builds the cache entry for a completed check report.
    pub fn from_report(report: &TraceCheckReport, checked_at_utc: String) -> Self {
        Self {
            kev_file: report.file.clone(),
            verdict: report.verdict,
            checked_at_utc,
            duration_s: report.duration_s,
            total_events: report.total_events,
            warning_count: report
                .findings
                .iter()
                .filter(|f| f.severity == Severity::Warning)
                .count(),
            anomaly_count: report
                .findings
                .iter()
                .filter(|f| f.severity == Severity::Anomaly)
                .count(),
        }
    }
}

/// Default verdict-cache path: `trace-verdict.json` in the foundry
/// state dir (beside `instances/`).
pub fn verdict_cache_path() -> PathBuf {
    crate::qemu::foundry_state_dir().join("trace-verdict.json")
}

/// Writes (overwriting) the verdict cache for `report` into `dir`
/// as `trace-verdict.json`, creating `dir` if needed. Returns the
/// written path. The entry is timestamped with the current UTC time.
pub fn store_verdict_cache(dir: &Path, report: &TraceCheckReport) -> Result<PathBuf> {
    let cache = TraceVerdictCache::from_report(report, iso_now());
    std::fs::create_dir_all(dir)?;
    let path = dir.join("trace-verdict.json");
    let text = serde_json::to_string_pretty(&cache)?;
    std::fs::write(&path, text)?;
    Ok(path)
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// One timeline bucket: count plus 1–8 sparkline height (spec 9.4).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineBucket {
    pub index: usize,
    pub count: u64,
    pub height: u8,
}

/// One row of the top-N event-type breakdown.
#[derive(Debug, Clone, PartialEq)]
pub struct TopEventType {
    pub class: TraceEventClass,
    pub event_type: String,
    pub count: u64,
    pub pct: f64,
}

/// One per-CPU distribution row.
#[derive(Debug, Clone, PartialEq)]
pub struct PerCpu {
    pub cpu_id: u8,
    pub count: u64,
    pub pct: f64,
}

/// Statistical summary of a trace (spec 9.4). Rendering (terminal /
/// markdown / JSON shapes) lives in the CLI; this is the data.
#[derive(Debug, Clone)]
pub struct TraceSummary {
    pub file: String,
    pub duration_ns: u64,
    pub duration_s: f64,
    pub total_events: u64,
    pub events_per_second: f64,
    pub cpu_count: usize,
    pub cpu_ids: Vec<u8>,
    pub classes_seen: Vec<TraceEventClass>,
    pub malformed_lines: usize,
    pub malformed_pct: f64,
    pub parse_warning: Option<String>,
    pub top_event_types: Vec<TopEventType>,
    pub timeline_buckets: Vec<TimelineBucket>,
    pub per_cpu: Vec<PerCpu>,
    pub session_start_ns: u64,
    pub session_end_ns: u64,
}

/// Builds the spec 9.4 summary structures in one pass.
pub fn build_summary(parsed: &ParsedTrace, file: &str, top_n: usize) -> TraceSummary {
    let total = parsed.events.len() as u64;
    let mut counts: BTreeMap<(TraceEventClass, String), u64> = BTreeMap::new();
    let mut per_cpu_counts: BTreeMap<u8, u64> = BTreeMap::new();
    let mut classes: BTreeSet<TraceEventClass> = BTreeSet::new();
    for event in &parsed.events {
        *counts
            .entry((event.event_class, event.event_type.token()))
            .or_insert(0) += 1;
        *per_cpu_counts.entry(event.cpu_id).or_insert(0) += 1;
        classes.insert(event.event_class);
    }
    let pct_of = |count: u64| {
        if total == 0 {
            0.0
        } else {
            round1(count as f64 / total as f64 * 100.0)
        }
    };
    let mut ranked: Vec<TopEventType> = counts
        .into_iter()
        .map(|((class, event_type), count)| TopEventType {
            class,
            event_type,
            count,
            pct: pct_of(count),
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.class.as_str().cmp(b.class.as_str()))
            .then_with(|| a.event_type.cmp(&b.event_type))
    });
    ranked.truncate(top_n);

    let start = parsed.session_start_ns();
    let end = parsed.session_end_ns();
    let duration_ns = end.saturating_sub(start);
    let width = if duration_ns == 0 {
        0
    } else {
        duration_ns.div_ceil(10)
    };
    let mut bucket_counts = [0u64; 10];
    for event in &parsed.events {
        let index = if width == 0 {
            0
        } else {
            ((event.timestamp_ns.saturating_sub(start) / width) as usize).min(9)
        };
        bucket_counts[index] += 1;
    }
    let max_count = bucket_counts.iter().copied().max().unwrap_or(0);
    let timeline_buckets: Vec<TimelineBucket> = bucket_counts
        .iter()
        .enumerate()
        .map(|(index, &count)| {
            let height = if max_count == 0 {
                1
            } else {
                (1.0 + (count as f64 / max_count as f64 * 7.0).round()).clamp(1.0, 8.0) as u8
            };
            TimelineBucket {
                index,
                count,
                height,
            }
        })
        .collect();

    let per_cpu: Vec<PerCpu> = per_cpu_counts
        .into_iter()
        .map(|(cpu_id, count)| PerCpu {
            cpu_id,
            count,
            pct: pct_of(count),
        })
        .collect();
    let cpu_ids: Vec<u8> = per_cpu.iter().map(|c| c.cpu_id).collect();
    let duration_s = duration_ns as f64 / 1_000_000_000.0;
    TraceSummary {
        file: file.to_string(),
        duration_ns,
        duration_s,
        total_events: total,
        events_per_second: if duration_s > 0.0 {
            (total as f64 / duration_s * 1000.0).round() / 1000.0
        } else {
            0.0
        },
        cpu_count: cpu_ids.len(),
        cpu_ids,
        classes_seen: classes.into_iter().collect(),
        malformed_lines: parsed.malformed_lines,
        malformed_pct: round1(parsed.malformed_pct()),
        parse_warning: parsed.parse_warning(),
        top_event_types: ranked,
        timeline_buckets,
        per_cpu,
        session_start_ns: start,
        session_end_ns: end,
    }
}

/// Check severity (spec 9.5/9.6). `Info` findings never raise the verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Severity {
    Info,
    Warning,
    Anomaly,
}

/// Final verdict (spec 9.6): highest severity among findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum TraceVerdict {
    Normal,
    Warning,
    Anomaly,
}

/// One triggered check (spec 9.7 JSON finding shape).
#[derive(Debug, Clone)]
pub struct CheckFinding {
    pub check_id: String,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub threshold_value: Option<f64>,
    pub observed_value: Option<f64>,
    pub unit: Option<String>,
    /// Raw event lines for evidence (TC-001 payloads).
    pub events: Vec<String>,
}

/// One check that ran without a finding.
#[derive(Debug, Clone)]
pub struct PassedCheck {
    pub check_id: String,
    pub title: String,
    pub detail: String,
}

/// Full check report (spec 9.6/9.7 data; rendering in the CLI).
#[derive(Debug, Clone)]
pub struct TraceCheckReport {
    pub file: String,
    pub duration_s: f64,
    pub total_events: u64,
    pub checks_run: usize,
    pub verdict: TraceVerdict,
    pub findings: Vec<CheckFinding>,
    pub passed_checks: Vec<PassedCheck>,
}

fn count_where(parsed: &ParsedTrace, pred: impl Fn(&TraceEvent) -> bool) -> u64 {
    parsed.events.iter().filter(|e| pred(e)).count() as u64
}

fn is_running(e: &TraceEvent) -> bool {
    e.event_class == TraceEventClass::Scheduler && e.event_type == TraceEventType::Running
}
fn is_wait(e: &TraceEvent) -> bool {
    e.event_class == TraceEventClass::Scheduler && e.event_type == TraceEventType::Wait
}

fn fmt_duration_ns(ns: u64) -> String {
    if ns >= 1_000_000 {
        format!("{:.2}ms", ns as f64 / 1_000_000.0)
    } else {
        format!("{}µs", ns / 1_000)
    }
}

/// Extracts `duration=<ns>` from an INTERRUPT HANDLER_EXIT payload.
fn handler_duration_ns(payload: &str) -> Option<u64> {
    for token in payload.split_whitespace() {
        if let Some(rest) = token.strip_prefix("duration=") {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() {
                return digits.parse().ok();
            }
        }
    }
    None
}

/// Runs the six spec 9.5 checks and aggregates the verdict (9.6).
pub fn run_checks(parsed: &ParsedTrace, file: &str) -> TraceCheckReport {
    let duration_s = parsed.duration_s();
    let mut findings: Vec<CheckFinding> = Vec::new();
    let mut passed: Vec<PassedCheck> = Vec::new();

    // TC-001: kernel error events.
    let ker_errors: Vec<&TraceEvent> = parsed
        .events
        .iter()
        .filter(|e| {
            e.event_class == TraceEventClass::Ker
                && matches!(
                    e.event_type,
                    TraceEventType::Error
                        | TraceEventType::Fault
                        | TraceEventType::Violation
                        | TraceEventType::CapabilityViolation
                )
        })
        .collect();
    if ker_errors.is_empty() {
        passed.push(PassedCheck {
            check_id: "TC-001".into(),
            title: "Kernel error events".into(),
            detail: "None detected".into(),
        });
    } else {
        let mut detail = format!(
            "{} kernel error event(s) found. Kernel errors indicate permission \
             violations, capability failures, or memory protection faults. These \
             are always significant in a QNX Neutrino system.",
            ker_errors.len()
        );
        detail.push_str("\nLikely cause: process attempting an operation it lacks \
                         the ability for. Check its ability declarations in the \
                         buildfile (run: foundry analyze buildfile).");
        findings.push(CheckFinding {
            check_id: "TC-001".into(),
            severity: Severity::Anomaly,
            title: "Kernel error events detected".into(),
            detail,
            threshold_value: Some(0.0),
            observed_value: Some(ker_errors.len() as f64),
            unit: Some("events".into()),
            events: ker_errors
                .iter()
                .map(|e| {
                    format!(
                        "{} CPU{} KER {} {}",
                        e.timestamp_ns,
                        e.cpu_id,
                        e.event_type.token(),
                        e.payload_raw
                    )
                })
                .collect(),
        });
    }

    // TC-002: unmatched interrupt handlers.
    let mut outstanding: BTreeMap<u8, i64> = BTreeMap::new();
    let mut extra_exits: BTreeMap<u8, i64> = BTreeMap::new();
    for event in &parsed.events {
        if event.event_class != TraceEventClass::Interrupt {
            continue;
        }
        match event.event_type {
            TraceEventType::HandlerEnter => *outstanding.entry(event.cpu_id).or_insert(0) += 1,
            TraceEventType::HandlerExit => {
                let slot = outstanding.entry(event.cpu_id).or_insert(0);
                if *slot > 0 {
                    *slot -= 1;
                } else {
                    *extra_exits.entry(event.cpu_id).or_insert(0) += 1;
                }
            }
            _ => {}
        }
    }
    let unmatched: i64 = outstanding.values().sum();
    let extra: i64 = extra_exits.values().sum();
    let matched = count_where(parsed, |e| {
        e.event_class == TraceEventClass::Interrupt
            && e.event_type == TraceEventType::HandlerExit
    }) as i64
        - extra;
    if unmatched > 0 && !parsed.truncated() {
        findings.push(CheckFinding {
            check_id: "TC-002".into(),
            severity: Severity::Anomaly,
            title: "Unmatched interrupt handler entries".into(),
            detail: format!(
                "{unmatched} interrupt handler(s) entered without a corresponding \
                 exit — indicates a handler that never returned."
            ),
            threshold_value: Some(0.0),
            observed_value: Some(unmatched as f64),
            unit: Some("handlers".into()),
            events: Vec::new(),
        });
    } else if unmatched > 0 {
        findings.push(CheckFinding {
            check_id: "TC-002".into(),
            severity: Severity::Warning,
            title: "Unmatched interrupt handler entries".into(),
            detail: format!(
                "{unmatched} unmatched interrupt handler entries, but the trace \
                 appears truncated — this may be an artifact of capture \
                 termination rather than a real anomaly."
            ),
            threshold_value: Some(0.0),
            observed_value: Some(unmatched as f64),
            unit: Some("handlers".into()),
            events: Vec::new(),
        });
    } else if extra > 0 {
        findings.push(CheckFinding {
            check_id: "TC-002".into(),
            severity: Severity::Warning,
            title: "Extra interrupt handler exits".into(),
            detail: format!(
                "{extra} extra interrupt exit(s) without matching entries — \
                 trace may have started mid-session."
            ),
            threshold_value: Some(0.0),
            observed_value: Some(extra as f64),
            unit: Some("handlers".into()),
            events: Vec::new(),
        });
    } else {
        passed.push(PassedCheck {
            check_id: "TC-002".into(),
            title: "Interrupt handler match".into(),
            detail: format!("All {matched} entries matched"),
        });
    }

    // TC-003: CPU utilization imbalance (RUNNING share).
    let mut running_per_cpu: BTreeMap<u8, u64> = BTreeMap::new();
    for event in &parsed.events {
        if is_running(event) {
            *running_per_cpu.entry(event.cpu_id).or_insert(0) += 1;
        }
    }
    if running_per_cpu.len() <= 1 {
        passed.push(PassedCheck {
            check_id: "TC-003".into(),
            title: "CPU utilization balance".into(),
            detail: "Only one CPU with RUNNING events — check skipped".into(),
        });
    } else {
        let total_running: u64 = running_per_cpu.values().sum();
        let busy = running_per_cpu.iter().max_by_key(|(_, c)| *c).unwrap();
        let idle = running_per_cpu.iter().min_by_key(|(_, c)| *c).unwrap();
        let pct = |c: u64| c as f64 / total_running as f64 * 100.0;
        let (max_pct, min_pct) = (pct(*busy.1), pct(*idle.1));
        let ratio = max_pct / min_pct.max(1.0);
        if ratio >= 5.0 {
            let severity = if ratio >= 10.0 {
                Severity::Anomaly
            } else {
                Severity::Warning
            };
            findings.push(CheckFinding {
                check_id: "TC-003".into(),
                severity,
                title: "CPU utilization imbalance detected".into(),
                detail: format!(
                    "CPU {} has {:.1}% of scheduler RUNNING events vs CPU {} at \
                     {:.1}% (imbalance ratio {:.1}x). This may indicate CPU \
                     affinity pinning causing uneven load distribution, or all \
                     interrupt-driven work being processed on a single core.",
                    busy.0, max_pct, idle.0, min_pct, ratio
                ),
                threshold_value: Some(5.0),
                observed_value: Some(round1(ratio)),
                unit: Some("ratio".into()),
                events: Vec::new(),
            });
        } else {
            passed.push(PassedCheck {
                check_id: "TC-003".into(),
                title: "CPU utilization balance".into(),
                detail: format!(
                    "Max {:.1}%, min {:.1}% (ratio {:.1}x)",
                    max_pct,
                    min_pct,
                    ratio
                ),
            });
        }
    }

    // TC-004: scheduler event rate.
    let running_total = count_where(parsed, is_running);
    let wait_total = count_where(parsed, is_wait);
    let switch_rate = if duration_s > 0.0 {
        (running_total + wait_total) as f64 / duration_s
    } else {
        0.0
    };
    if switch_rate > 200_000.0 || switch_rate > 50_000.0 {
        let severity = if switch_rate > 200_000.0 {
            Severity::Anomaly
        } else {
            Severity::Warning
        };
        let threshold = if severity == Severity::Anomaly {
            200_000.0
        } else {
            50_000.0
        };
        findings.push(CheckFinding {
            check_id: "TC-004".into(),
            severity,
            title: "High context switch rate".into(),
            detail: format!(
                "Extremely high context switch rate: {} switches/second. Normal \
                 real-time QNX systems operate below 10,000/second. Investigate \
                 for busy-wait loops, over-yielding patterns, or unintended \
                 high-frequency timers.",
                switch_rate.round() as u64
            ),
            threshold_value: Some(threshold),
            observed_value: Some(switch_rate.round()),
            unit: Some("switches/second".into()),
            events: Vec::new(),
        });
    } else if running_total == 0 && duration_s > 2.0 {
        findings.push(CheckFinding {
            check_id: "TC-004".into(),
            severity: Severity::Warning,
            title: "No scheduler activity".into(),
            detail: format!(
                "No SCHEDULER RUNNING events in a {duration_s:.1}-second trace. \
                 The system may have been idle or scheduler tracing was not \
                 captured correctly."
            ),
            threshold_value: Some(1.0),
            observed_value: Some(0.0),
            unit: Some("events".into()),
            events: Vec::new(),
        });
    } else {
        passed.push(PassedCheck {
            check_id: "TC-004".into(),
            title: "Context switch rate".into(),
            detail: format!("{} switches/second", switch_rate.round() as u64),
        });
    }

    // TC-005: interrupt rate.
    let handler_enters = count_where(parsed, |e| {
        e.event_class == TraceEventClass::Interrupt
            && e.event_type == TraceEventType::HandlerEnter
    });
    let intr_rate = if duration_s > 0.0 {
        handler_enters as f64 / duration_s
    } else {
        0.0
    };
    if intr_rate > 1_000_000.0 || intr_rate > 100_000.0 {
        let severity = if intr_rate > 1_000_000.0 {
            Severity::Anomaly
        } else {
            Severity::Warning
        };
        let threshold = if severity == Severity::Anomaly {
            1_000_000.0
        } else {
            100_000.0
        };
        findings.push(CheckFinding {
            check_id: "TC-005".into(),
            severity,
            title: "High interrupt rate".into(),
            detail: format!(
                "Interrupt rate {} interrupts/second exceeds the {} threshold — \
                 indicates an interrupt storm or a misconfigured interrupt \
                 source firing continuously.",
                intr_rate.round() as u64,
                threshold as u64
            ),
            threshold_value: Some(threshold),
            observed_value: Some(intr_rate.round()),
            unit: Some("interrupts/second".into()),
            events: Vec::new(),
        });
    } else if handler_enters == 0 {
        passed.push(PassedCheck {
            check_id: "TC-005".into(),
            title: "Interrupt rate".into(),
            detail: "No interrupts observed. Expected for a purely computational \
                     workload; unexpected for a networked or I/O-active system."
                .into(),
        });
    } else {
        passed.push(PassedCheck {
            check_id: "TC-005".into(),
            title: "Interrupt rate".into(),
            detail: format!("{}/second (within normal range)", intr_rate.round() as u64),
        });
    }

    // TC-006: handler duration anomaly.
    let mut durations: Vec<u64> = parsed
        .events
        .iter()
        .filter(|e| {
            e.event_class == TraceEventClass::Interrupt
                && e.event_type == TraceEventType::HandlerExit
        })
        .filter_map(|e| handler_duration_ns(&e.payload_raw))
        .collect();
    if durations.is_empty() {
        passed.push(PassedCheck {
            check_id: "TC-006".into(),
            title: "Handler duration".into(),
            detail: "Handler duration data unavailable — traceprinter payload \
                     format unrecognized."
                .into(),
        });
    } else {
        durations.sort_unstable();
        let max_handler_ns = *durations.last().unwrap();
        let p99_index = (((durations.len() as f64) * 0.99).ceil() as usize)
            .saturating_sub(1)
            .min(durations.len() - 1);
        let p99_handler_ns = durations[p99_index];
        let long_count = durations.iter().filter(|d| **d > 1_000_000).count();
        if max_handler_ns > 10_000_000 || long_count > 0 {
            let severity = if max_handler_ns > 10_000_000 {
                Severity::Anomaly
            } else {
                Severity::Warning
            };
            findings.push(CheckFinding {
                check_id: "TC-006".into(),
                severity,
                title: "Long interrupt handler duration detected".into(),
                detail: format!(
                    "Max: {}, P99: {}. {} handler(s) exceeded 1ms. Long \
                     interrupt handlers cause scheduling latency for all \
                     threads with priority below the handler's effective \
                     priority.",
                    fmt_duration_ns(max_handler_ns),
                    fmt_duration_ns(p99_handler_ns),
                    long_count
                ),
                threshold_value: Some(1_000_000.0),
                observed_value: Some(max_handler_ns as f64),
                unit: Some("ns".into()),
                events: Vec::new(),
            });
        } else {
            passed.push(PassedCheck {
                check_id: "TC-006".into(),
                title: "Handler duration".into(),
                detail: format!(
                    "Max {}, P99 {} (within normal range)",
                    fmt_duration_ns(max_handler_ns),
                    fmt_duration_ns(p99_handler_ns)
                ),
            });
        }
    }

    let verdict = if findings.iter().any(|f| f.severity == Severity::Anomaly) {
        TraceVerdict::Anomaly
    } else if findings.iter().any(|f| f.severity == Severity::Warning) {
        TraceVerdict::Warning
    } else {
        TraceVerdict::Normal
    };
    TraceCheckReport {
        file: file.to_string(),
        duration_s,
        total_events: parsed.events.len() as u64,
        checks_run: 6,
        verdict,
        findings,
        passed_checks: passed,
    }
}

/// Event classes enabled by default (spec 9.1): SCHEDULER + INTERRUPT + KER.
pub fn default_event_classes() -> Vec<TraceEventClass> {
    vec![
        TraceEventClass::Scheduler,
        TraceEventClass::Interrupt,
        TraceEventClass::Ker,
    ]
}

/// Tracelogger `-E` flag token for a class (SDP 8.0 mapping).
pub fn event_flag(class: TraceEventClass) -> Option<&'static str> {
    match class {
        TraceEventClass::Scheduler => Some("sched"),
        TraceEventClass::Interrupt => Some("intr"),
        TraceEventClass::Process => Some("proc"),
        TraceEventClass::System => Some("system"),
        TraceEventClass::Ker => Some("ker"),
        TraceEventClass::Unknown => None,
    }
}

/// Ring buffer size in KB: `max(512, duration_seconds × 128)` (spec 9.2).
pub fn buffer_size_kb(duration_secs: u64) -> u64 {
    duration_secs.saturating_mul(128).max(512)
}

/// Builds the remote `tracelogger` command line (spec 9.2 Stage 3).
pub fn tracelogger_command(
    remote_path: &str,
    classes: &[TraceEventClass],
    duration_secs: u64,
) -> String {
    let mut command = format!(
        "tracelogger -f {} -s {}",
        shell_quote(remote_path),
        buffer_size_kb(duration_secs)
    );
    for class in classes {
        if let Some(flag) = event_flag(*class) {
            command.push_str(&format!(" -E {flag}"));
        }
    }
    command.push_str(&format!(" -S {}", duration_secs.saturating_mul(1000)));
    command
}

/// Auto-generated local filename: `trace-<instance>-<YYYYMMDD-HHMMSS>.kev`
/// with the capture-start time in UTC (spec 9.2 Stage 4).
pub fn capture_local_filename(instance: &str, start_utc: &str) -> String {
    let stamp: String = start_utc
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(14)
        .collect();
    format!("trace-{instance}-{stamp}.kev")
}

/// Explicit `--host user@host[:port]` target (spec 9.0/9.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplicitTarget {
    pub user: String,
    pub host: String,
    pub port: u16,
}

impl ExplicitTarget {
    /// `user@host:port` label for reports.
    pub fn label(&self) -> String {
        format!("{}@{}:{}", self.user, self.host, self.port)
    }
}

/// Parses `--host <user@host[:port]>` (default port 22).
pub fn parse_host_arg(value: &str) -> Result<ExplicitTarget> {
    let invalid = || {
        anyhow::anyhow!("invalid --host '{value}': expected user@host[:port]")
    };
    let (user, rest) = value.split_once('@').ok_or_else(invalid)?;
    if user.is_empty() || rest.is_empty() || rest.contains('@') {
        return Err(invalid());
    }
    let (host, port) = if let Some(stripped) = rest.strip_prefix('[') {
        let Some((inside, tail)) = stripped.split_once(']') else {
            return Err(invalid());
        };
        let port = if tail.is_empty() {
            22
        } else if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>().map_err(|_| invalid())?
        } else {
            return Err(invalid());
        };
        (inside.to_string(), port)
    } else if let Some((h, p)) = rest.rsplit_once(':') {
        if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
            return Err(invalid());
        }
        (h.to_string(), p.parse::<u16>().map_err(|_| invalid())?)
    } else {
        (rest.to_string(), 22)
    };
    if host.is_empty() || port == 0 || host.chars().any(|c| c.is_whitespace()) {
        return Err(invalid());
    }
    Ok(ExplicitTarget {
        user: user.to_string(),
        host,
        port,
    })
}

fn explicit_ssh_spec(target: &ExplicitTarget, command: &str, timeout: Option<u64>) -> CommandSpec {
    let mut spec = CommandSpec::new("ssh")
        .args([
            "-o",
            "StrictHostKeyChecking=no",
            "-o",
            "UserKnownHostsFile=/dev/null",
            "-o",
            "LogLevel=ERROR",
            "-o",
            "ConnectTimeout=5",
            "-p",
            &target.port.to_string(),
        ])
        .arg(format!("{}@{}", target.user, target.host))
        .arg(command);
    if let Some(secs) = timeout {
        spec = spec.timeout_secs(secs);
    }
    spec
}

fn explicit_scp_download_spec(
    target: &ExplicitTarget,
    remote: &str,
    local: &Path,
) -> CommandSpec {
    CommandSpec::new("scp")
        .args([
            "-o",
            "StrictHostKeyChecking=no",
            "-o",
            "UserKnownHostsFile=/dev/null",
            "-o",
            "LogLevel=ERROR",
            "-P",
            &target.port.to_string(),
        ])
        .arg(format!("{}@{}:{}", target.user, target.host, remote))
        .arg_path(local)
        .timeout_secs(3600)
}

/// Remote side of a capture: a QEMU `SshExecutor`, or an explicit host
/// reached with raw specs (the executor's localhost guard is untouched).
enum Remote<'a> {
    Qemu(&'a SshExecutor),
    Explicit {
        target: &'a ExplicitTarget,
        runner: Arc<dyn Runner>,
    },
}

impl Remote<'_> {
    fn label(&self) -> String {
        match self {
            Remote::Qemu(executor) => format!("{}@{}:{}", executor.user(), executor.host(), executor.port()),
            Remote::Explicit { target, .. } => target.label(),
        }
    }

    async fn ssh(&self, command: &str, timeout_secs: Option<u64>) -> Result<ProcessOutput> {
        match self {
            Remote::Qemu(executor) => {
                let mut spec = executor.ssh_command(command);
                if let Some(secs) = timeout_secs {
                    spec = spec.timeout_secs(secs);
                }
                executor.runner().run(&spec).await
            }
            Remote::Explicit { target, runner } => {
                runner
                    .run(&explicit_ssh_spec(target, command, timeout_secs))
                    .await
            }
        }
    }

    async fn download(&self, remote_path: &str, local: &Path) -> Result<ProcessOutput> {
        match self {
            Remote::Qemu(executor) => {
                let spec = executor
                    .download_command(remote_path, local)
                    .timeout_secs(3600);
                executor.runner().run(&spec).await
            }
            Remote::Explicit { target, runner } => {
                runner
                    .run(&explicit_scp_download_spec(target, remote_path, local))
                    .await
            }
        }
    }
}

/// Options for a capture (spec 9.0 flags, resolved by the CLI).
#[derive(Debug, Clone)]
pub struct CaptureOptions {
    /// Instance name (or host label) used in the local filename/report.
    pub instance: String,
    /// Capture duration in seconds (1..=300, validated by the CLI).
    pub duration_secs: u64,
    /// Enabled event classes.
    pub event_classes: Vec<TraceEventClass>,
    /// `.kev` path on the target.
    pub remote_path: String,
    /// Host directory for the retrieved file.
    pub output_dir: PathBuf,
    /// Retrieve the file via SCP (false = leave on target).
    pub retrieve: bool,
}

/// Outcome of a capture (spec 9.2 Stage 5 JSON shape, plus warnings).
#[derive(Debug, Clone, Serialize)]
pub struct CaptureReport {
    pub status: String,
    pub kev_file: String,
    pub size_bytes: u64,
    pub capture_duration_s: u64,
    pub instance: String,
    pub target: String,
    pub event_classes: Vec<TraceEventClass>,
    pub capture_start_utc: String,
    pub capture_end_utc: String,
    pub retrieval_duration_ms: u64,
    pub warnings: Vec<String>,
}

fn iso_now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn parse_ls_size(stdout: &str) -> Option<u64> {
    // `ls -la <file>`: mode links owner group SIZE ...
    stdout.lines().next()?.split_whitespace().nth(4)?.parse().ok()
}

/// Runs the five capture stages (spec 9.2) against a QEMU instance
/// executor. The caller gates entry with the Phase 8 running-instance
/// pre-check for the same instance first.
pub async fn capture_with_executor(
    executor: &SshExecutor,
    opts: &CaptureOptions,
) -> Result<CaptureReport> {
    capture_inner(Remote::Qemu(executor), opts).await
}

/// Runs the capture stages against an explicit `--host` target using
/// raw Runner specs (spec 9.2 Stage 1 explicit-host path).
pub async fn capture_explicit(
    runner: Arc<dyn Runner>,
    target: &ExplicitTarget,
    opts: &CaptureOptions,
) -> Result<CaptureReport> {
    capture_inner(
        Remote::Explicit { target, runner },
        opts,
    )
    .await
}

async fn capture_inner(remote: Remote<'_>, opts: &CaptureOptions) -> Result<CaptureReport> {
    let mut warnings: Vec<String> = Vec::new();
    let start_utc = iso_now();

    // Stage 1 (connectivity; target already resolved by the caller).
    let probe = remote.ssh("echo foundry-trace-ready", Some(5)).await?;
    if !probe.success() || !probe.stdout.contains("foundry-trace-ready") {
        let detail = probe.stderr.trim();
        bail!(
            "Cannot connect to target. Check that SSH is available on the target \
             and that the connection details are correct.{}",
            if detail.is_empty() {
                String::new()
            } else {
                format!(" ({detail})")
            }
        );
    }

    // Stage 2: capability checks.
    let capability = remote
        .ssh("ls /proc/boot/tracelogger && echo OK", Some(10))
        .await?;
    if !capability.success() {
        bail!(
            "Capture failed: tracelogger not found in /proc/boot/ on the target.\n\n   \
             The QNX image must include tracelogger and must use an instrumented\n   \
             process manager (procnto-smp-instr) to support kernel event capture.\n\n   \
             Add to your buildfile:\n     [+script]\n     ...\n     \
             /proc/boot/tracelogger = /bin/tracelogger"
        );
    }
    if let Ok(pidin) = remote.ssh("pidin info | grep procnto", Some(10)).await {
        if pidin.stdout.contains("procnto")
            && !pidin.stdout.contains("procnto-smp-instr")
        {
            warnings.push(
                "Target is running a non-instrumented process manager. Kernel \
                 event capture requires procnto-smp-instr. Continuing — the \
                 .kev file may be empty."
                    .into(),
            );
        }
    }
    if let Ok(uname) = remote.ssh("uname -r", Some(10)).await {
        let version = uname.stdout.trim();
        if !version.is_empty() && !version.starts_with('8') {
            warnings.push(format!(
                "Target reports QNX version '{version}'; using the SDP 8.0 \
                 tracelogger flag mapping (unverified for this version)."
            ));
        }
    }

    // Stage 3: tracelogger itself.
    let command = tracelogger_command(
        &opts.remote_path,
        &opts.event_classes,
        opts.duration_secs,
    );
    let host_timeout = opts.duration_secs.saturating_add(15);
    let ran = remote.ssh(&command, Some(host_timeout)).await?;
    if ran.timed_out {
        warnings.push(
            "tracelogger did not exit before the host-side timeout; attempting \
             retrieval of the (possibly partial) .kev file."
                .into(),
        );
    } else if !ran.success() {
        bail!(
            "tracelogger failed (exit {}):\n{}",
            ran.exit_label(),
            ran.stderr.trim()
        );
    }
    let end_utc = iso_now();

    // Stage 4: size pre-check, then retrieval.
    let listed = remote
        .ssh(&format!("ls -la {}", shell_quote(&opts.remote_path)), Some(10))
        .await;
    let remote_size = listed.as_ref().ok().and_then(|out| parse_ls_size(&out.stdout));
    if let Some(size) = remote_size {
        if size == 0 && opts.retrieve {
            bail!(
                "tracelogger produced an empty .kev file. The process manager \
                 may not be instrumented or the event classes produced no \
                 events in {} seconds.",
                opts.duration_secs
            );
        }
        if size > 100 * 1024 * 1024 {
            warnings.push(format!(
                "Large .kev file ({:.1} MB) — SCP transfer may take a moment.",
                size as f64 / 1_000_000.0
            ));
        }
    } else if opts.retrieve {
        warnings.push(
            "Could not determine the remote .kev size; proceeding with SCP.".into(),
        );
    }

    let mut retrieval_duration_ms = 0u64;
    let mut size_bytes = remote_size.unwrap_or(0);
    let kev_file = if opts.retrieve {
        std::fs::create_dir_all(&opts.output_dir).with_context(|| {
            format!("could not create {}", opts.output_dir.display())
        })?;
        let local = opts
            .output_dir
            .join(capture_local_filename(&opts.instance, &start_utc));
        let started = std::time::Instant::now();
        let downloaded = remote.download(&opts.remote_path, &local).await?;
        retrieval_duration_ms = started.elapsed().as_millis() as u64;
        if !downloaded.success() {
            bail!(
                "scp failed (exit {}): {}",
                downloaded.exit_label(),
                downloaded.stderr.trim()
            );
        }
        validate_kev_header(&local).map_err(|_| {
            anyhow::anyhow!(
                "Retrieved file does not appear to be a valid QNX kernel event \
                 file. The capture may have been corrupted or incomplete."
            )
        })?;
        size_bytes = std::fs::metadata(&local).map(|m| m.len()).unwrap_or(size_bytes);
        // Best-effort remote cleanup (default; --no-retrieve skips this).
        if let Err(err) = remote
            .ssh(&format!("rm -f {}", shell_quote(&opts.remote_path)), Some(10))
            .await
        {
            warnings.push(format!("remote cleanup failed: {err:#}"));
        }
        local.display().to_string()
    } else {
        opts.remote_path.clone()
    };

    Ok(CaptureReport {
        status: "success".into(),
        kev_file,
        size_bytes,
        capture_duration_s: opts.duration_secs,
        instance: opts.instance.clone(),
        target: remote.label(),
        event_classes: opts.event_classes.clone(),
        capture_start_utc: start_utc,
        capture_end_utc: end_utc,
        retrieval_duration_ms,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(code: i32, stdout: &str, stderr: &str) -> ProcessOutput {
        ProcessOutput {
            exit_code: Some(code),
            stdout: stdout.to_string(),
            stderr: stderr.to_string(),
            duration_ms: 5,
            timed_out: false,
        }
    }

    #[test]
    fn parses_all_five_classes() {
        // DoD: synthetic output, 20 events per class -> 100 records.
        let classes = [
            ("SCHED", "RUNNING"),
            ("INTR", "HANDLER_ENTER"),
            ("KER", "ERROR"),
            ("SYSTEM", "ENTER"),
            ("PROC", "ENTRY"),
        ];
        let mut text = String::from(
            "# start: 0\n# end: 10000000000\n# cpus: 4\n# version: traceprinter 8.0\n",
        );
        let mut ts = 0u64;
        for (class, ty) in classes {
            for i in 0..20 {
                text.push_str(&format!("{ts} {} {class} {ty} payload{i}\n", i % 4));
                ts += 100_000_000;
            }
        }
        let parsed = parse_traceprinter_output(&text);
        assert_eq!(parsed.events.len(), 100);
        assert_eq!(parsed.malformed_lines, 0);
        assert_eq!(parsed.header_cpu_count, Some(4));
        assert_eq!(parsed.version.as_deref(), Some("traceprinter 8.0"));
        assert_eq!(parsed.session_start_ns(), 0);
        assert_eq!(parsed.session_end_ns(), 10_000_000_000);
        for (expected, _) in classes {
            let class = TraceEventClass::from_printer_token(expected);
            assert_eq!(
                parsed
                    .events
                    .iter()
                    .filter(|e| e.event_class == class)
                    .count(),
                20,
                "{expected}"
            );
        }
        let first = &parsed.events[0];
        assert_eq!(first.event_type, TraceEventType::Running);
        assert_eq!(first.payload_raw, "payload0");
    }

    #[test]
    fn header_blank_separator_and_malformed_lines() {
        let text = "\
# start: 100\n\
# cpus: 2\n\
\n\
----------\n\
100 0 SCHED RUNNING\n\
101 0 SCHED WAIT\n\
not-a-timestamp 0 SCHED RUNNING\n\
102 0 SCHED\n\
103 1 INTR HANDLER_ENTER irq=5\n";
        let parsed = parse_traceprinter_output(text);
        assert_eq!(parsed.events.len(), 3);
        // Non-numeric timestamp + too-few-fields are malformed; blank
        // and separator lines are silently skipped.
        assert_eq!(parsed.malformed_lines, 2);
        assert_eq!(parsed.candidate_lines, 5);
        assert_eq!(parsed.header_cpu_count, Some(2));
        // No # end: -> inferred from last event; truncated() true.
        assert!(parsed.truncated());
        assert_eq!(parsed.session_end_ns(), 103);
        assert_eq!(parsed.events[2].payload_raw, "irq=5");
    }

    #[test]
    fn malformed_threshold_both_sides() {
        let mut parser = TraceLineParser::new();
        for i in 0..94 {
            parser.feed_line(&format!("{i} 0 SCHED RUNNING"));
        }
        for _ in 0..6 {
            parser.feed_line("garbage line here");
        }
        let parsed = parser.finish();
        assert!((parsed.malformed_pct() - 6.0).abs() < 0.01);
        assert!(parsed.parse_warning().is_some(), "6% must warn");

        let mut parser = TraceLineParser::new();
        for i in 0..96 {
            parser.feed_line(&format!("{i} 0 SCHED RUNNING"));
        }
        for _ in 0..4 {
            parser.feed_line("garbage line here");
        }
        let parsed = parser.finish();
        assert!((parsed.malformed_pct() - 4.0).abs() < 0.01);
        assert!(parsed.parse_warning().is_none(), "4% must not warn");
    }

    fn touch_executable(path: &Path) {
        std::fs::write(path, b"fake").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn traceprinter_resolution_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let flag_bin = root.join("custom").join("traceprinter");
        std::fs::create_dir_all(flag_bin.parent().unwrap()).unwrap();
        touch_executable(&flag_bin);
        let host_root = root.join("qnxhost");
        let host_bin = host_root.join("usr").join("bin").join("traceprinter");
        std::fs::create_dir_all(host_bin.parent().unwrap()).unwrap();
        touch_executable(&host_bin);
        let path_dir = root.join("pathbin");
        std::fs::create_dir_all(&path_dir).unwrap();
        let path_bin = path_dir.join(if cfg!(windows) {
            "traceprinter.exe"
        } else {
            "traceprinter"
        });
        touch_executable(&path_bin);
        let path_var = std::env::join_paths([&path_dir]).unwrap();

        // Explicit flag wins over everything.
        assert_eq!(
            resolve_traceprinter(
                Some(&flag_bin),
                None,
                Some(host_root.to_str().unwrap()),
                Some(path_var.as_os_str())
            ),
            Some(flag_bin.clone())
        );
        // Bad explicit flag fails closed (no fallthrough).
        assert_eq!(
            resolve_traceprinter(
                Some(&root.join("nope")),
                None,
                Some(host_root.to_str().unwrap()),
                Some(path_var.as_os_str())
            ),
            None
        );
        // $QNX_HOST next.
        assert_eq!(
            resolve_traceprinter(None, None, Some(host_root.to_str().unwrap()), None),
            Some(host_bin.clone())
        );
        // QNX_TRACEPRINTER env path.
        assert_eq!(
            resolve_traceprinter(None, Some(flag_bin.to_str().unwrap()), None, None),
            Some(flag_bin.clone())
        );
        // PATH last.
        assert_eq!(
            resolve_traceprinter(None, None, None, Some(path_var.as_os_str())),
            Some(path_bin)
        );
        // Nothing anywhere -> None (CLI prints the spec message).
        assert_eq!(resolve_traceprinter(None, None, None, None), None);
        assert!(traceprinter_not_found_message().contains("$QNX_HOST/usr/bin/traceprinter"));
        assert!(traceprinter_not_found_message().contains("foundry doctor"));
    }

    #[test]
    fn kev_header_validation() {
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("empty.kev");
        std::fs::write(&empty, b"").unwrap();
        assert!(validate_kev_header(&empty).is_err());
        let tiny = dir.path().join("tiny.kev");
        std::fs::write(&tiny, b"ab").unwrap();
        assert!(validate_kev_header(&tiny).is_err());
        let ok = dir.path().join("ok.kev");
        std::fs::write(&ok, b"KEV!payload").unwrap();
        assert!(validate_kev_header(&ok).is_ok());
        assert!(validate_kev_header(&dir.path().join("missing.kev")).is_err());
    }

    #[tokio::test]
    async fn load_parsed_trace_streams_fake_traceprinter() {
        struct FakeRunner;
        #[async_trait::async_trait]
        impl Runner for FakeRunner {
            async fn run(&self, spec: &CommandSpec) -> Result<ProcessOutput> {
                assert_eq!(spec.args, vec!["-l".to_string(), spec.args[1].clone()]);
                Ok(out(
                    0,
                    "# start: 0\n# end: 1000\n0 0 SCHED RUNNING\n500 1 KER ERROR code=EPERM\n",
                    "traceprinter banner on stderr\n",
                ))
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let kev = dir.path().join("a.kev");
        std::fs::write(&kev, b"KEV!data").unwrap();
        let runner: Arc<dyn Runner> = Arc::new(FakeRunner);
        let parsed = load_parsed_trace(&runner, Path::new("traceprinter"), &kev)
            .await
            .unwrap();
        assert_eq!(parsed.events.len(), 2);
        assert_eq!(parsed.events[1].event_class, TraceEventClass::Ker);
        assert_eq!(parsed.events[1].payload_raw, "code=EPERM");
    }

    #[test]
    fn large_file_advisory_threshold() {
        assert!(large_file_advisory(0).is_none());
        assert!(large_file_advisory(LARGE_KEV_ADVISORY_BYTES).is_none());
        let message = large_file_advisory(LARGE_KEV_ADVISORY_BYTES + 1).unwrap();
        assert!(message.contains("Large trace file detected (50.0 MB)"), "{message}");
        assert!(message.contains("30+ seconds"), "{message}");
        assert!(message.contains("--duration 10"), "{message}");
        let bigger = large_file_advisory(120 * 1024 * 1024).unwrap();
        assert!(bigger.contains("(120.0 MB)"), "{bigger}");
    }

    #[tokio::test]
    async fn load_parsed_trace_with_progress_reports_stdout_bytes() {
        struct FakeRunner;
        #[async_trait::async_trait]
        impl Runner for FakeRunner {
            async fn run(&self, _spec: &CommandSpec) -> Result<ProcessOutput> {
                Ok(out(
                    0,
                    "# start: 0\n# end: 1000\n0 0 SCHED RUNNING\n500 1 KER ERROR code=EPERM\n",
                    "",
                ))
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let kev = dir.path().join("a.kev");
        std::fs::write(&kev, b"KEV!data").unwrap();
        let totals: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let totals_sink = Arc::clone(&totals);
        let callback: Arc<dyn Fn(u64) + Send + Sync> =
            Arc::new(move |total| totals_sink.lock().unwrap().push(total));
        let runner: Arc<dyn Runner> = Arc::new(FakeRunner);
        let parsed = load_parsed_trace_with_progress(
            &runner,
            Path::new("traceprinter"),
            &kev,
            Some(callback),
        )
        .await
        .unwrap();
        assert_eq!(parsed.events.len(), 2);
        let seen = totals.lock().unwrap();
        assert!(!seen.is_empty(), "progress callback was never invoked");
        // Every line contributes len+1: 11 + 12 + 18 + 27 = 68 bytes.
        assert_eq!(*seen.last().unwrap(), 68);
        assert!(seen.windows(2).all(|w| w[0] <= w[1]), "totals must not decrease");
    }

    #[test]
    fn store_verdict_cache_round_trip() {
        let report = TraceCheckReport {
            file: "trace-default-x.kev".to_string(),
            duration_s: 10.0,
            total_events: 1784,
            checks_run: 6,
            verdict: TraceVerdict::Anomaly,
            findings: vec![CheckFinding {
                check_id: "TC-001".to_string(),
                severity: Severity::Anomaly,
                title: "Kernel error events detected".to_string(),
                detail: "1 kernel error event(s) found".to_string(),
                threshold_value: Some(0.0),
                observed_value: Some(1.0),
                unit: Some("events".to_string()),
                events: Vec::new(),
            }],
            passed_checks: Vec::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        let path = store_verdict_cache(dir.path(), &report).unwrap();
        assert_eq!(path, dir.path().join("trace-verdict.json"));
        let text = std::fs::read_to_string(&path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["kev_file"], "trace-default-x.kev");
        assert_eq!(value["verdict"], "ANOMALY");
        assert_eq!(value["anomaly_count"], 1);
        assert_eq!(value["warning_count"], 0);
        assert_eq!(value["total_events"], 1784);
        let checked_at = value["checked_at_utc"].as_str().unwrap();
        assert!(
            checked_at.contains('T') && checked_at.ends_with('Z'),
            "{checked_at}"
        );
        // Default path lives in the foundry state dir.
        assert!(verdict_cache_path().ends_with("trace-verdict.json"));
    }

    fn ev(ts: u64, cpu: u8, class: TraceEventClass, ty: TraceEventType) -> TraceEvent {
        TraceEvent {
            timestamp_ns: ts,
            cpu_id: cpu,
            event_class: class,
            event_type: ty,
            payload_raw: String::new(),
        }
    }

    fn evp(
        ts: u64,
        cpu: u8,
        class: TraceEventClass,
        ty: TraceEventType,
        payload: &str,
    ) -> TraceEvent {
        TraceEvent {
            payload_raw: payload.to_string(),
            ..ev(ts, cpu, class, ty)
        }
    }

    fn direct_trace(events: Vec<TraceEvent>, header_end: Option<u64>) -> ParsedTrace {
        ParsedTrace {
            events,
            header_start_ns: Some(0),
            header_end_ns: header_end,
            ..ParsedTrace::default()
        }
    }

    #[test]
    fn summary_counts_rank_order_and_metadata() {
        // DoD: 100 RUNNING, 50 WAIT, 10 ENTER, 10 EXIT, 1 KER ERROR.
        let mut text = String::from("# start: 0\n# end: 10000000000\n");
        let mut ts = 0u64;
        let push = |text: &mut String, ts: &mut u64, class: &str, ty: &str, n: u32| {
            for _ in 0..n {
                text.push_str(&format!("{ts} 0 {class} {ty}\n"));
                *ts += 1_000_000;
            }
        };
        push(&mut text, &mut ts, "SCHED", "RUNNING", 100);
        push(&mut text, &mut ts, "SCHED", "WAIT", 50);
        push(&mut text, &mut ts, "INTR", "HANDLER_ENTER", 10);
        push(&mut text, &mut ts, "INTR", "HANDLER_EXIT", 10);
        push(&mut text, &mut ts, "KER", "ERROR", 1);
        let parsed = parse_traceprinter_output(&text);
        let summary = build_summary(&parsed, "a.kev", 10);
        assert_eq!(summary.total_events, 171);
        assert_eq!(summary.duration_s, 10.0);
        let counts: Vec<u64> = summary.top_event_types.iter().map(|t| t.count).collect();
        assert_eq!(counts, vec![100, 50, 10, 10, 1]);
        assert_eq!(summary.top_event_types[0].event_type, "RUNNING");
        assert_eq!(
            summary.classes_seen,
            vec![
                TraceEventClass::Scheduler,
                TraceEventClass::Interrupt,
                TraceEventClass::Ker
            ]
        );
    }

    #[test]
    fn summary_timeline_buckets_and_per_cpu() {
        // DoD timeline: 100 events uniform over 10 s -> 10 per bucket.
        let mut text = String::from("# start: 0\n# end: 10000000000\n");
        for i in 0..100u64 {
            text.push_str(&format!("{} 0 SCHED RUNNING\n", i * 100_000_000));
        }
        let parsed = parse_traceprinter_output(&text);
        let summary = build_summary(&parsed, "t.kev", 10);
        assert_eq!(summary.timeline_buckets.len(), 10);
        assert!(
            summary.timeline_buckets.iter().all(|b| b.count == 10),
            "{:?}",
            summary.timeline_buckets
        );
        assert!(summary.timeline_buckets.iter().all(|b| b.height == 8));

        // DoD per-CPU: 60 on CPU0, 40 on CPU1.
        let mut text = String::from("# start: 0\n# end: 10000000000\n");
        for i in 0..60 {
            text.push_str(&format!("{} 0 SCHED RUNNING\n", i * 10_000_000));
        }
        for i in 0..40 {
            text.push_str(&format!("{} 1 SCHED RUNNING\n", i * 10_000_000));
        }
        let parsed = parse_traceprinter_output(&text);
        let summary = build_summary(&parsed, "c.kev", 10);
        assert_eq!(summary.per_cpu.len(), 2);
        assert_eq!((summary.per_cpu[0].cpu_id, summary.per_cpu[0].count), (0, 60));
        assert_eq!((summary.per_cpu[1].cpu_id, summary.per_cpu[1].count), (1, 40));
        assert_eq!(summary.cpu_count, 2);
        assert_eq!(summary.cpu_ids, vec![0, 1]);
    }

    #[test]
    fn tc001_kernel_errors() {
        let with_error = direct_trace(
            vec![
                ev(0, 0, TraceEventClass::Scheduler, TraceEventType::Running),
                evp(
                    10,
                    0,
                    TraceEventClass::Ker,
                    TraceEventType::Error,
                    "pid=1234 tid=2 code=EPERM",
                ),
            ],
            Some(10_000_000_000),
        );
        let report = run_checks(&with_error, "x.kev");
        let finding = report
            .findings
            .iter()
            .find(|f| f.check_id == "TC-001")
            .unwrap();
        assert_eq!(finding.severity, Severity::Anomaly);
        assert!(
            finding.events.iter().any(|e| e.contains("code=EPERM")),
            "{:?}",
            finding.events
        );
        assert!(finding.detail.contains("foundry analyze buildfile"));

        let clean = direct_trace(vec![], Some(10_000_000_000));
        let report = run_checks(&clean, "x.kev");
        assert!(report
            .passed_checks
            .iter()
            .any(|p| p.check_id == "TC-001" && p.detail == "None detected"));
    }

    #[test]
    fn tc002_handler_matching() {
        let mut events = Vec::new();
        for i in 0..5 {
            events.push(ev(i * 10, 0, TraceEventClass::Interrupt, TraceEventType::HandlerEnter));
        }
        for i in 0..5 {
            events.push(ev(100 + i * 10, 0, TraceEventClass::Interrupt, TraceEventType::HandlerExit));
        }
        let matched = direct_trace(events.clone(), Some(10_000_000_000));
        let report = run_checks(&matched, "x.kev");
        assert!(report
            .passed_checks
            .iter()
            .any(|p| p.check_id == "TC-002" && p.detail.contains("All 5 entries matched")));

        // 5 ENTER, 4 EXIT, header end present -> ANOMALY (1 unmatched).
        let short = direct_trace(events[..9].to_vec(), Some(10_000_000_000));
        let report = run_checks(&short, "x.kev");
        let finding = report
            .findings
            .iter()
            .find(|f| f.check_id == "TC-002")
            .unwrap();
        assert_eq!(finding.severity, Severity::Anomaly);
        assert_eq!(finding.observed_value, Some(1.0));

        // Same but truncated (no header end) -> WARNING.
        let short_trunc = direct_trace(events[..9].to_vec(), None);
        let report = run_checks(&short_trunc, "x.kev");
        let finding = report
            .findings
            .iter()
            .find(|f| f.check_id == "TC-002")
            .unwrap();
        assert_eq!(finding.severity, Severity::Warning);
        assert!(finding.detail.contains("truncated"));
    }

    #[test]
    fn tc003_cpu_imbalance() {
        let mut events = Vec::new();
        for i in 0..90 {
            events.push(ev(i * 1000, 0, TraceEventClass::Scheduler, TraceEventType::Running));
        }
        for i in 0..10 {
            events.push(ev(i * 1000, 1, TraceEventClass::Scheduler, TraceEventType::Running));
        }
        let report = run_checks(&direct_trace(events, Some(10_000_000_000)), "x.kev");
        let finding = report
            .findings
            .iter()
            .find(|f| f.check_id == "TC-003")
            .unwrap();
        assert_eq!(finding.severity, Severity::Warning);
        assert_eq!(finding.observed_value, Some(9.0));

        let mut events = Vec::new();
        for i in 0..60 {
            events.push(ev(i * 1000, 0, TraceEventClass::Scheduler, TraceEventType::Running));
        }
        for i in 0..40 {
            events.push(ev(i * 1000, 1, TraceEventClass::Scheduler, TraceEventType::Running));
        }
        let report = run_checks(&direct_trace(events, Some(10_000_000_000)), "x.kev");
        assert!(report.findings.iter().all(|f| f.check_id != "TC-003"));
        assert!(report.passed_checks.iter().any(|p| p.check_id == "TC-003"));
    }

    #[test]
    fn tc004_context_switch_rate() {
        // 600k SCHED events / 10 s = 60k/s -> WARNING.
        let mut events = Vec::with_capacity(600_000);
        for i in 0..600_000u64 {
            let ty = if i % 2 == 0 {
                TraceEventType::Running
            } else {
                TraceEventType::Wait
            };
            events.push(ev(i * 16_666, 0, TraceEventClass::Scheduler, ty));
        }
        let report = run_checks(&direct_trace(events, Some(10_000_000_000)), "x.kev");
        let finding = report
            .findings
            .iter()
            .find(|f| f.check_id == "TC-004")
            .unwrap();
        assert_eq!(finding.severity, Severity::Warning);
        assert_eq!(finding.observed_value, Some(60_000.0));

        // 100k / 10 s = 10k/s -> passed.
        let mut events = Vec::with_capacity(100_000);
        for i in 0..100_000u64 {
            let ty = if i % 2 == 0 {
                TraceEventType::Running
            } else {
                TraceEventType::Wait
            };
            events.push(ev(i * 100_000, 0, TraceEventClass::Scheduler, ty));
        }
        let report = run_checks(&direct_trace(events, Some(10_000_000_000)), "x.kev");
        assert!(report.findings.iter().all(|f| f.check_id != "TC-004"));
        assert!(report
            .passed_checks
            .iter()
            .any(|p| p.check_id == "TC-004" && p.detail.contains("10000")));
    }

    #[test]
    fn tc005_interrupt_rate() {
        // 1.1M HANDLER_ENTER / 10 s = 110k/s -> WARNING finding.
        let mut events = Vec::with_capacity(1_100_000);
        for i in 0..1_100_000u64 {
            events.push(ev(
                i * 9_090,
                0,
                TraceEventClass::Interrupt,
                TraceEventType::HandlerEnter,
            ));
        }
        let report = run_checks(&direct_trace(events, Some(10_000_000_000)), "x.kev");
        let finding = report
            .findings
            .iter()
            .find(|f| f.check_id == "TC-005")
            .unwrap();
        assert_eq!(finding.severity, Severity::Warning);
        assert_eq!(finding.observed_value, Some(110_000.0));

        // 8,420 in 10 s = 842/s -> passed.
        let mut events = Vec::new();
        for i in 0..8_420u64 {
            events.push(ev(
                i * 1_000_000,
                0,
                TraceEventClass::Interrupt,
                TraceEventType::HandlerEnter,
            ));
        }
        let report = run_checks(&direct_trace(events, Some(10_000_000_000)), "x.kev");
        assert!(report.findings.iter().all(|f| f.check_id != "TC-005"));
        assert!(report
            .passed_checks
            .iter()
            .any(|p| p.check_id == "TC-005" && p.detail.contains("842")));
    }

    #[test]
    fn tc006_handler_duration() {
        let mut events = vec![evp(
            0,
            0,
            TraceEventClass::Interrupt,
            TraceEventType::HandlerExit,
            "irq=5 duration=1500000",
        )];
        for i in 1..5 {
            events.push(evp(
                i * 10,
                0,
                TraceEventClass::Interrupt,
                TraceEventType::HandlerExit,
                "duration=1000",
            ));
        }
        let report = run_checks(&direct_trace(events, Some(10_000_000_000)), "x.kev");
        let finding = report
            .findings
            .iter()
            .find(|f| f.check_id == "TC-006")
            .unwrap();
        assert_eq!(finding.severity, Severity::Warning);
        assert_eq!(finding.observed_value, Some(1_500_000.0));

        let events = vec![evp(
            0,
            0,
            TraceEventClass::Interrupt,
            TraceEventType::HandlerExit,
            "duration=42000",
        )];
        let report = run_checks(&direct_trace(events, Some(10_000_000_000)), "x.kev");
        assert!(report.findings.iter().all(|f| f.check_id != "TC-006"));
        assert!(report.passed_checks.iter().any(|p| {
            p.check_id == "TC-006" && p.detail.contains("42µs")
        }));
    }

    #[test]
    fn verdict_aggregation_precedence() {
        // TC-001 ANOMALY + TC-004 WARNING (6000 switches / 0.1 s) -> ANOMALY.
        let mut events = Vec::new();
        for i in 0..6_000u64 {
            let ty = if i % 2 == 0 {
                TraceEventType::Running
            } else {
                TraceEventType::Wait
            };
            events.push(ev(i * 16_666, 0, TraceEventClass::Scheduler, ty));
        }
        events.push(ev(50_000_000, 0, TraceEventClass::Ker, TraceEventType::Error));
        let report = run_checks(
            &direct_trace(events.clone(), Some(100_000_000)),
            "x.kev",
        );
        assert_eq!(report.verdict, TraceVerdict::Anomaly);
        assert!(report.findings.iter().any(|f| f.check_id == "TC-004"
            && f.severity == Severity::Warning));

        // TC-004 WARNING only -> WARNING.
        let report = run_checks(&direct_trace(events[..6000].to_vec(), Some(100_000_000)), "x.kev");
        assert_eq!(report.verdict, TraceVerdict::Warning);

        // Clean trace -> NORMAL.
        let clean = direct_trace(
            vec![ev(0, 0, TraceEventClass::Scheduler, TraceEventType::Running)],
            Some(10_000_000_000),
        );
        let report = run_checks(&clean, "x.kev");
        assert_eq!(report.verdict, TraceVerdict::Normal);
        assert_eq!(report.checks_run, 6);
        assert_eq!(report.passed_checks.len(), 6);
    }

    #[derive(Clone, Copy, PartialEq)]
    enum CaptureMode {
        Happy,
        NoCapability,
        EmptyFile,
        NonInstrumented,
    }

    struct CaptureFake {
        calls: Mutex<Vec<CommandSpec>>,
        mode: CaptureMode,
    }

    impl CaptureFake {
        fn joined_calls(&self) -> Vec<String> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .map(|s| {
                    format!(
                        "{} {}",
                        s.program.to_string_lossy(),
                        s.args.join(" ")
                    )
                })
                .collect()
        }
    }

    #[async_trait::async_trait]
    impl Runner for CaptureFake {
        async fn run(&self, spec: &CommandSpec) -> Result<ProcessOutput> {
            self.calls.lock().unwrap().push(spec.clone());
            let joined = format!(
                "{} {}",
                spec.program.to_string_lossy(),
                spec.args.join(" ")
            );
            if spec.program.to_string_lossy().ends_with("scp") {
                // Emulate scp landing the file at the last argument.
                let local = &spec.args[spec.args.len() - 1];
                let mut data = vec![7u8; 4096];
                data[0..4].copy_from_slice(b"KEV!");
                std::fs::write(local, data).unwrap();
                return Ok(out(0, "", ""));
            }
            if joined.contains("echo foundry-trace-ready") {
                return Ok(out(0, "foundry-trace-ready\n", ""));
            }
            if joined.contains("ls /proc/boot/tracelogger") {
                return Ok(if self.mode == CaptureMode::NoCapability {
                    out(1, "", "ls: /proc/boot/tracelogger: No such file")
                } else {
                    out(0, "OK\n", "")
                });
            }
            if joined.contains("pidin info") {
                return Ok(out(
                    0,
                    if self.mode == CaptureMode::NonInstrumented {
                        "1234 procnto-smp\n"
                    } else {
                        "1234 procnto-smp-instr\n"
                    },
                    "",
                ));
            }
            if joined.contains("uname -r") {
                return Ok(out(0, "8.0.0\n", ""));
            }
            if joined.contains("tracelogger -f") {
                return Ok(out(0, "", ""));
            }
            if joined.contains("ls -la") {
                let size = if self.mode == CaptureMode::EmptyFile {
                    0
                } else {
                    2_412_544
                };
                return Ok(out(
                    0,
                    &format!("-rw-r--r-- 1 root root {size} Jan 1 00:00 /tmp/foundry-trace.kev\n"),
                    "",
                ));
            }
            Ok(out(0, "", ""))
        }
    }

    fn capture_opts(dir: &Path) -> CaptureOptions {
        CaptureOptions {
            instance: "default".into(),
            duration_secs: 10,
            event_classes: default_event_classes(),
            remote_path: "/tmp/foundry-trace.kev".into(),
            output_dir: dir.to_path_buf(),
            retrieve: true,
        }
    }

    #[test]
    fn tracelogger_command_construction() {
        assert_eq!(buffer_size_kb(1), 512);
        assert_eq!(buffer_size_kb(10), 1280);
        let cmd = tracelogger_command(
            "/tmp/foundry-trace.kev",
            &default_event_classes(),
            10,
        );
        assert_eq!(
            cmd,
            "tracelogger -f /tmp/foundry-trace.kev -s 1280 -E sched -E intr -E ker -S 10000"
        );
        let name = capture_local_filename("default", "2026-12-16T09:14:13Z");
        assert_eq!(name, "trace-default-20261216091413.kev");
    }

    #[test]
    fn host_arg_parsing() {
        let t = parse_host_arg("root@192.168.1.50:2222").unwrap();
        assert_eq!((t.user.as_str(), t.host.as_str(), t.port), ("root", "192.168.1.50", 2222));
        let t = parse_host_arg("qnx@board").unwrap();
        assert_eq!(t.port, 22);
        assert!(parse_host_arg("no-at-sign").is_err());
        assert!(parse_host_arg("@host").is_err());
        assert!(parse_host_arg("user@").is_err());
        assert!(parse_host_arg("user@host:port").is_err());
        assert!(parse_host_arg("user@host:0").is_err());
    }

    #[tokio::test]
    async fn capture_happy_path_executor() {
        let dir = tempfile::tempdir().unwrap();
        let runner = Arc::new(CaptureFake {
            calls: Mutex::new(Vec::new()),
            mode: CaptureMode::Happy,
        });
        let executor =
            SshExecutor::new(&crate::config::Config::default(), 10022, runner.clone()).unwrap();
        let report = capture_with_executor(&executor, &capture_opts(dir.path()))
            .await
            .unwrap();
        assert_eq!(report.status, "success");
        let file_name = Path::new(&report.kev_file)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(file_name.starts_with("trace-default-"), "{file_name}");
        assert!(file_name.ends_with(".kev"), "{file_name}");
        assert_eq!(report.size_bytes, 4096);
        assert_eq!(report.capture_duration_s, 10);
        assert!(report.target.ends_with("@127.0.0.1:10022"), "{}", report.target);
        let local = dir.path().join(
            Path::new(&report.kev_file)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
        );
        assert!(local.is_file());
        let joined = runner.joined_calls().join("\n");
        assert!(
            joined.contains("tracelogger -f /tmp/foundry-trace.kev -s 1280 -E sched -E intr -E ker -S 10000"),
            "{joined}"
        );
        assert!(joined.contains("rm -f /tmp/foundry-trace.kev"), "cleanup missing: {joined}");
    }

    #[tokio::test]
    async fn capture_capability_failure_message() {
        let dir = tempfile::tempdir().unwrap();
        let runner: Arc<dyn Runner> = Arc::new(CaptureFake {
            calls: Mutex::new(Vec::new()),
            mode: CaptureMode::NoCapability,
        });
        let executor =
            SshExecutor::new(&crate::config::Config::default(), 10022, runner).unwrap();
        let err = capture_with_executor(&executor, &capture_opts(dir.path()))
            .await
            .unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("tracelogger not found in /proc/boot/"), "{msg}");
        assert!(msg.contains("/proc/boot/tracelogger = /bin/tracelogger"), "{msg}");
    }

    #[tokio::test]
    async fn capture_empty_file_error_and_noninstrumented_warning() {
        let dir = tempfile::tempdir().unwrap();
        let runner: Arc<dyn Runner> = Arc::new(CaptureFake {
            calls: Mutex::new(Vec::new()),
            mode: CaptureMode::EmptyFile,
        });
        let executor =
            SshExecutor::new(&crate::config::Config::default(), 10022, runner).unwrap();
        let err = capture_with_executor(&executor, &capture_opts(dir.path()))
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("empty .kev file"), "{err:#}");

        let runner: Arc<dyn Runner> = Arc::new(CaptureFake {
            calls: Mutex::new(Vec::new()),
            mode: CaptureMode::NonInstrumented,
        });
        let executor =
            SshExecutor::new(&crate::config::Config::default(), 10022, runner).unwrap();
        let report = capture_with_executor(&executor, &capture_opts(dir.path()))
            .await
            .unwrap();
        assert!(
            report.warnings.iter().any(|w| w.contains("non-instrumented")),
            "{:?}",
            report.warnings
        );
    }

    #[tokio::test]
    async fn capture_explicit_host_and_no_retrieve() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Arc::new(CaptureFake {
            calls: Mutex::new(Vec::new()),
            mode: CaptureMode::Happy,
        });
        let target = parse_host_arg("root@192.168.1.50:2222").unwrap();
        let mut opts = capture_opts(dir.path());
        opts.instance = "board".into();
        opts.retrieve = false;
        let runner: Arc<dyn Runner> = fake.clone();
        let report = capture_explicit(runner, &target, &opts).await.unwrap();
        assert_eq!(report.target, "root@192.168.1.50:2222");
        assert_eq!(report.kev_file, "/tmp/foundry-trace.kev");
        assert_eq!(report.retrieval_duration_ms, 0);
        let joined = fake.joined_calls().join("\n");
        assert!(joined.contains("root@192.168.1.50"), "{joined}");
        assert!(!joined.contains("scp"), "no-retrieve must not SCP: {joined}");
        assert!(joined.contains("-P 2222") || joined.contains("-p 2222"), "{joined}");
    }
}
