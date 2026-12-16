//! §7.2.7 log analyzer report renderers: terminal / markdown /
//! html / json, six sections. HTML reuses the markdown source
//! via pulldown-cmark with `<details>` wrapping of `###` groups
//! (shared with the buildfile renderer, §7.3).

use std::fmt::Write as _;

use crate::loganalysis::{HealthVerdict, LogAnalysis, TrendDirection};
use crate::output::RenderOptions;
use crate::slog2::{format_iso8601, LogSession, Severity};

/// Owned report data for the log analyzer.
pub struct LogReport {
    pub source_path: String,
    pub entry_count: usize,
    pub components_seen: Vec<String>,
    pub time_span_ms: u64,
    pub first_ts_ms: u64,
    pub last_ts_ms: u64,
    pub parse_warning_count: usize,
    pub session_warning: bool,
    pub single_timestamp: bool,
    pub boot_epoch: Option<i64>,
    pub analysis: LogAnalysis,
}

impl LogReport {
    pub fn new(session: &LogSession, analysis: LogAnalysis) -> Self {
        let mut first = 0u64;
        let mut last = 0u64;
        if !session.entries.is_empty() {
            first = session
                .entries
                .iter()
                .map(|e| e.timestamp_ms)
                .min()
                .unwrap_or(0);
            last = session
                .entries
                .iter()
                .map(|e| e.timestamp_ms)
                .max()
                .unwrap_or(0);
        }
        LogReport {
            source_path: session.source_path.clone(),
            entry_count: session.entries.len(),
            components_seen: session.components_seen.clone(),
            time_span_ms: session.time_span_ms,
            first_ts_ms: first,
            last_ts_ms: last,
            parse_warning_count: session.parse_warnings.len(),
            session_warning: session.session_warning,
            single_timestamp: session.single_timestamp,
            boot_epoch: session.boot_epoch,
            analysis,
        }
    }
}

fn humanize_span(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        let s = ms / 1000;
        let tenth = (ms % 1000) / 100;
        if tenth == 0 {
            format!("{s} s")
        } else {
            format!("{s}.{tenth} s")
        }
    } else if ms < 3_600_000 {
        format!("{}m {}s", ms / 60_000, (ms % 60_000) / 1000)
    } else {
        format!("{}h {}m", ms / 3_600_000, (ms % 3_600_000) / 60_000)
    }
}

fn group_thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Clock label for a monotonic timestamp: wall HH:MM:SS.mmm when
/// a boot epoch is known, else relative +Ns.mmm.
fn ts_label(report: &LogReport, ts_ms: u64) -> String {
    match report.boot_epoch {
        Some(epoch) => {
            let iso = format_iso8601(epoch + ts_ms as i64);
            // YYYY-MM-DDTHH:MM:SS.mmmZ -> HH:MM:SS.mmm
            iso.get(11..23).unwrap_or(&iso).to_string()
        }
        None => format!("+{}.{:03}s", ts_ms / 1000, ts_ms % 1000),
    }
}

fn pct(count: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        count as f64 * 100.0 / total as f64
    }
}

fn bar(count: u64, max: u64) -> String {
    if count == 0 || max == 0 {
        return String::new();
    }
    let n = (((count as f64 / max as f64) * 40.0).round() as usize).max(1);
    "█".repeat(n)
}

const SPARK: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

fn spark_char(v: u64, max: u64) -> char {
    if v == 0 || max == 0 {
        return ' ';
    }
    let lvl = (((v as f64 / max as f64) * 8.0).ceil() as usize).clamp(1, 8);
    SPARK[lvl - 1]
}

