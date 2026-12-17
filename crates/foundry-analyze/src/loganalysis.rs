//! §7.2.2–7.2.6 log analysis: severity histograms, timeline
//! buckets, sliding-window burst detection with dominant
//! message patterns, the HEALTHY/DEGRADED/CRITICAL verdict
//! decision tree with confidence, per-component analysis, and
//! least-squares rate-trend regression. All deterministic:
//! the same session always yields the same verdict.

use std::collections::BTreeMap;

use crate::slog2::{LogEntry, LogSession, Severity};

/// Tunables for burst detection + verdict (§7.0 defaults).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnalysisOptions {
    pub window_ms: u64,
    pub burst_threshold: usize,
    pub critical_threshold: usize,
}

impl Default for AnalysisOptions {
    fn default() -> Self {
        AnalysisOptions {
            window_ms: 60_000,
            burst_threshold: 10,
            critical_threshold: 1,
        }
    }
}

/// One timeline bucket (§7.2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimelineBucket {
    pub start_ms: u64,
    pub total: u64,
    /// ERROR + CRITICAL count.
    pub errors: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    pub buckets: Vec<TimelineBucket>,
    pub bucket_width_ms: u64,
    /// True when span == 0 (no timeline is generated).
    pub single_timestamp: bool,
}

/// A detected error burst (§7.2.3).
#[derive(Debug, Clone, PartialEq)]
pub struct BurstEvent {
    pub start_ms: u64,
    pub end_ms: u64,
    pub count: usize,
    /// Messages/second across the burst span.
    pub peak_rate_per_sec: f64,
    pub components: Vec<String>,
    pub first_message: String,
    pub dominant_pattern: String,
    pub dominant_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthVerdict {
    Healthy,
    Degraded,
    Critical,
}

impl HealthVerdict {
    pub fn label(self) -> &'static str {
        match self {
            HealthVerdict::Healthy => "HEALTHY",
            HealthVerdict::Degraded => "DEGRADED",
            HealthVerdict::Critical => "CRITICAL",
        }
    }
    pub fn glyph(self) -> &'static str {
        match self {
            HealthVerdict::Healthy => "🟢",
            HealthVerdict::Degraded => "🟡",
            HealthVerdict::Critical => "🔴",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    Low,
    Medium,
    High,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Confidence::Low => "LOW CONFIDENCE",
            Confidence::Medium => "MEDIUM CONFIDENCE",
            Confidence::High => "HIGH CONFIDENCE",
        }
    }
}

/// Verdict + confidence + the triggers that fired (§7.2.4).
#[derive(Debug, Clone, PartialEq)]
pub struct VerdictInfo {
    pub verdict: HealthVerdict,
    pub confidence: Confidence,
    pub triggers: Vec<String>,
}

/// Per-component summary (§7.2.5).
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentSummary {
    pub name: String,
    pub entry_count: usize,
    /// Per-severity counts indexed by `Severity::index`.
    pub distribution: [u64; 8],
    pub error_rate_per_minute: f64,
    pub first_seen_ms: u64,
    pub last_seen_ms: u64,
    pub verdict: VerdictInfo,
    /// Top normalized error patterns (pattern, count), desc.
    pub top_patterns: Vec<(String, usize)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrendDirection {
    Increasing,
    Stable,
    Decreasing,
}

impl TrendDirection {
    pub fn label(self) -> &'static str {
        match self {
            TrendDirection::Increasing => "INCREASING",
            TrendDirection::Stable => "STABLE",
            TrendDirection::Decreasing => "DECREASING",
        }
    }
    pub fn glyph(self) -> &'static str {
        match self {
            TrendDirection::Increasing => "📈",
            TrendDirection::Stable => "➡️",
            TrendDirection::Decreasing => "📉",
        }
    }
}

/// Least-squares rate trend over 10 buckets (§7.2.6).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trend {
    pub slope: f64,
    pub intercept: f64,
    pub r_squared: f64,
    pub direction: TrendDirection,
}

/// Full analysis of one session.
#[derive(Debug, Clone, PartialEq)]
pub struct LogAnalysis {
    /// Global per-severity counts indexed by `Severity::index`.
    pub histogram: [u64; 8],
    pub per_component: BTreeMap<String, [u64; 8]>,
    pub timeline: Timeline,
    pub bursts: Vec<BurstEvent>,
    pub verdict: VerdictInfo,
    pub components: Vec<ComponentSummary>,
    pub trend: Trend,
}

