//! §7.2.1 slog2 parser.
//!
//! `slog2info` text output is a sequence of entry lines:
//! `<timestamp_ms> <component>:<thread_id> <severity_code> <message>`.
//! Lines are classified as standard entries, continuations
//! (leading whitespace, appended to the previous message),
//! header/metadata lines (slog2info's own lines — recorded in
//! session metadata, not as entries), or unrecognized lines
//! (`ParseWarning`, skipped; parsing continues). More than 10%
//! parse warnings flags a `session_warning` (possible format
//! incompatibility) per spec.
//!
//! Inputs (§7.0): a text file, a directory of `.txt`/`.kev`
//! files analyzed as one session, or a raw `.kev` file converted
//! via the `traceprinter` executable when available on PATH
//! (NOT VERIFIED against a real traceprinter/.kev on this host).

use std::collections::BTreeSet;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::Command;

/// slog2 severity levels (§7.2.0), in histogram order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Shutdown,
    Critical,
    Error,
    Warning,
    Notice,
    Info,
    Debug1,
    Debug2,
}

impl Severity {
    pub const ALL: [Severity; 8] = [
        Severity::Shutdown,
        Severity::Critical,
        Severity::Error,
        Severity::Warning,
        Severity::Notice,
        Severity::Info,
        Severity::Debug1,
        Severity::Debug2,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Severity::Shutdown => "S",
            Severity::Critical => "C",
            Severity::Error => "E",
            Severity::Warning => "W",
            Severity::Notice => "N",
            Severity::Info => "I",
            Severity::Debug1 => "D",
            Severity::Debug2 => "D2",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Severity::Shutdown => "SHUTDOWN",
            Severity::Critical => "CRITICAL",
            Severity::Error => "ERROR",
            Severity::Warning => "WARNING",
            Severity::Notice => "NOTICE",
            Severity::Info => "INFO",
            Severity::Debug1 => "DEBUG1",
            Severity::Debug2 => "DEBUG2",
        }
    }

    pub fn from_code(s: &str) -> Option<Severity> {
        Some(match s {
            "S" => Severity::Shutdown,
            "C" => Severity::Critical,
            "E" => Severity::Error,
            "W" => Severity::Warning,
            "N" => Severity::Notice,
            "I" => Severity::Info,
            "D" => Severity::Debug1,
            "D2" => Severity::Debug2,
            _ => return None,
        })
    }

    /// Histogram index (order = `ALL`).
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn is_errorish(self) -> bool {
        matches!(self, Severity::Error | Severity::Critical)
    }
}

/// One parsed slog2 message.
#[derive(Debug, Clone, PartialEq)]
pub struct LogEntry {
    /// Milliseconds since boot (monotonic).
    pub timestamp_ms: u64,
    /// Wall-clock unix ms (boot epoch + timestamp) when known.
    pub wall_time: Option<i64>,
    /// slog2 buffer (component) name.
    pub component: String,
    pub thread_id: u32,
    pub severity: Severity,
    /// Full message text, continuations joined with a space.
    pub message: String,
}

/// A line that matched no known shape (§7.2.1).
#[derive(Debug, Clone, PartialEq)]
pub struct ParseWarning {
    pub line_no: u32,
    pub content: String,
}

/// A whole parsed log session.
#[derive(Debug, Clone)]
pub struct LogSession {
    /// Display path of the file or directory parsed.
    pub source_path: String,
    pub entries: Vec<LogEntry>,
    pub parse_warnings: Vec<ParseWarning>,
    /// Total input lines seen (for warning fractions).
    pub line_count: usize,
    /// max(timestamp) - min(timestamp); 0 when <2 entries or single-ts.
    pub time_span_ms: u64,
    /// Distinct component names, sorted.
    pub components_seen: Vec<String>,
    /// Wall-clock unix ms of boot, when known (header or flag).
    pub boot_epoch: Option<i64>,
    /// True when >10% of lines produced parse warnings.
    pub session_warning: bool,
    /// True when every entry shares one timestamp (span 0).
    pub single_timestamp: bool,
}

impl LogSession {
    pub fn warning_fraction(&self) -> f64 {
        if self.line_count == 0 {
            0.0
        } else {
            self.parse_warnings.len() as f64 / self.line_count as f64
        }
    }