fn interpretation(trend_label: TrendDirection, r2: f64) -> &'static str {
    match trend_label {
        TrendDirection::Increasing if r2 >= 0.5 => {
            "Error rate is accelerating with high confidence. The system may be approaching failure — collect a longer log sample or restart the suspect component."
        }
        TrendDirection::Increasing => {
            "Error rate is trending up, but the fit is weak (erratic) — interpret with caution."
        }
        TrendDirection::Decreasing => {
            "Error rate is decreasing — the system appears to be recovering."
        }
        TrendDirection::Stable => "Error rate is flat — no significant trend over the session.",
    }
}

// ---------------------------------------------------------------- terminal

pub fn render_terminal(report: &LogReport, opts: &RenderOptions) -> String {
    let mut out = String::new();
    let bold = |s: &str| {
        if opts.color {
            format!("\x1b[1m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    };
    let _ = writeln!(
        out,
        "{}",
        bold(&format!("Slog2 log analysis: {}", report.source_path))
    );
    let _ = writeln!(
        out,
        "Entries: {} · Components: {} · Span: {} · Parse warnings: {}",
        report.entry_count,
        report.components_seen.len(),
        humanize_span(report.time_span_ms),
        report.parse_warning_count
    );

    // 1. Session summary
    let a = &report.analysis;
    let _ = writeln!(out, "\n{}", bold("1. SESSION SUMMARY"));
    // §7.3 shared verdict display (same styling helper as 7A).
    let styled_label = if opts.color {
        format!(
            "\x1b[1m\x1b[{}m{}\x1b[0m",
            crate::report::verdict_ansi_code(a.verdict.verdict.label()),
            a.verdict.verdict.label()
        )
    } else {
        a.verdict.verdict.label().to_string()
    };
    let _ = writeln!(
        out,
        "{} Verdict: {} ({})",
        a.verdict.verdict.glyph(),
        styled_label,
        a.verdict.confidence.label()
    );
    if a.verdict.triggers.is_empty() {
        let _ = writeln!(out, "   Triggers: none");
    } else {
        let _ = writeln!(out, "   Triggers:");
        for t in &a.verdict.triggers {
            let _ = writeln!(out, "   - {t}");
        }
    }
    if report.session_warning {
        let _ = writeln!(
            out,
            "   ⚠ SessionWarning: over 10% of lines failed to parse — verify the slog2info command line used to generate this file"
        );
    }
    if report.single_timestamp {
        let _ = writeln!(out, "   (single-timestamp session — timeline omitted)");
    }

    // 2. Severity histogram
    let _ = writeln!(out, "\n{}", bold("2. SEVERITY HISTOGRAM"));
    let max_count = a.histogram.iter().copied().max().unwrap_or(0);
    let total = report.entry_count as u64;
    let _ = writeln!(out, "   {:<9} {:>6} {:>6}  Bar", "Severity", "Count", "Pct");
    for sev in Severity::ALL {
        let c = a.histogram[sev.index()];
        let _ = writeln!(
            out,
            "   {:<9} {:>6} {:>5.1}%  {}",
            sev.label(),
            c,
            pct(c, total),
            bar(c, max_count)
        );
    }

    // 3. Timeline chart
    let _ = writeln!(out, "\n{}", bold("3. TIMELINE"));
    if a.timeline.single_timestamp {
        let _ = writeln!(out, "   (single-timestamp session — no timeline)");
    } else {
        let t = &a.timeline;
        let tmax = t.buckets.iter().map(|b| b.total).max().unwrap_or(0);
        let total_row: String = t
            .buckets
            .iter()
            .map(|b| spark_char(b.total, tmax))
            .collect();
        let error_row: String = t
            .buckets
            .iter()
            .map(|b| if b.errors > 0 { '█' } else { '░' })
            .collect();
        let _ = writeln!(
            out,
            "   Time →  [{} … {}]  ({} buckets)",
            ts_label(report, report.first_ts_ms),
            ts_label(report, report.last_ts_ms),
            t.buckets.len()
        );
        let _ = writeln!(out, "   Total   {total_row}");
        let _ = writeln!(out, "   Error   {error_row}");
        for burst in &a.bursts {
            let idx = if t.bucket_width_ms == 0 {
                0
            } else {
                (((burst.start_ms - report.first_ts_ms) / t.bucket_width_ms) as usize)
                    .min(t.buckets.len().saturating_sub(1))
            };
            let _ = writeln!(
                out,
                "{}↑ Burst detected: {} – {}",
                " ".repeat(10 + idx),
                ts_label(report, burst.start_ms),
                ts_label(report, burst.end_ms)
            );
        }
    }

    // 4. Burst events
    let _ = writeln!(
        out,
        "\n{}",
        bold(&format!("4. BURST EVENTS ({})", a.bursts.len()))
    );
    if a.bursts.is_empty() {
        let _ = writeln!(out, "   (none)");
    }
    for (i, b) in a.bursts.iter().enumerate() {
        let _ = writeln!(
            out,
            "\n   🔴 BURST EVENT {}  [{} – {}]",
            i + 1,
            ts_label(report, b.start_ms),
            ts_label(report, b.end_ms)
        );
        let _ = writeln!(
            out,
            "   Duration:    {} ms",
            group_thousands(b.end_ms - b.start_ms)
        );
        let _ = writeln!(
            out,
            "   Error count: {} messages ({:.1} errors/second)",
            b.count, b.peak_rate_per_sec
        );
        let _ = writeln!(out, "   Components:  {}", b.components.join(", "));
        let _ = writeln!(out, "   First msg:   \"{}\"", b.first_message);
        let _ = writeln!(
            out,
            "   Dominant:    \"{}\" ({} occurrences)",
            b.dominant_pattern, b.dominant_count
        );
        let _ = writeln!(
            out,
            "   Impact:      High-frequency errors — likely a failing subsystem or exhausted resource; check the dominant pattern above."
        );
    }

    // 5. Per-component analysis
    let _ = writeln!(out, "\n{}", bold("5. PER-COMPONENT ANALYSIS"));
    if a.components.is_empty() {
        let _ = writeln!(out, "   (no components)");
    } else {
        let _ = writeln!(
            out,
            "   {:<20} {:>8} {:>7} {:>9}  Verdict",
            "Component", "Entries", "Errors", "Rate/min"
        );
        for c in &a.components {
            let errs: u64 = c.distribution[Severity::Error.index()]
                + c.distribution[Severity::Critical.index()];
            let _ = writeln!(
                out,
                "   {:<20} {:>8} {:>7} {:>9.1}  {} {}",
                c.name,
                c.entry_count,
                errs,
                c.error_rate_per_minute,
                c.verdict.verdict.glyph(),
                c.verdict.verdict.label()
            );
        }
        for c in a
            .components
            .iter()
            .filter(|c| c.verdict.verdict != HealthVerdict::Healthy)
        {
            let _ = writeln!(
                out,
                "\n   ── {} {} {} ──",
                c.name,
                c.verdict.verdict.glyph(),
                c.verdict.verdict.label()
            );
            let dist: Vec<String> = Severity::ALL
                .iter()
                .filter(|s| c.distribution[s.index()] > 0)
                .map(|s| format!("{} {}", s.label(), c.distribution[s.index()]))
                .collect();
            let _ = writeln!(out, "   Severity: {}", dist.join(" · "));
            if !c.top_patterns.is_empty() {
                let _ = writeln!(out, "   Top error patterns:");
                for (p, n) in &c.top_patterns {
                    let _ = writeln!(out, "     - \"{p}\" ×{n}");
                }
            }
            if !c.verdict.triggers.is_empty() {
                let _ = writeln!(out, "   Triggers: {}", c.verdict.triggers.join("; "));
            }
        }
    }

    // 6. Rate trend
    let _ = writeln!(out, "\n{}", bold("6. RATE TREND"));
    let tr = &a.trend;
    let _ = writeln!(
        out,
        "Error Rate Trend: {} {}  (slope: {:+.2} errors/min/min, R²: {:.2})",
        tr.direction.glyph(),
        tr.direction.label(),
        tr.slope,
        tr.r_squared
    );
    let _ = writeln!(
        out,
        "Interpretation:   {}",
        interpretation(tr.direction, tr.r_squared)
    );
    out
}

// ---------------------------------------------------------------- markdown

pub fn render_markdown(report: &LogReport, _opts: &RenderOptions) -> String {
    let mut out = String::new();
    let a = &report.analysis;
    let _ = writeln!(out, "# Slog2 log analysis: `{}`", report.source_path);
    let _ = writeln!(
        out,
        "\n**Entries:** {} · **Components:** {} · **Span:** {} · **Parse warnings:** {}",
        report.entry_count,
        report.components_seen.len(),
        humanize_span(report.time_span_ms),
        report.parse_warning_count
    );

    // 1. Session summary
    let _ = writeln!(out, "\n## 1. Session Summary\n");
    let _ = writeln!(
        out,
        "**Verdict:** {} {} ({})",
        a.verdict.verdict.glyph(),
        a.verdict.verdict.label(),
        a.verdict.confidence.label()
    );
    if a.verdict.triggers.is_empty() {
        let _ = writeln!(out, "\n**Triggers:** none");
    } else {
        let _ = writeln!(out, "\n**Triggers:**");
        for t in &a.verdict.triggers {
            let _ = writeln!(out, "- {t}");
        }
    }
    if report.session_warning {
        let _ = writeln!(
            out,
            "\n> ⚠ **SessionWarning:** over 10% of lines failed to parse — verify the slog2info command line used to generate this file."
        );
    }
    if report.single_timestamp {
        let _ = writeln!(out, "\n_Single-timestamp session — timeline omitted._");
    }

    // 2. Severity histogram
    let _ = writeln!(out, "\n## 2. Severity Histogram\n");
    let max_count = a.histogram.iter().copied().max().unwrap_or(0);
    let total = report.entry_count as u64;
    let _ = writeln!(out, "| Severity | Count | Pct | Bar |");
    let _ = writeln!(out, "|---|---:|---:|---|");
    for sev in Severity::ALL {
        let c = a.histogram[sev.index()];
        let _ = writeln!(
            out,
            "| {} | {} | {:.1}% | {} |",
            sev.label(),
            c,
            pct(c, total),
            bar(c, max_count)
        );
    }

    // 3. Timeline (table cells with intensity values per §7.2.7)
    let _ = writeln!(out, "\n## 3. Timeline\n");
    if a.timeline.single_timestamp {
        let _ = writeln!(out, "_Single-timestamp session — no timeline._");
    } else {
        let t = &a.timeline;
        let tmax = t.buckets.iter().map(|b| b.total).max().unwrap_or(0);
        let _ = writeln!(out, "| Bucket | Start | Total | Errors | Intensity |");
        let _ = writeln!(out, "|---:|---|---:|---:|---|");
        for (i, b) in t.buckets.iter().enumerate() {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} |",
                i,
                ts_label(report, b.start_ms),
                b.total,
                b.errors,
                spark_char(b.total, tmax)
            );
        }
        for (i, burst) in a.bursts.iter().enumerate() {
            let _ = writeln!(
                out,
                "\n- 🔴 Burst {} detected: {} – {}",
                i + 1,
                ts_label(report, burst.start_ms),
                ts_label(report, burst.end_ms)
            );
        }
    }

    // 4. Burst events
    let _ = writeln!(out, "\n## 4. Burst Events ({})\n", a.bursts.len());
    if a.bursts.is_empty() {
        let _ = writeln!(out, "_None._");
    }
    for (i, b) in a.bursts.iter().enumerate() {
        let _ = writeln!(
            out,
            "### 🔴 Burst {} [{} – {}]\n",
            i + 1,
            ts_label(report, b.start_ms),
            ts_label(report, b.end_ms)
        );
        let _ = writeln!(
            out,
            "- **Duration:** {} ms",
            group_thousands(b.end_ms - b.start_ms)
        );
        let _ = writeln!(
            out,
            "- **Error count:** {} messages ({:.1} errors/second)",
            b.count, b.peak_rate_per_sec
        );
        let _ = writeln!(out, "- **Components:** {}", b.components.join(", "));
        let _ = writeln!(out, "- **First msg:** \"{}\"", b.first_message);
        let _ = writeln!(
            out,
            "- **Dominant:** \"{}\" ({} occurrences)",
            b.dominant_pattern, b.dominant_count
        );
        let _ = writeln!(
            out,
            "- **Impact:** High-frequency errors — likely a failing subsystem or exhausted resource; check the dominant pattern above."
        );
    }

    // 5. Per-component analysis
    let _ = writeln!(out, "\n## 5. Per-Component Analysis\n");
    if a.components.is_empty() {
        let _ = writeln!(out, "_No components._");
    } else {
        let _ = writeln!(out, "| Component | Entries | Errors | Rate/min | Verdict |");
        let _ = writeln!(out, "|---|---:|---:|---:|---|");
        for c in &a.components {
            let errs: u64 = c.distribution[Severity::Error.index()]
                + c.distribution[Severity::Critical.index()];
            let _ = writeln!(
                out,
                "| {} | {} | {} | {:.1} | {} {} |",
                c.name,
                c.entry_count,
                errs,
                c.error_rate_per_minute,
                c.verdict.verdict.glyph(),
                c.verdict.verdict.label()
            );
        }
        for c in a
            .components
            .iter()
            .filter(|c| c.verdict.verdict != HealthVerdict::Healthy)
        {
            let _ = writeln!(
                out,
                "\n### {} {} {}\n",
                c.name,
                c.verdict.verdict.glyph(),
                c.verdict.verdict.label()
            );
            let dist: Vec<String> = Severity::ALL
                .iter()
                .filter(|s| c.distribution[s.index()] > 0)
                .map(|s| format!("{} {}", s.label(), c.distribution[s.index()]))
                .collect();
            let _ = writeln!(out, "- **Severity:** {}", dist.join(" · "));
            if !c.top_patterns.is_empty() {
                let _ = writeln!(out, "- **Top error patterns:**");
                for (p, n) in &c.top_patterns {
                    let _ = writeln!(out, "  - \"{p}\" ×{n}");
                }
            }
            if !c.verdict.triggers.is_empty() {
                let _ = writeln!(out, "- **Triggers:** {}", c.verdict.triggers.join("; "));
            }
        }
    }

    // 6. Rate trend
    let tr = &a.trend;
    let _ = writeln!(out, "\n## 6. Rate Trend\n");
    let _ = writeln!(
        out,
        "**Error Rate Trend:** {} {} (slope: {:+.2} errors/min/min, R²: {:.2})",
        tr.direction.glyph(),
        tr.direction.label(),
        tr.slope,
        tr.r_squared
    );
    let _ = writeln!(out, "\n{}", interpretation(tr.direction, tr.r_squared));
    out
}

// --------------------------------------------------------------------- html

/// Wrap each `<h3>…</h3>` group in `<details open><summary>…`
/// so HTML reports get collapsible sections (DoD). Shared with
/// the buildfile renderer (§7.3).
pub(crate) fn wrap_h3_details(html: &str) -> String {
    let first = match html.find("<h3>") {
        Some(i) => i,
        None => return html.to_string(),
    };
    let mut out = String::with_capacity(html.len() + 64);
    out.push_str(&html[..first]);
    let mut rest = &html[first..];
    while let Some(start) = rest.find("<h3>") {
        let segment_full = &rest[start..];
        let seg_len = segment_full[4..]
            .find("<h3>")
            .map(|i| i + 4)
            .unwrap_or(segment_full.len());
        let segment = &segment_full[..seg_len];
        let h_end = segment.find("</h3>").unwrap_or(segment.len());
        let heading = &segment[4..h_end];
        out.push_str("<details open><summary>");
        out.push_str(heading);
        out.push_str("</summary>");
        out.push_str(segment);
        out.push_str("</details>\n");
        rest = &segment_full[seg_len..];
    }
    out.push_str(rest);
    out
}

const HTML_CSS: &str = "body{font-family:system-ui,sans-serif;margin:2em auto;max-width:60em;padding:0 1em;color:#1a1a1a;line-height:1.5}header{border-bottom:2px solid #333;padding-bottom:.5em}table{border-collapse:collapse;margin:1em 0}th,td{border:1px solid #999;padding:.3em .6em;text-align:left}code{background:#f0f0f0;padding:.1em .3em;border-radius:3px}pre{background:#f6f6f6;padding:.6em;overflow-x:auto}pre code{background:none}h2{margin-top:1.6em}details{margin:.6em 0}summary{cursor:pointer;font-weight:600}";

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn render_html(report: &LogReport, opts: &RenderOptions) -> String {
    let markdown = render_markdown(report, opts);
    let mut body = String::new();
    let options = pulldown_cmark::Options::ENABLE_TABLES;
    pulldown_cmark::html::push_html(
        &mut body,
        pulldown_cmark::Parser::new_ext(&markdown, options),
    );
    let body = wrap_h3_details(&body);
    let v = &report.analysis.verdict.verdict;
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>Slog2 log analysis — {}</title>\n<style>{}</style>\n</head>\n<body>\n<header><h1>Slog2 log analysis</h1><p>{} {} — {}</p></header>\n<main>\n{}\n</main>\n</body>\n</html>\n",
        html_escape(&report.source_path),
        HTML_CSS,
        v.glyph(),
        v.label(),
        html_escape(report.analysis.verdict.confidence.label()),
        body
    )
}