/// Normalize a message for pattern grouping (§7.2.3): first 40
/// chars, digit-runs replaced with `<N>`, trailing punctuation
/// stripped.
pub fn normalize_pattern(message: &str) -> String {
    let prefix: String = message.chars().take(40).collect();
    let mut out = String::with_capacity(prefix.len());
    let mut chars = prefix.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            out.push_str("<N>");
            while chars.peek().is_some_and(|n| n.is_ascii_digit()) {
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    let trimmed = out.trim_end();
    let stripped = trimmed.trim_end_matches(|c: char| ".,;:!?".contains(c));
    stripped.to_string()
}

/// Group messages by normalized pattern; returns (pattern,
/// count) sorted by count desc, first-seen order breaking ties.
pub fn dominant_patterns<'a>(messages: impl Iterator<Item = &'a str>) -> Vec<(String, usize)> {
    let mut order: Vec<String> = Vec::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for m in messages {
        let p = normalize_pattern(m);
        if !counts.contains_key(&p) {
            order.push(p.clone());
        }
        *counts.entry(p).or_insert(0) += 1;
    }
    let mut grouped: Vec<(String, usize)> = counts.into_iter().collect();
    let rank: BTreeMap<String, usize> =
        order.into_iter().enumerate().map(|(i, p)| (p, i)).collect();
    grouped.sort_by(|a, b| b.1.cmp(&a.1).then(rank[&a.0].cmp(&rank[&b.0])));
    grouped
}

fn sorted_errorish(entries: &[LogEntry]) -> Vec<&LogEntry> {
    let mut v: Vec<&LogEntry> = entries
        .iter()
        .filter(|e| e.severity.is_errorish())
        .collect();
    v.sort_by_key(|e| e.timestamp_ms);
    v
}

fn errorish_bucket_counts(errorish_ts: &[u64], t0: u64, width: u64, n: usize) -> Vec<u64> {
    if width == 0 || n == 0 {
        return vec![0; n];
    }
    let mut counts = vec![0u64; n];
    for &ts in errorish_ts {
        let idx = (((ts - t0) / width) as usize).min(n - 1);
        counts[idx] += 1;
    }
    counts
}

/// Timeline bucket count per §7.2.2 span rules.
fn timeline_n(span_ms: u64) -> usize {
    if span_ms == 0 {
        0
    } else if span_ms < 1000 {
        10
    } else {
        20
    }
}

fn build_timeline(entries: &[LogEntry]) -> Timeline {
    if entries.is_empty() {
        return Timeline {
            buckets: Vec::new(),
            bucket_width_ms: 0,
            single_timestamp: true,
        };
    }
    let t0 = entries.iter().map(|e| e.timestamp_ms).min().unwrap_or(0);
    let t1 = entries.iter().map(|e| e.timestamp_ms).max().unwrap_or(0);
    let span = t1 - t0;
    let n = timeline_n(span);
    if n == 0 {
        return Timeline {
            buckets: Vec::new(),
            bucket_width_ms: 0,
            single_timestamp: true,
        };
    }
    let width = span.div_ceil(n as u64).max(1);
    let mut buckets: Vec<TimelineBucket> = (0..n)
        .map(|i| TimelineBucket {
            start_ms: t0 + i as u64 * width,
            total: 0,
            errors: 0,
        })
        .collect();
    for e in entries {
        let idx = (((e.timestamp_ms - t0) / width) as usize).min(n - 1);
        buckets[idx].total += 1;
        if e.severity.is_errorish() {
            buckets[idx].errors += 1;
        }
    }
    Timeline {
        buckets,
        bucket_width_ms: width,
        single_timestamp: false,
    }
}

/// Cap on events considered for a burst's dominant-pattern
/// computation (spec 16.4.4).
const MAX_DOMINANT_EVENTS: usize = 10_000;