    /// Recompute derived stats after filtering/merging.
    pub fn recompute_stats(&mut self) {
        if self.entries.is_empty() {
            self.time_span_ms = 0;
            self.components_seen.clear();
            self.single_timestamp = false;
            return;
        }
        let mut min = u64::MAX;
        let mut max = 0u64;
        let mut comps = BTreeSet::new();
        for e in &self.entries {
            min = min.min(e.timestamp_ms);
            max = max.max(e.timestamp_ms);
            comps.insert(e.component.clone());
        }
        self.time_span_ms = max - min;
        self.single_timestamp = self.time_span_ms == 0;
        self.components_seen = comps.into_iter().collect();
    }

    fn apply_boot_epoch(&mut self) {
        if let Some(epoch) = self.boot_epoch {
            for e in &mut self.entries {
                e.wall_time = Some(epoch + e.timestamp_ms as i64);
            }
        }
    }
}

/// Split off the first whitespace-separated token.
fn next_token(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    match s.find(char::is_whitespace) {
        Some(idx) => (&s[..idx], &s[idx..]),
        None => (s, ""),
    }
}

fn digits_only(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Parse one standard entry line; `None` if any field is off-shape.
fn parse_entry_line(line: &str) -> Option<LogEntry> {
    let (ts_tok, rest) = next_token(line);
    if !digits_only(ts_tok) {
        return None;
    }
    let timestamp_ms: u64 = ts_tok.parse().ok()?;
    let (comp_tok, rest) = next_token(rest);
    let (component, tid_tok) = comp_tok.rsplit_once(':')?;
    if component.is_empty() || !digits_only(tid_tok) {
        return None;
    }
    let thread_id: u32 = tid_tok.parse().ok()?;
    let (sev_tok, rest) = next_token(rest);
    let severity = Severity::from_code(sev_tok)?;
    Some(LogEntry {
        timestamp_ms,
        wall_time: None,
        component: component.to_string(),
        thread_id,
        severity,
        message: rest.trim_start().to_string(),
    })
}

/// Header/metadata lines are slog2info's own lines, not
/// application messages. Concrete matcher set (documented per
/// §7.2.1's open-ended list):
/// - lines starting with `slog2info`
/// - lines mentioning `slog2 buffer` (buffer boundary dumps)
/// - wraparound markers (`wraparound`, `wrap-around`, `***...`)
/// - lines containing `boot` plus a long digit run carry a
///   boot epoch (unix ms) into session metadata
fn classify_header(line: &str) -> Option<Option<i64>> {
    let lower = line.to_ascii_lowercase();
    let is_header = line.starts_with("slog2info")
        || lower.contains("slog2 buffer")
        || lower.contains("wraparound")
        || lower.contains("wrap-around")
        || line.starts_with("***");
    if !is_header {
        if lower.contains("boot") {
            // A boot line that is not otherwise a header still
            // counts as metadata when it carries the epoch.
            if let Some(epoch) = extract_boot_epoch(&lower) {
                return Some(Some(epoch));
            }
        }
        return None;
    }
    let epoch = if lower.contains("boot") {
        extract_boot_epoch(&lower)
    } else {
        None
    };
    Some(epoch)
}

/// Find the first digit run of length ≥ 9 after the word "boot".
fn extract_boot_epoch(lower_line: &str) -> Option<i64> {
    let idx = lower_line.find("boot")?;
    let tail = &lower_line[idx..];
    let mut run_start: Option<usize> = None;
    for (i, c) in tail.char_indices() {
        if c.is_ascii_digit() {
            if run_start.is_none() {
                run_start = Some(i);
            }
        } else if let Some(start) = run_start.take() {
            if i - start >= 9 {
                return tail[start..i].parse().ok();
            }
        }
    }
    let start = run_start?;
    if tail.len() - start >= 9 {
        tail[start..].parse().ok()
    } else {
        None
    }
}

/// Parse slog2info text into a session. `boot_epoch_override`
/// (from `--boot-epoch`) wins over any header-derived epoch.
pub fn parse_slog2_text(
    text: &str,
    source_path: &str,
    boot_epoch_override: Option<i64>,
) -> LogSession {
    ingest_lines(
        text.lines()
            .map(|l| Ok::<String, std::io::Error>(l.to_string())),
        source_path,
        boot_epoch_override,
    )
}

/// Line-streaming core of the parser (spec 16.5.4): consumes one
/// line at a time so arbitrarily large logs never sit whole in
/// memory as raw text — peak extra memory is the parsed entries
/// (which the session analyses require) plus one line buffer. A
/// mid-stream IO error becomes a parse warning; parsing continues.
fn ingest_lines(
    lines: impl Iterator<Item = Result<String, std::io::Error>>,
    source_path: &str,
    boot_epoch_override: Option<i64>,
) -> LogSession {
    let mut entries: Vec<LogEntry> = Vec::new();
    let mut warnings: Vec<ParseWarning> = Vec::new();
    let mut header_epoch: Option<i64> = None;
    let mut line_count = 0usize;

    for (idx, raw_result) in lines.enumerate() {
        line_count += 1;
        let line_no = (idx + 1) as u32;
        let raw_owned = match raw_result {
            Ok(line) => line,
            Err(_) => {
                warnings.push(ParseWarning {
                    line_no,
                    content: "<unreadable line>".to_string(),
                });
                continue;
            }
        };
        let raw = raw_owned.as_str();
        if raw.trim().is_empty() {
            continue; // blank lines carry no information
        }
        let first = raw.chars().next().unwrap();
        if first == ' ' || first == '\t' {
            // Continuation of the previous message.
            match entries.last_mut() {
                Some(prev) => {
                    prev.message.push(' ');
                    prev.message.push_str(raw.trim());
                }
                None => warnings.push(ParseWarning {
                    line_no,
                    content: raw.to_string(),
                }),
            }
            continue;
        }
        // Entry shape wins over header matching: a real entry
        // whose message mentions e.g. "slog2 buffer" must not be
        // swallowed as metadata.
        match parse_entry_line(raw) {
            Some(entry) => entries.push(entry),
            None => match classify_header(raw) {
                Some(epoch) => {
                    if header_epoch.is_none() {
                        header_epoch = epoch;
                    }
                }
                None => warnings.push(ParseWarning {
                    line_no,
                    content: raw.to_string(),
                }),
            },
        }
    }

    let mut session = LogSession {
        source_path: source_path.to_string(),
        entries,
        parse_warnings: warnings,
        line_count,
        time_span_ms: 0,
        components_seen: Vec::new(),
        boot_epoch: boot_epoch_override.or(header_epoch),
        session_warning: false,
        single_timestamp: false,
    };
    session.recompute_stats();
    session.apply_boot_epoch();
    session.session_warning = session.warning_fraction() > 0.10;
    session
}

/// Run `traceprinter` over a `.kev` file and return its stdout
/// text. Errors when the tool is missing or fails.
fn traceprinter_text(path: &Path) -> Result<String, String> {
    match Command::new("traceprinter").arg(path).output() {
        Ok(out) => {
            if out.status.success() {
                Ok(String::from_utf8_lossy(&out.stdout).into_owned())
            } else {
                Err(format!(
                    "traceprinter failed on '{}': {}",
                    path.display(),
                    String::from_utf8_lossy(&out.stderr).trim()
                ))
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(format!(
            "converting '{}' requires the `traceprinter` executable, which was not found on PATH (install the QNX SDP traceprinter or convert the .kev file to text first)",
            path.display()
        )),
        Err(e) => Err(format!("failed to run traceprinter on '{}': {e}", path.display())),
    }
}

fn load_one_text(path: &Path, boot_epoch: Option<i64>) -> Result<LogSession, String> {
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("kev"))
    {
        // traceprinter's stdout is materialised by Command::output
        // inherently; the text-file path below streams instead.
        let text = traceprinter_text(path)?;
        Ok(parse_slog2_text(
            &text,
            &path.display().to_string(),
            boot_epoch,
        ))
    } else {
        // Streaming parse (spec 16.5.4): line-by-line through a
        // buffered reader, never the whole file as one String.
        let file = std::fs::File::open(path)
            .map_err(|e| format!("cannot read log file '{}': {e}", path.display()))?;
        let reader = std::io::BufReader::new(file);
        Ok(ingest_lines(
            reader.lines(),
            &path.display().to_string(),
            boot_epoch,
        ))
    }
}

/// Load a log session from a text file, a `.kev` file, or a
/// directory of `.txt`/`.kev` files (single merged session,
/// entries sorted by timestamp). `Err` when the input cannot
/// be read, a `.kev` cannot be converted, or no entries parse.
pub fn load_session(path: &Path, boot_epoch: Option<i64>) -> Result<LogSession, String> {
    if !path.exists() {
        return Err(format!(
            "cannot read log input '{}': path does not exist",
            path.display()
        ));
    }
    if path.is_dir() {
        let mut files: Vec<PathBuf> = Vec::new();
        let rd = std::fs::read_dir(path)
            .map_err(|e| format!("cannot read directory '{}': {e}", path.display()))?;
        for ent in rd.flatten() {
            let p = ent.path();
            let is_log = p
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("txt") || e.eq_ignore_ascii_case("kev"));
            if is_log && p.is_file() {
                files.push(p);
            }
        }
        files.sort();
        if files.is_empty() {
            return Err(format!(
                "no .txt or .kev log files found in directory '{}'",
                path.display()
            ));
        }
        let mut merged = LogSession {
            source_path: path.display().to_string(),
            entries: Vec::new(),
            parse_warnings: Vec::new(),
            line_count: 0,
            time_span_ms: 0,
            components_seen: Vec::new(),
            boot_epoch,
            session_warning: false,
            single_timestamp: false,
        };
        for f in &files {
            let mut sub = load_one_text(f, boot_epoch)?;
            if merged.boot_epoch.is_none() {
                merged.boot_epoch = sub.boot_epoch;
            }
            merged.line_count += sub.line_count;
            merged.parse_warnings.append(&mut sub.parse_warnings);
            merged.entries.append(&mut sub.entries);
        }
        merged.entries.sort_by_key(|e| e.timestamp_ms);
        merged.recompute_stats();
        merged.apply_boot_epoch();
        merged.session_warning = merged.warning_fraction() > 0.10;
        if merged.entries.is_empty() {
            return Err(format!(
                "no slog2 entries could be parsed from '{}' ({} parse warnings)",
                path.display(),
                merged.parse_warnings.len()
            ));
        }
        Ok(merged)
    } else {
        let session = load_one_text(path, boot_epoch)?;
        if session.entries.is_empty() {
            return Err(format!(
                "no slog2 entries could be parsed from '{}' ({} parse warnings)",
                path.display(),
                session.parse_warnings.len()
            ));
        }
        Ok(session)
    }
}

// ------------------------------------------------------------ ISO-8601 util
// Hand-rolled minimal ISO-8601 <-> unix-ms conversion (no chrono
// dep; same precedent as foundry-migrate's timestamp formatting).
// Accepts `YYYY-MM-DD[THH:MM[:SS[.fff]]][Z|±HH:MM|±HHMM]`; a
// missing zone means UTC.

fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

fn days_from_civil(y_in: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y_in - 1 } else { y_in };
    let era = floor_div(y, 400);
    let yoe = y - era * 400;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z_in: i64) -> (i64, u32, u32) {
    let z = z_in + 719468;
    let era = floor_div(z, 146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Parse an ISO-8601 timestamp to unix milliseconds (UTC).
pub fn parse_iso8601(s: &str) -> Option<i64> {
    let s = s.trim();
    let bytes = s.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    let num = |from: usize, len: usize| -> Option<i64> {
        let part = s.get(from..from + len)?;
        if !digits_only(part) {
            return None;
        }
        part.parse().ok()
    };
    let year = num(0, 4)?;
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let month = num(5, 2)? as u32;
    let day = num(8, 2)? as u32;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut idx = 10;
    let (mut hh, mut mm, mut ss, mut ms) = (0i64, 0i64, 0i64, 0i64);
    if idx < s.len() {
        if bytes[idx] != b'T' && bytes[idx] != b' ' {
            return None;
        }
        idx += 1;
        hh = num(idx, 2)?;
        if bytes.get(idx + 2) != Some(&b':') {
            return None;
        }
        mm = num(idx + 3, 2)?;
        idx += 5;
        if hh > 23 || mm > 59 {
            return None;
        }
        if bytes.get(idx) == Some(&b':') {
            ss = num(idx + 1, 2)?;
            if ss > 60 {
                return None;
            }
            idx += 3;
        }
        if bytes.get(idx) == Some(&b'.') {
            let start = idx + 1;
            let mut end = start;
            while end < s.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end == start || end - start > 9 {
                return None;
            }
            let frac = &s[start..end];
            let scaled = format!("{:0<3}", &frac[..frac.len().min(3)]);
            ms = scaled.parse().ok()?;
            idx = end;
        }
    }
    // Zone: Z, or ±HH:MM / ±HHMM; absent = UTC.
    let mut offset_ms: i64 = 0;
    if idx < s.len() {
        match bytes[idx] {
            b'Z' | b'z' => {
                if idx + 1 != s.len() {
                    return None;
                }
            }
            b'+' | b'-' => {
                let sign: i64 = if bytes[idx] == b'-' { -1 } else { 1 };
                let rest = &s[idx + 1..];
                let (oh, om) = if rest.len() == 5 && rest.as_bytes()[2] == b':' {
                    (num(idx + 1, 2)?, num(idx + 4, 2)?)
                } else if rest.len() == 4 {
                    (num(idx + 1, 2)?, num(idx + 3, 2)?)
                } else {
                    return None;
                };
                if oh > 23 || om > 59 {
                    return None;
                }
                offset_ms = sign * (oh * 3_600_000 + om * 60_000);
            }
            _ => return None,
        }
    }
    let days = days_from_civil(year, month, day);
    Some(days * 86_400_000 + hh * 3_600_000 + mm * 60_000 + ss * 1000 + ms - offset_ms)
}

/// Format unix milliseconds as `YYYY-MM-DDTHH:MM:SS.sssZ`.
pub fn format_iso8601(ms: i64) -> String {
    let days = floor_div(ms, 86_400_000);
    let rem = ms - days * 86_400_000;
    let (y, mo, d) = civil_from_days(days);
    let hh = rem / 3_600_000;
    let mm = (rem % 3_600_000) / 60_000;
    let ss = (rem % 60_000) / 1000;
    let msec = rem % 1000;
    format!("{y:04}-{mo:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}.{msec:03}Z")
}

/// `--boot-epoch` value: unix-ms integer or ISO-8601.
pub fn parse_boot_epoch_value(s: &str) -> Option<i64> {
    let t = s.trim();
    if let Ok(v) = t.parse::<i64>() {
        if t.bytes().all(|b| b.is_ascii_digit() || b == b'-') && t.len() > 1 {
            return Some(v);
        }
    }
    parse_iso8601(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_severities_continuations_and_headers() {
        let text = concat!(
            "slog2info: dumping buffer myapp\n",
            "1000 myapp:7 S shutting down\n",
            "1010 myapp:7 C critical failure\n",
            "1020 io-sock:3 E connection refused host 10.0.0.1\n",
            "1030 io-sock:3 W link slow\n",
            "1040 io-sock:3 N notice here\n",
            "1050 io-sock:3 I started\n",
            "1060 io-sock:3 D debug one\n",
            "1070 io-sock:3 D2 debug two\n",
            "1080 io-sock:3 E multi-line\n",
            "    continued detail\n",
            "\ttabbed continuation\n",
        );
        let s = parse_slog2_text(text, "x.log", None);
        assert_eq!(s.entries.len(), 9, "{:?}", s.entries);
        assert!(s.parse_warnings.is_empty(), "{:?}", s.parse_warnings);
        let sev: Vec<Severity> = s.entries.iter().map(|e| e.severity).collect();
        assert_eq!(
            sev,
            vec![
                Severity::Shutdown,
                Severity::Critical,
                Severity::Error,
                Severity::Warning,
                Severity::Notice,
                Severity::Info,
                Severity::Debug1,
                Severity::Debug2,
                Severity::Error
            ]
        );
        assert_eq!(
            s.entries[8].message,
            "multi-line continued detail tabbed continuation"
        );
        assert_eq!(s.entries[2].component, "io-sock");
        assert_eq!(s.entries[2].thread_id, 3);
        assert_eq!(s.time_span_ms, 80);
        assert_eq!(s.components_seen, vec!["io-sock", "myapp"]);
    }

    #[test]
    fn entry_mentioning_header_words_stays_an_entry() {
        let text = "0 slogger2:1 I slog2 buffer registered\n1000 a:1 I boot sequence complete\n";
        let s = parse_slog2_text(text, "x.log", None);
        assert_eq!(s.entries.len(), 2, "{:?}", s.parse_warnings);
        assert!(s.parse_warnings.is_empty());
    }

    #[test]
    fn malformed_lines_warn_and_parsing_continues() {
        let text = "\
garbage line one\n\
1000 a:1 I ok\n\
this is not an entry\n\
1010 a:1 E still going\n";
        let s = parse_slog2_text(text, "x.log", None);
        assert_eq!(s.entries.len(), 2);
        assert_eq!(s.parse_warnings.len(), 2);
        assert_eq!(s.parse_warnings[0].line_no, 1);
        assert_eq!(s.parse_warnings[1].content, "this is not an entry");
    }

    #[test]
    fn session_warning_over_ten_percent() {
        let mut text = String::new();
        for i in 0..8 {
            text.push_str(&format!("{i}000 a:1 I ok\n"));
        }
        text.push_str("bad one\nbad two\n"); // 2/10 = 20% warnings
        let s = parse_slog2_text(&text, "x.log", None);
        assert!(s.session_warning);
        let ok = parse_slog2_text("1000 a:1 I ok\n", "x.log", None);
        assert!(!ok.session_warning);
    }

    #[test]
    fn boot_epoch_from_header_and_wall_time() {
        let text = "\
slog2info boot epoch 1700000000000\n\
5000 a:1 I hello\n";
        let s = parse_slog2_text(text, "x.log", None);
        assert_eq!(s.boot_epoch, Some(1_700_000_000_000));
        assert_eq!(s.entries[0].wall_time, Some(1_700_000_005_000));
        // Override wins.
        let s2 = parse_slog2_text(text, "x.log", Some(1000));
        assert_eq!(s2.entries[0].wall_time, Some(6000));
    }

    #[test]
    fn iso8601_roundtrip_and_offsets() {
        let ms = parse_iso8601("2023-11-14T22:13:20.123Z").unwrap();
        assert_eq!(ms, 1_700_000_000_123);
        assert_eq!(format_iso8601(ms), "2023-11-14T22:13:20.123Z");
        // +02:00 offset: local 00:13:20 next day == 22:13:20Z prev day.
        let off = parse_iso8601("2023-11-15T00:13:20+02:00").unwrap();
        assert_eq!(off, 1_700_000_000_000);
        assert_eq!(parse_iso8601("2023-11-14").unwrap(), 1_699_920_000_000);
        assert!(parse_iso8601("not a date").is_none());
        assert!(parse_iso8601("2023-13-01T00:00:00Z").is_none());
        assert_eq!(
            parse_boot_epoch_value("1700000000000"),
            Some(1_700_000_000_000)
        );
        assert_eq!(
            parse_boot_epoch_value("2023-11-14T22:13:20Z"),
            Some(1_700_000_000_000)
        );
    }

    #[test]
    fn directory_merge_and_missing_inputs() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("b.txt"), "2000 b:1 I second file\n").unwrap();
        std::fs::write(tmp.path().join("a.txt"), "1000 a:1 I first file\n").unwrap();
        std::fs::write(tmp.path().join("ignore.md"), "not a log\n").unwrap();
        let s = load_session(tmp.path(), None).unwrap();
        assert_eq!(s.entries.len(), 2);
        assert_eq!(s.entries[0].component, "a");
        assert_eq!(s.entries[1].component, "b");

        assert!(load_session(&tmp.path().join("nope.log"), None).is_err());
        let empty = tempfile::tempdir().unwrap();
        assert!(load_session(empty.path(), None).is_err());
        let junk = tmp.path().join("junk.txt");
        std::fs::write(&junk, "total junk\nmore junk\n").unwrap();
        assert!(load_session(&junk, None).is_err());
    }

    #[test]
    fn kev_without_traceprinter_is_clear_error() {
        // This host has no traceprinter; where one exists the
        // subprocess path runs instead (NOT VERIFIED there).
        let tmp = tempfile::tempdir().unwrap();
        let kev = tmp.path().join("capture.kev");
        std::fs::write(&kev, b"\x00\x01\x02binary").unwrap();
        match load_session(&kev, None) {
            Ok(_) => { /* traceprinter present and converted */ }
            Err(e) => assert!(e.contains("traceprinter"), "{e}"),
        }
    }
}