// --------------------------------------------------------------------- json

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn jstr(s: &str) -> String {
    format!("\"{}\"", json_escape(s))
}

fn jnum(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{v:.1}")
    } else {
        format!("{v:.4}")
    }
}

fn jstr_list(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|s| jstr(s)).collect();
    format!("[{}]", inner.join(", "))
}

fn verdict_json(v: &crate::loganalysis::VerdictInfo) -> String {
    format!(
        "{{\"level\": {}, \"confidence\": {}, \"triggers\": {}}}",
        jstr(v.verdict.label()),
        jstr(v.confidence.label()),
        jstr_list(&v.triggers)
    )
}

pub fn render_json(report: &LogReport) -> String {
    let a = &report.analysis;
    let mut out = String::new();
    out.push_str("{\n");
    let _ = writeln!(out, "  \"tool\": \"foundry-analyze logs\",");
    let _ = writeln!(out, "  \"tool_id\": \"{}\",", crate::report::TOOL_ID_LOGS);
    let _ = writeln!(out, "  \"schema_version\": 1,");
    let _ = writeln!(out, "  \"verdict\": {},", verdict_json(&a.verdict));
    let _ = writeln!(
        out,
        "  \"summary\": {{\"source\": {}, \"entries\": {}, \"components\": {}, \"time_span_ms\": {}, \"parse_warnings\": {}, \"session_warning\": {}, \"single_timestamp\": {}}},",
        jstr(&report.source_path),
        report.entry_count,
        report.components_seen.len(),
        report.time_span_ms,
        report.parse_warning_count,
        report.session_warning,
        report.single_timestamp
    );
    let boot = match report.boot_epoch {
        Some(v) => v.to_string(),
        None => "null".to_string(),
    };
    let _ = writeln!(
        out,
        "  \"session\": {{\"source_path\": {}, \"entry_count\": {}, \"parse_warnings\": {}, \"time_span_ms\": {}, \"components_seen\": {}, \"boot_epoch\": {}}},",
        jstr(&report.source_path),
        report.entry_count,
        report.parse_warning_count,
        report.time_span_ms,
        jstr_list(&report.components_seen),
        boot
    );

    // histogram
    let total = report.entry_count as u64;
    out.push_str("  \"histogram\": [");
    for (i, sev) in Severity::ALL.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('\n');
        let c = a.histogram[sev.index()];
        let _ = write!(
            out,
            "    {{\"severity\": {}, \"count\": {}, \"pct\": {}}}",
            jstr(sev.label()),
            c,
            jnum(pct(c, total))
        );
    }
    out.push_str("\n  ],\n");

    // per-component histogram (object of objects, sorted keys)
    out.push_str("  \"per_component_histogram\": {");
    for (idx, (name, dist)) in a.per_component.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push('\n');
        let mut inner = String::new();
        for (j, sev) in Severity::ALL.iter().enumerate() {
            if j > 0 {
                inner.push_str(", ");
            }
            let _ = write!(inner, "{}: {}", jstr(sev.label()), dist[sev.index()]);
        }
        let _ = write!(out, "    {}: {{{inner}}}", jstr(name));
    }
    if !a.per_component.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("},\n");

    // timeline
    let _ = writeln!(
        out,
        "  \"timeline\": {{\"single_timestamp\": {}, \"bucket_width_ms\": {}, \"buckets\": [",
        a.timeline.single_timestamp, a.timeline.bucket_width_ms
    );
    for (i, b) in a.timeline.buckets.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('\n');
        let _ = write!(
            out,
            "    {{\"start_ms\": {}, \"total\": {}, \"errors\": {}}}",
            b.start_ms, b.total, b.errors
        );
    }
    if !a.timeline.buckets.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("]},\n");

    // bursts
    out.push_str("  \"bursts\": [");
    for (i, b) in a.bursts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('\n');
        let _ = write!(
            out,
            "    {{\"start_ms\": {}, \"end_ms\": {}, \"count\": {}, \"peak_rate_per_sec\": {}, \"components\": {}, \"first_message\": {}, \"dominant_pattern\": {}, \"dominant_count\": {}}}",
            b.start_ms,
            b.end_ms,
            b.count,
            jnum(b.peak_rate_per_sec),
            jstr_list(&b.components),
            jstr(&b.first_message),
            jstr(&b.dominant_pattern),
            b.dominant_count
        );
    }
    if !a.bursts.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("],\n");

    // components
    out.push_str("  \"components\": [");
    for (i, c) in a.components.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('\n');
        let mut dist = String::new();
        for (j, sev) in Severity::ALL.iter().enumerate() {
            if j > 0 {
                dist.push_str(", ");
            }
            let _ = write!(
                dist,
                "{}: {}",
                jstr(sev.label()),
                c.distribution[sev.index()]
            );
        }
        let patterns: Vec<String> = c
            .top_patterns
            .iter()
            .map(|(p, n)| format!("{{\"pattern\": {}, \"count\": {n}}}", jstr(p)))
            .collect();
        let _ = write!(
            out,
            "    {{\"name\": {}, \"entries\": {}, \"distribution\": {{{dist}}}, \"error_rate_per_minute\": {}, \"first_seen_ms\": {}, \"last_seen_ms\": {}, \"verdict\": {}, \"top_patterns\": [{}]}}",
            jstr(&c.name),
            c.entry_count,
            jnum(c.error_rate_per_minute),
            c.first_seen_ms,
            c.last_seen_ms,
            verdict_json(&c.verdict),
            patterns.join(", ")
        );
    }
    if !a.components.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("],\n");

    let _ = writeln!(
        out,
        "  \"trend\": {{\"slope\": {}, \"intercept\": {}, \"r_squared\": {}, \"direction\": {}}}",
        jnum(a.trend.slope),
        jnum(a.trend.intercept),
        jnum(a.trend.r_squared),
        jstr(a.trend.direction.label().to_uppercase().as_str())
    );
    out.push_str("}\n");
    out
}