/// Sliding-window burst detection (§7.2.3). On detection the
/// burst is extended to the maximal run still within the window
/// of its start, then scanning resumes after it — this matches
/// the spec's DoD case (a 20-error cluster = exactly 1 burst),
/// where the literal step-3 reading would re-report the tail.
fn detect_bursts(entries: &[LogEntry], opts: &AnalysisOptions) -> Vec<BurstEvent> {
    let e = sorted_errorish(entries);
    let mut bursts = Vec::new();
    let mut left = 0usize;
    let mut right = 0usize;
    while right < e.len() {
        while e[right].timestamp_ms - e[left].timestamp_ms > opts.window_ms {
            left += 1;
        }
        if right - left + 1 >= opts.burst_threshold {
            // Extend to the maximal window from `left`.
            let mut end = right;
            while end + 1 < e.len()
                && e[end + 1].timestamp_ms - e[left].timestamp_ms <= opts.window_ms
            {
                end += 1;
            }
            let window = &e[left..=end];
            let start_ms = window[0].timestamp_ms;
            let end_ms = window[window.len() - 1].timestamp_ms;
            let duration_s = (end_ms - start_ms) as f64 / 1000.0;
            let peak_rate = if duration_s > 0.0 {
                window.len() as f64 / duration_s
            } else {
                window.len() as f64 // 1-second floor for instant bursts
            };
            let mut comps: Vec<String> = window.iter().map(|x| x.component.clone()).collect();
            comps.sort();
            comps.dedup();
            // Spec 16.4.4/16.5.4: cap dominant-pattern work at
            // 10,000 events per burst so a pathological mega-burst
            // cannot blow up cost; burst count/span stay exact.
            let dominant_slice = &window[..window.len().min(MAX_DOMINANT_EVENTS)];
            let grouped = dominant_patterns(dominant_slice.iter().map(|x| x.message.as_str()));
            let (dominant_pattern, dominant_count) = grouped
                .first()
                .cloned()
                .unwrap_or_else(|| (String::new(), 0));
            bursts.push(BurstEvent {
                start_ms,
                end_ms,
                count: window.len(),
                peak_rate_per_sec: peak_rate,
                components: comps,
                first_message: window[0].message.clone(),
                dominant_pattern,
                dominant_count,
            });
            left = end + 1;
            right = end + 1;
            continue;
        }
        right += 1;
    }
    bursts
}

fn confidence_for(
    entry_count: usize,
    span_ms: u64,
    warning_count: usize,
    line_count: usize,
) -> Confidence {
    let warn_pct = if line_count == 0 {
        0.0
    } else {
        warning_count as f64 / line_count as f64 * 100.0
    };
    // The spec's tier predicates overlap (e.g. 30 entries over a
    // 3 s span satisfies both MEDIUM's ">=20 entries" and LOW's
    // "span < 10 s"); precedence is HIGH, then MEDIUM, else LOW.
    if entry_count >= 100 && span_ms >= 60_000 && warning_count == 0 {
        return Confidence::High;
    }
    if (entry_count >= 20 || span_ms >= 10_000) && warn_pct < 5.0 {
        return Confidence::Medium;
    }
    Confidence::Low
}

/// The §7.2.4 decision tree over one entry set (global session
/// or a single component's entries).
fn verdict_for(
    entries: &[LogEntry],
    critical_threshold: usize,
    has_burst: bool,
    warning_count: usize,
    line_count: usize,
) -> VerdictInfo {
    let crit_count = entries
        .iter()
        .filter(|e| e.severity == Severity::Critical)
        .count();
    let shutdown_count = entries
        .iter()
        .filter(|e| e.severity == Severity::Shutdown)
        .count();
    let errorish = sorted_errorish(entries);
    let errorish_count = errorish.len();
    let span_ms = if entries.is_empty() {
        0
    } else {
        let max = entries.iter().map(|e| e.timestamp_ms).max().unwrap();
        let min = entries.iter().map(|e| e.timestamp_ms).min().unwrap();
        max - min
    };

    let mut critical_triggers: Vec<String> = Vec::new();
    if crit_count >= critical_threshold && crit_count > 0 {
        critical_triggers.push(format!(
            "{crit_count} CRITICAL message(s) reaches critical_threshold {critical_threshold}"
        ));
    }
    if shutdown_count >= 1 {
        critical_triggers.push(format!("{shutdown_count} SHUTDOWN message(s) present"));
    }
    // Escalating rate: last-10% vs first-10% ERROR count > 3x
    // (equal-width windows; requires a non-empty first window —
    // a zero first window cannot form a meaningful ratio).
    if span_ms > 0 && errorish_count > 0 {
        let t0 = entries.iter().map(|e| e.timestamp_ms).min().unwrap();
        let t1 = entries.iter().map(|e| e.timestamp_ms).max().unwrap();
        let w = span_ms / 10;
        if w > 0 {
            let first = errorish.iter().filter(|e| e.timestamp_ms < t0 + w).count();
            let last = errorish.iter().filter(|e| e.timestamp_ms > t1 - w).count();
            if first > 0 && last > 3 * first {
                critical_triggers.push(format!(
                    "error rate escalating: {last} errors in last 10% of timeline vs {first} in first 10% (>{}x)",
                    3
                ));
            }
        }
    }
    let mut err_components: Vec<&str> = errorish.iter().map(|e| e.component.as_str()).collect();
    err_components.sort();
    err_components.dedup();
    if err_components.len() >= 5 {
        critical_triggers.push(format!(
            "{} distinct components produced ERROR messages (systemic failure)",
            err_components.len()
        ));
    }

    let confidence = confidence_for(entries.len(), span_ms, warning_count, line_count);
    if !critical_triggers.is_empty() {
        return VerdictInfo {
            verdict: HealthVerdict::Critical,
            confidence,
            triggers: critical_triggers,
        };
    }

    let mut degraded_triggers: Vec<String> = Vec::new();
    if errorish_count >= 1 {
        degraded_triggers.push(format!(
            "{errorish_count} ERROR/CRITICAL message(s) present"
        ));
    }
    if has_burst {
        degraded_triggers.push("at least one error burst detected".to_string());
    }
    if errorish_count > 0 {
        let mut by_comp: BTreeMap<&str, usize> = BTreeMap::new();
        for e in &errorish {
            *by_comp.entry(e.component.as_str()).or_insert(0) += 1;
        }
        if let Some((name, count)) = by_comp.iter().max_by_key(|(_, c)| *c) {
            if *count * 2 > errorish_count {
                degraded_triggers.push(format!(
                    "component '{name}' contributes {count} of {errorish_count} errors (>50%)"
                ));
            }
        }
    }
    if span_ms > 0 {
        let t0 = entries.iter().map(|e| e.timestamp_ms).min().unwrap();
        let n = timeline_n(span_ms);
        if n >= 3 {
            let width = span_ms.div_ceil(n as u64).max(1);
            let ts: Vec<u64> = errorish.iter().map(|e| e.timestamp_ms).collect();
            let counts = errorish_bucket_counts(&ts, t0, width, n);
            if counts[0] < counts[1] && counts[1] < counts[2] {
                degraded_triggers.push(
                    "error rate monotonically increasing across first three timeline buckets"
                        .to_string(),
                );
            }
        }
    }

    if !degraded_triggers.is_empty() {
        return VerdictInfo {
            verdict: HealthVerdict::Degraded,
            confidence,
            triggers: degraded_triggers,
        };
    }
    VerdictInfo {
        verdict: HealthVerdict::Healthy,
        confidence,
        triggers: Vec::new(),
    }
}

fn rate_trend(entries: &[LogEntry]) -> Trend {
    let zero = Trend {
        slope: 0.0,
        intercept: 0.0,
        r_squared: 0.0,
        direction: TrendDirection::Stable,
    };
    if entries.len() < 2 {
        return zero;
    }
    let t0 = entries.iter().map(|e| e.timestamp_ms).min().unwrap();
    let t1 = entries.iter().map(|e| e.timestamp_ms).max().unwrap();
    let span = t1 - t0;
    if span == 0 {
        return zero;
    }
    const N: usize = 10;
    let width = span.div_ceil(N as u64).max(1);
    let ts: Vec<u64> = sorted_errorish(entries)
        .iter()
        .map(|e| e.timestamp_ms)
        .collect();
    let counts = errorish_bucket_counts(&ts, t0, width, N);
    let width_min = width as f64 / 60_000.0;
    let y: Vec<f64> = counts.iter().map(|c| *c as f64 / width_min).collect();
    let x: Vec<f64> = (0..N).map(|i| i as f64).collect();
    let n = N as f64;
    let sx: f64 = x.iter().sum();
    let sy: f64 = y.iter().sum();
    let sxy: f64 = x.iter().zip(&y).map(|(a, b)| a * b).sum();
    let sxx: f64 = x.iter().map(|a| a * a).sum();
    let denom = n * sxx - sx * sx;
    let slope = if denom == 0.0 {
        0.0
    } else {
        (n * sxy - sx * sy) / denom
    };
    let intercept = (sy - slope * sx) / n;
    let y_mean = sy / n;
    let ss_tot: f64 = y.iter().map(|v| (v - y_mean) * (v - y_mean)).sum();
    let ss_res: f64 = x
        .iter()
        .zip(&y)
        .map(|(xi, yi)| {
            let pred = slope * xi + intercept;
            (yi - pred) * (yi - pred)
        })
        .sum();
    let r_squared = if ss_tot == 0.0 {
        if ss_res == 0.0 {
            1.0
        } else {
            0.0
        }
    } else {
        (1.0 - ss_res / ss_tot).clamp(0.0, 1.0)
    };
    let direction = if slope >= 0.1 {
        TrendDirection::Increasing
    } else if slope <= -0.1 {
        TrendDirection::Decreasing
    } else {
        TrendDirection::Stable
    };
    Trend {
        slope,
        intercept,
        r_squared,
        direction,
    }
}