/// Convenience library entry for future phases (trace/dashboard
/// call this instead of duplicating parse+analyze logic, §7.4).
pub fn analyze_session(
    session: &LogSession,
    opts: &crate::loganalysis::AnalysisOptions,
) -> LogReport {
    let analysis = crate::loganalysis::analyze(session, opts);
    LogReport::new(session, analysis)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loganalysis::AnalysisOptions;
    use crate::slog2::parse_slog2_text;

    fn sample() -> LogReport {
        let mut text = String::new();
        text.push_str("0 bg:1 E background error\n");
        for i in 0..20u64 {
            text.push_str(&format!(
                "{} myapp:1 E connection refused to host 10.0.0.1 port {}\n",
                100_000 + i * 1500,
                8000 + i
            ));
        }
        for i in 0..30u64 {
            text.push_str(&format!("{} myapp:1 I ok\n", 200_000 + i * 1000));
        }
        text.push_str("400000 bg:1 E background error\n");
        let opts = RenderOptions::default();
        let _ = &opts;
        let session = parse_slog2_text(&text, "demo.log", None);
        analyze_session(&session, &AnalysisOptions::default())
    }

    #[test]
    fn terminal_has_six_sections() {
        let r = sample();
        let text = render_terminal(&r, &RenderOptions::default());
        for marker in [
            "1. SESSION SUMMARY",
            "2. SEVERITY HISTOGRAM",
            "3. TIMELINE",
            "4. BURST EVENTS",
            "5. PER-COMPONENT ANALYSIS",
            "6. RATE TREND",
        ] {
            assert!(text.contains(marker), "missing {marker}:\n{text}");
        }
        assert!(text.contains("BURST EVENT 1"), "{text}");
        assert!(text.contains("CRITICAL"), "{text}");
        assert!(text.contains("█"), "histogram bar:\n{text}");
    }

    #[test]
    fn markdown_html_json_shapes() {
        let r = sample();
        let md = render_markdown(&r, &RenderOptions::default());
        assert!(md.contains("## 2. Severity Histogram"), "{md}");
        assert!(md.contains("| ERROR |"), "{md}");
        assert!(md.contains("Burst 1"), "{md}");

        let html = render_html(&r, &RenderOptions::default());
        assert!(html.starts_with("<!DOCTYPE html>"), "{html}");
        assert!(html.contains("<details open>"), "collapsible:\n{html}");
        assert!(html.contains("<summary>"), "{html}");
        assert!(
            !html.contains("http://") && !html.contains("https://"),
            "self-contained:\n{html}"
        );

        let json = render_json(&r);
        assert!(json.contains("\"tool_id\": \"analyze-logs\""), "{json}");
        assert!(json.contains("\"bursts\": ["), "{json}");
        assert!(json.contains("\"dominant_pattern\""), "{json}");
        assert!(json.contains("\"trend\""), "{json}");
        assert!(json.contains("\"per_component_histogram\""), "{json}");
    }

    #[test]
    fn wrap_h3_details_groups() {
        let html = "<p>x</p><h2>S</h2><h3>Alpha</h3><p>a</p><h3>Beta</h3><p>b</p>";
        let wrapped = wrap_h3_details(html);
        assert!(wrapped.starts_with("<p>x</p><h2>S</h2>"));
        assert!(wrapped.contains("<details open><summary>Alpha</summary><h3>Alpha</h3>"));
        assert!(wrapped.contains("<details open><summary>Beta</summary><h3>Beta</h3>"));
        assert_eq!(wrapped.matches("</details>").count(), 2);
        assert_eq!(wrap_h3_details("<p>no h3</p>"), "<p>no h3</p>");
    }
}