/// Run the full §7.2.2–7.2.6 analysis over a session.
pub fn analyze(session: &LogSession, opts: &AnalysisOptions) -> LogAnalysis {
    let entries = &session.entries;

    let mut histogram = [0u64; 8];
    let mut per_component: BTreeMap<String, [u64; 8]> = BTreeMap::new();
    let mut by_component: BTreeMap<String, Vec<&LogEntry>> = BTreeMap::new();
    for e in entries {
        histogram[e.severity.index()] += 1;
        per_component.entry(e.component.clone()).or_insert([0; 8])[e.severity.index()] += 1;
        by_component.entry(e.component.clone()).or_default().push(e);
    }

    let timeline = build_timeline(entries);
    let bursts = detect_bursts(entries, opts);
    let verdict = verdict_for(
        entries,
        opts.critical_threshold,
        !bursts.is_empty(),
        session.parse_warnings.len(),
        session.line_count,
    );

    let mut components: Vec<ComponentSummary> = Vec::new();
    for (name, comp_entries) in &by_component {
        let mut distribution = [0u64; 8];
        for e in comp_entries {
            distribution[e.severity.index()] += 1;
        }
        let first_seen = comp_entries
            .iter()
            .map(|e| e.timestamp_ms)
            .min()
            .unwrap_or(0);
        let last_seen = comp_entries
            .iter()
            .map(|e| e.timestamp_ms)
            .max()
            .unwrap_or(0);
        let comp_span = last_seen - first_seen;
        let errorish_count = comp_entries
            .iter()
            .filter(|e| e.severity.is_errorish())
            .count();
        let error_rate = if comp_span == 0 {
            errorish_count as f64
        } else {
            errorish_count as f64 / (comp_span as f64 / 60_000.0)
        };
        let has_burst = bursts
            .iter()
            .any(|b| b.components.iter().any(|c| c == name));
        let owned: Vec<LogEntry> = comp_entries.iter().map(|e| (*e).clone()).collect();
        let comp_verdict = verdict_for(
            &owned,
            opts.critical_threshold,
            has_burst,
            session.parse_warnings.len(),
            session.line_count,
        );
        let mut patterns = dominant_patterns(
            comp_entries
                .iter()
                .filter(|e| e.severity.is_errorish())
                .map(|e| e.message.as_str()),
        );
        patterns.truncate(3);
        components.push(ComponentSummary {
            name: name.clone(),
            entry_count: comp_entries.len(),
            distribution,
            error_rate_per_minute: error_rate,
            first_seen_ms: first_seen,
            last_seen_ms: last_seen,
            verdict: comp_verdict,
            top_patterns: patterns,
        });
    }

    let trend = rate_trend(entries);

    LogAnalysis {
        histogram,
        per_component,
        timeline,
        bursts,
        verdict,
        components,
        trend,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slog2::parse_slog2_text;

    fn analyze_text(text: &str) -> (LogSession, LogAnalysis) {
        let s = parse_slog2_text(text, "test.log", None);
        let a = analyze(&s, &AnalysisOptions::default());
        (s, a)
    }

    fn entry_line(ts: u64, comp: &str, sev: &str, msg: &str) -> String {
        format!("{ts} {comp}:1 {sev} {msg}\n")
    }

    #[test]
    fn histogram_exact_including_zero_rows() {
        let mut text = String::new();
        text.push_str(&entry_line(1000, "a", "S", "shutdown"));
        text.push_str(&entry_line(1010, "a", "C", "crit"));
        for i in 0..3u64 {
            text.push_str(&entry_line(1020 + i, "a", "E", "err"));
        }
        for i in 0..2u64 {
            text.push_str(&entry_line(1030 + i, "a", "W", "warn"));
        }
        text.push_str(&entry_line(1040, "a", "N", "notice"));
        for i in 0..5u64 {
            text.push_str(&entry_line(1050 + i, "a", "I", "info"));
        }
        text.push_str(&entry_line(1060, "a", "D", "debug1"));
        // DEBUG2 deliberately absent: must appear as 0.
        let (_s, a) = analyze_text(&text);
        let h = &a.histogram;
        assert_eq!(h[Severity::Shutdown.index()], 1);
        assert_eq!(h[Severity::Critical.index()], 1);
        assert_eq!(h[Severity::Error.index()], 3);
        assert_eq!(h[Severity::Warning.index()], 2);
        assert_eq!(h[Severity::Notice.index()], 1);
        assert_eq!(h[Severity::Info.index()], 5);
        assert_eq!(h[Severity::Debug1.index()], 1);
        assert_eq!(h[Severity::Debug2.index()], 0);
    }

    #[test]
    fn timeline_100_entries_over_100s() {
        let mut text = String::new();
        for i in 0..100u64 {
            text.push_str(&entry_line(i * 1000, "a", "I", "tick"));
        }
        let (_s, a) = analyze_text(&text);
        assert_eq!(a.timeline.buckets.len(), 20);
        let total: u64 = a.timeline.buckets.iter().map(|b| b.total).sum();
        assert_eq!(total, 100);
        for b in &a.timeline.buckets {
            assert!((4..=6).contains(&b.total), "bucket {b:?} ~5");
        }
    }

    fn burst_log() -> String {
        let mut text = String::new();
        text.push_str(&entry_line(0, "bg", "E", "background error one"));
        for i in 0..20u64 {
            text.push_str(&entry_line(
                100_000 + i * 1500,
                "myapp",
                "E",
                &format!("connection refused to host 10.0.0.1 port {}", 8000 + i),
            ));
        }
        text.push_str(&entry_line(200_000, "bg", "E", "background error two"));
        text.push_str(&entry_line(400_000, "bg", "E", "background error three"));
        text
    }

    #[test]
    fn burst_detection_exactly_one_for_cluster() {
        let (_s, a) = analyze_text(&burst_log());
        assert_eq!(a.bursts.len(), 1, "{:?}", a.bursts);
        let b = &a.bursts[0];
        assert_eq!(b.count, 20);
        assert_eq!(
            b.first_message,
            "connection refused to host 10.0.0.1 port 8000"
        );
        assert!(b.dominant_pattern.contains("<N>"), "{}", b.dominant_pattern);
        assert_eq!(b.dominant_count, 20);
        assert_eq!(b.components, vec!["myapp"]);
    }

    #[test]
    fn mega_burst_dominant_capped_but_count_exact() {
        // Spec 16.4.4: a >10,000-event burst keeps an exact count
        // while dominant-pattern work is capped at the first
        // 10,000 events (all pattern "alpha" here).
        let mut text = String::new();
        for i in 0..12_000u64 {
            let msg = if i < 10_000 {
                format!("alpha failure {}", i)
            } else {
                format!("beta failure {}", i)
            };
            text.push_str(&entry_line(100_000 + i, "myapp", "E", &msg));
        }
        let (_s, a) = analyze_text(&text);
        assert_eq!(a.bursts.len(), 1, "{:?}", a.bursts);
        let b = &a.bursts[0];
        assert_eq!(b.count, 12_000);
        assert_eq!(b.dominant_count, 10_000);
        assert!(b.dominant_pattern.contains("alpha"), "{}", b.dominant_pattern);
    }

    #[test]
    fn dominant_pattern_dod_shape() {
        // 15 near-identical errors, 12 sharing one pattern.
        let mut text = String::new();
        for i in 0..12u64 {
            text.push_str(&entry_line(
                100_000 + i * 1000,
                "myapp",
                "E",
                &format!("conn refused to 10.0.0.1:{}", 8000 + i),
            ));
        }
        for i in 0..3u64 {
            text.push_str(&entry_line(
                120_000 + i * 1000,
                "myapp",
                "E",
                "something else entirely broke",
            ));
        }
        let (_s, a) = analyze_text(&burst_log());
        let _ = a; // burst_log exercised elsewhere; analyze this text:
        let (_s2, a2) = analyze_text(&text);
        assert_eq!(a2.bursts.len(), 1);
        let b = &a2.bursts[0];
        assert_eq!(b.dominant_pattern, "conn refused to <N>.<N>.<N>.<N>:<N>");
        assert_eq!(b.dominant_count, 12);
    }

    #[test]
    fn verdict_all_dod_branches() {
        // HEALTHY: no ERROR/CRITICAL.
        let healthy = format!(
            "{}{}{}",
            entry_line(0, "a", "I", "ok"),
            entry_line(1000, "a", "W", "warn only"),
            entry_line(2000, "a", "I", "ok")
        );
        let (_s, a) = analyze_text(&healthy);
        assert_eq!(a.verdict.verdict, HealthVerdict::Healthy);

        // DEGRADED: exactly 1 ERROR mid-log, no burst.
        let mut t = String::new();
        for i in 0..10u64 {
            t.push_str(&entry_line(i * 10_000, "a", "I", "ok"));
        }
        t.push_str(&entry_line(50_000, "a", "E", "one error"));
        let (_s, a) = analyze_text(&t);
        assert_eq!(
            a.verdict.verdict,
            HealthVerdict::Degraded,
            "{:?}",
            a.verdict
        );

        // CRITICAL: 1 CRITICAL (default threshold 1).
        let t2 = format!(
            "{}{}",
            entry_line(0, "a", "I", "ok"),
            entry_line(1000, "a", "C", "boom")
        );
        let (_s, a) = analyze_text(&t2);
        assert_eq!(a.verdict.verdict, HealthVerdict::Critical);

        // CRITICAL via SHUTDOWN.
        let t3 = format!(
            "{}{}",
            entry_line(0, "a", "I", "ok"),
            entry_line(1000, "a", "S", "going down")
        );
        let (_s, a) = analyze_text(&t3);
        assert_eq!(a.verdict.verdict, HealthVerdict::Critical);

        // DEGRADED via burst (no CRITICAL trigger present).
        let (_s, a) = analyze_text(&burst_log());
        assert_eq!(
            a.verdict.verdict,
            HealthVerdict::Degraded,
            "{:?}",
            a.verdict
        );
        assert!(a.verdict.triggers.iter().any(|x| x.contains("burst")));

        // CRITICAL via 3x escalation: 2 errors in first 10%, 8 in last 10%.
        let mut t4 = String::new();
        t4.push_str(&entry_line(0, "a", "E", "early 1"));
        t4.push_str(&entry_line(5_000, "a", "E", "early 2"));
        t4.push_str(&entry_line(50_000, "a", "I", "middle"));
        for i in 0..8u64 {
            t4.push_str(&entry_line(95_000 + i * 500, "a", "E", "late error"));
        }
        let (_s, a) = analyze_text(&t4);
        assert_eq!(
            a.verdict.verdict,
            HealthVerdict::Critical,
            "{:?}",
            a.verdict
        );
        assert!(a.verdict.triggers.iter().any(|x| x.contains("escalat")));

        // CRITICAL via 5 erroring components.
        let mut t5 = String::new();
        for i in 0..5u64 {
            t5.push_str(&entry_line(i * 1000, &format!("comp{i}"), "E", "err"));
        }
        let (_s, a) = analyze_text(&t5);
        assert_eq!(
            a.verdict.verdict,
            HealthVerdict::Critical,
            "{:?}",
            a.verdict
        );
    }

    #[test]
    fn critical_threshold_parameter() {
        let text = format!(
            "{}{}",
            entry_line(0, "a", "C", "crit one"),
            entry_line(1000, "a", "C", "crit two")
        );
        let s = parse_slog2_text(&text, "t.log", None);
        let strict = analyze(
            &s,
            &AnalysisOptions {
                critical_threshold: 3,
                ..AnalysisOptions::default()
            },
        );
        // 2 < 3: not CRITICAL-by-count; DEGRADED via error presence.
        assert_eq!(strict.verdict.verdict, HealthVerdict::Degraded);
    }

    #[test]
    fn confidence_tiers() {
        // HIGH: >=100 entries, span >=60s, no warnings.
        let mut t = String::new();
        for i in 0..150u64 {
            t.push_str(&entry_line(i * 1000, "a", "I", "ok"));
        }
        let (_s, a) = analyze_text(&t);
        assert_eq!(a.verdict.confidence, Confidence::High);

        // LOW: tiny log.
        let tiny = entry_line(0, "a", "I", "ok");
        let (_s, a) = analyze_text(&tiny);
        assert_eq!(a.verdict.confidence, Confidence::Low);

        // MEDIUM: >=20 entries but short span.
        let mut t2 = String::new();
        for i in 0..30u64 {
            t2.push_str(&entry_line(i * 100, "a", "I", "ok"));
        }
        let (_s, a) = analyze_text(&t2);
        assert_eq!(a.verdict.confidence, Confidence::Medium, "{:?}", a.verdict);

        // LOW via >=10% warnings despite size.
        let mut t3 = String::new();
        for i in 0..200u64 {
            t3.push_str(&entry_line(i * 1000, "a", "I", "ok"));
        }
        for _ in 0..30 {
            t3.push_str("junk line\n");
        }
        let (_s, a) = analyze_text(&t3);
        assert_eq!(a.verdict.confidence, Confidence::Low);
    }

    #[test]
    fn rate_trend_perfect_linear_and_constant() {
        // 600s span => 60s buckets => y_i = count_i (per minute).
        // counts 1..=10 => slope 1.0, R² 1.0. The trailing INFO
        // anchors the span at exactly 600000 so width == 60000.
        let mut t = String::new();
        for bucket in 0..10u64 {
            for j in 0..=bucket {
                t.push_str(&entry_line(bucket * 60_000 + j * 1000, "a", "E", "err"));
            }
        }
        t.push_str(&entry_line(600_000, "a", "I", "anchor"));
        let (_s, a) = analyze_text(&t);
        assert!(
            (a.trend.slope - 1.0).abs() < 0.05,
            "slope {}",
            a.trend.slope
        );
        assert!(
            (a.trend.r_squared - 1.0).abs() < 0.05,
            "r2 {}",
            a.trend.r_squared
        );
        assert_eq!(a.trend.direction, TrendDirection::Increasing);

        // Constant rate: 2 per bucket => slope ~0, STABLE.
        let mut t2 = String::new();
        for bucket in 0..10u64 {
            for j in 0..2u64 {
                t2.push_str(&entry_line(bucket * 60_000 + j * 1000, "a", "E", "err"));
            }
        }
        t2.push_str(&entry_line(600_000, "a", "I", "anchor"));
        let (_s, a2) = analyze_text(&t2);
        assert!(a2.trend.slope.abs() < 0.05, "slope {}", a2.trend.slope);
        assert_eq!(a2.trend.direction, TrendDirection::Stable);
    }

    #[test]
    fn per_component_dod_case() {
        let mut t = String::new();
        for i in 0..10u64 {
            t.push_str(&entry_line(i * 1000, "infoonly", "I", "all good"));
        }
        t.push_str(&entry_line(20_000, "bad1", "E", "disk full on /dev 42"));
        t.push_str(&entry_line(21_000, "bad1", "E", "disk full on /dev 43"));
        t.push_str(&entry_line(22_000, "bad1", "I", "note"));
        t.push_str(&entry_line(30_000, "bad2", "E", "net down"));
        let (_s, a) = analyze_text(&t);
        assert_eq!(a.components.len(), 3);
        let get = |n: &str| a.components.iter().find(|c| c.name == n).unwrap();
        assert_eq!(get("infoonly").verdict.verdict, HealthVerdict::Healthy);
        assert_eq!(get("bad1").verdict.verdict, HealthVerdict::Degraded);
        assert_eq!(get("bad2").verdict.verdict, HealthVerdict::Degraded);
        let top = &get("bad1").top_patterns;
        assert_eq!(top.len(), 1);
        assert_eq!(top[0].0, "disk full on /dev <N>");
        assert_eq!(top[0].1, 2);
    }

    #[test]
    fn single_timestamp_session() {
        let t = format!(
            "{}{}{}",
            entry_line(5000, "a", "I", "one"),
            entry_line(5000, "a", "E", "two"),
            entry_line(5000, "a", "I", "three")
        );
        let (s, a) = analyze_text(&t);
        assert!(s.single_timestamp);
        assert!(a.timeline.single_timestamp);
        assert!(a.timeline.buckets.is_empty());
        assert_eq!(a.trend.direction, TrendDirection::Stable);
    }
}
