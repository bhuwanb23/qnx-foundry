//! Panel 4: Build Results (spec 10.7 + 10.13).
//!
//! Data comes from build result files (`<state>/builds/*.json`,
//! written by `foundry port`'s build stage) plus the Phase 9
//! trace verdict cache (`trace-verdict.json`, shown as its own
//! line per spec 10.13). The Build Watcher polls every 2s.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::Frame;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

use crate::state::{panel_block, truncate_str};
use crate::theme::Theme;
use crate::ActivityLog;

/// Build-directory polling interval (spec 10.7).
pub const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// Maximum retained build results (spec 10.7).
pub const MAX_BUILDS: usize = 10;

/// Build verdict in a build result file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildVerdict {
    Pass,
    Fail,
    InProgress,
}

impl BuildVerdict {
    pub fn parse(text: &str) -> Self {
        match text {
            "PASS" => BuildVerdict::Pass,
            "IN_PROGRESS" => BuildVerdict::InProgress,
            _ => BuildVerdict::Fail,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            BuildVerdict::Pass => "✅",
            BuildVerdict::Fail => "❌",
            BuildVerdict::InProgress => "⏳",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BuildVerdict::Pass => "PASS",
            BuildVerdict::Fail => "FAIL",
            BuildVerdict::InProgress => "IN_PROGRESS",
        }
    }
}

/// Build result file schema (spec 10.7 `BuildResultDisplay`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BuildResultFile {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub verdict: String,
    #[serde(default)]
    pub start_time_utc: String,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub error_count: u32,
    #[serde(default)]
    pub warning_count: u32,
    #[serde(default)]
    pub files_compiled: u32,
    #[serde(default)]
    pub trigger: String,
    #[serde(default)]
    pub error_summary: Vec<String>,
    /// Source file this result was scanned from (not serialized);
    /// used by the Panel 4 Enter action to open the full record.
    #[serde(skip)]
    pub source_path: String,
    /// Poller-precomputed display strings (spec 16.5.5), filled by
    /// `scan()`; empty on raw deserialized records (render falls
    /// back to the humanize helpers).
    #[serde(skip)]
    pub duration_text: String,
    #[serde(skip)]
    pub started_rel_text: String,
}

impl BuildResultFile {
    pub fn verdict_enum(&self) -> BuildVerdict {
        BuildVerdict::parse(&self.verdict)
    }
}

/// Duration formatting for build rows: `0m23s`, `12s`, `1m05s`.
pub fn humanize_duration_ms(ms: u64) -> String {
    let secs = ms / 1000;
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m{:02}s", secs / 60, secs % 60)
    }
}

/// Relative time for history rows: "just now", "3m ago", "2h ago".
pub fn relative_time(start_iso: &str, now: DateTime<Utc>) -> String {
    let Some(start) = parse_iso(start_iso) else {
        return "—".to_string();
    };
    let secs = (now - start).num_seconds().max(0);
    if secs < 10 {
        "just now".to_string()
    } else if secs < 60 {
        format!("{secs}s ago")
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else {
        format!("{}h ago", secs / 3600)
    }
}

fn parse_iso(text: &str) -> Option<DateTime<Utc>> {
    if let Ok(parsed) = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%SZ") {
        return Some(parsed.and_utc());
    }
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

/// Error-count trend over the three most recent builds of the
/// latest build's project (spec 10.7 trend indicator).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trend {
    Decreasing,
    Increasing,
}

/// Computes the trend from `recent` (newest first). Needs ≥3
/// builds of the same project; strictly monotonic only.
pub fn trend(recent: &[BuildResultFile]) -> Option<Trend> {
    let latest = recent.first()?;
    let same: Vec<u32> = recent
        .iter()
        .filter(|b| b.name == latest.name)
        .take(3)
        .map(|b| b.error_count)
        .collect();
    if same.len() < 3 {
        return None;
    }
    if same[0] < same[1] && same[1] < same[2] {
        Some(Trend::Decreasing) // newest relevant order is reverse-chron:
        // counts list is [newest, middle, oldest]; decreasing over
        // time means newest < middle < oldest.
    } else if same[0] > same[1] && same[1] > same[2] {
        Some(Trend::Increasing)
    } else {
        None
    }
}

/// The Phase 9 trace verdict cache line (spec 10.13), parsed from
/// `trace-verdict.json` written by `foundry trace check`.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceVerdictLine {
    pub verdict: String,
    pub checked_at_utc: String,
    pub anomaly_count: u64,
    pub warning_count: u64,
    /// Poller-precomputed relative-time text (spec 16.5.5),
    /// filled by `load_trace_verdict`.
    pub checked_rel_text: String,
}

/// Loads the trace verdict cache if present and well-formed.
pub fn load_trace_verdict(path: &Path) -> Option<TraceVerdictLine> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let checked_at_utc = value
        .get("checked_at_utc")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let checked_rel_text = relative_time(&checked_at_utc, Utc::now());
    Some(TraceVerdictLine {
        verdict: value.get("verdict")?.as_str()?.to_string(),
        checked_at_utc,
        anomaly_count: value.get("anomaly_count").and_then(|v| v.as_u64()).unwrap_or(0),
        warning_count: value.get("warning_count").and_then(|v| v.as_u64()).unwrap_or(0),
        checked_rel_text,
    })
}

/// Panel 4 data (spec 10.7 `BuildPanelData` + trace line).
#[derive(Debug, Clone)]
pub struct BuildPanelData {
    pub recent_builds: Vec<BuildResultFile>,
    pub trace_verdict: Option<TraceVerdictLine>,
    pub last_updated: Instant,
}

impl Default for BuildPanelData {
    fn default() -> Self {
        Self {
            recent_builds: Vec::new(),
            trace_verdict: None,
            last_updated: Instant::now(),
        }
    }
}

/// Scans the builds directory + trace verdict cache (sync,
/// testable). Newest `start_time_utc` first, capped at 10.
pub fn scan(builds_dir: &Path, verdict_path: &Path) -> BuildPanelData {
    let mut builds: Vec<BuildResultFile> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(builds_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let is_build = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                && !path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.contains(".tmp"));
            if !is_build {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Ok(mut build) = serde_json::from_str::<BuildResultFile>(&text) {
                build.source_path = path.display().to_string();
                builds.push(build);
            }
        }
    }
    builds.sort_by(|a, b| b.start_time_utc.cmp(&a.start_time_utc));
    builds.truncate(MAX_BUILDS);
    let now = Utc::now();
    for build in &mut builds {
        build.duration_text = humanize_duration_ms(build.duration_ms);
        build.started_rel_text = relative_time(&build.start_time_utc, now);
    }
    BuildPanelData {
        recent_builds: builds,
        trace_verdict: load_trace_verdict(verdict_path),
        last_updated: Instant::now(),
    }
}

/// Build Watcher task (spec 10.7): polls every 2s.
pub async fn spawn_build_watcher(
    builds_dir: PathBuf,
    verdict_path: PathBuf,
    tx: mpsc::Sender<crate::freshness::PollMsg<BuildPanelData>>,
    mut trigger_rx: mpsc::Receiver<()>,
    mut shutdown_rx: watch::Receiver<bool>,
    _log: std::sync::Arc<ActivityLog>,
    initial_delay: Duration,
) {
    if !crate::freshness::sleep_unless_shutdown(initial_delay, &mut shutdown_rx).await {
        return;
    }
    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        if tx
            .send(crate::freshness::PollMsg::Started(Instant::now()))
            .await
            .is_err()
        {
            break;
        }
        let data = scan(&builds_dir, &verdict_path);
        if tx
            .send(crate::freshness::PollMsg::Data(data))
            .await
            .is_err()
        {
            break;
        }
        tokio::select! {
            _ = shutdown_rx.changed() => break,
            _ = trigger_rx.recv() => {}
            _ = tokio::time::sleep(POLL_INTERVAL) => {}
        }
    }
}

/// Renders Panel 4 (spec 10.7): latest build header, trace
/// verdict line (10.13), top errors, history with trend.
#[allow(clippy::too_many_arguments)] // panel render signature (spec 10.7)
pub fn render(
    frame: &mut Frame,
    area: Rect,
    data: &BuildPanelData,
    theme: &Theme,
    title: Line<'static>,
    focused: bool,
    now_utc: DateTime<Utc>,
    spinner: &'static str,
) {
    let block = panel_block(title, theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let width = inner.width as usize;
    let mut lines: Vec<Line> = Vec::new();

    if data.recent_builds.is_empty() {
        lines.push(Line::from("No build results yet."));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Results appear here when foundry port runs a",
            Style::default().fg(theme.dim_text),
        )));
        lines.push(Line::from(Span::styled(
            "build, or press B to trigger a build manually.",
            Style::default().fg(theme.dim_text),
        )));
    } else {
        let latest = &data.recent_builds[0];
        let verdict = latest.verdict_enum();
        let latest_dur = if latest.duration_text.is_empty() {
            humanize_duration_ms(latest.duration_ms)
        } else {
            latest.duration_text.clone()
        };
        let latest_line = match verdict {
            BuildVerdict::InProgress => {
                let prev = data.recent_builds.get(1).map(|b| b.error_count);
                let prev_note = match prev {
                    Some(n) => format!("  (last: {n} err)"),
                    None => String::new(),
                };
                format!(
                    "Latest:  {}  {} building…  {}{}",
                    truncate_str(&latest.name, 14),
                    spinner,
                    latest_dur,
                    prev_note
                )
            }
            _ => format!(
                "Latest:  {}  {} {}  {}  {} errors  {} warns",
                truncate_str(&latest.name, 14),
                verdict.icon(),
                verdict.label(),
                latest_dur,
                latest.error_count,
                latest.warning_count
            ),
        };
        let latest_color = match verdict {
            BuildVerdict::Pass => theme.verdict_pass,
            BuildVerdict::Fail => theme.verdict_fail,
            BuildVerdict::InProgress => theme.verdict_warn,
        };
        lines.push(Line::from(vec![
            Span::styled(latest_line, Style::default().fg(latest_color)),
        ]));
    }

    if let Some(trace) = &data.trace_verdict {
        let (icon, color) = match trace.verdict.as_str() {
            "ANOMALY" => ("🔴", theme.status_error),
            "WARNING" => ("⚠️", theme.verdict_warn),
            _ => ("✅", theme.verdict_pass),
        };
        let checked_rel = if trace.checked_rel_text.is_empty() {
            relative_time(&trace.checked_at_utc, now_utc)
        } else {
            trace.checked_rel_text.clone()
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("Trace:   {icon} {}  {}", trace.verdict, checked_rel),
                Style::default().fg(color),
            ),
            Span::styled(
                format!(
                    "   ({} anomaly, {} warning)",
                    trace.anomaly_count, trace.warning_count
                ),
                Style::default().fg(theme.dim_text),
            ),
        ]));
    }

    if let Some(latest) = data.recent_builds.first() {
        if latest.verdict_enum() == BuildVerdict::Fail && !latest.error_summary.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from("Top errors:"));
            for err in latest.error_summary.iter().take(3) {
                lines.push(Line::from(truncate_str(&format!("· {err}"), width)));
            }
        }
        // History (older builds), up to 5 rows.
        let history: Vec<&BuildResultFile> = data.recent_builds.iter().skip(1).collect();
        if !history.is_empty() {
            lines.push(Line::from(""));
            let trend_note = match trend(&data.recent_builds) {
                Some(Trend::Decreasing) => "  📉 error count decreasing",
                Some(Trend::Increasing) => "  📈 error count increasing",
                None => "",
            };
            lines.push(Line::from(format!("History:{trend_note}")));
            for build in history.iter().take(5) {
                let verdict = build.verdict_enum();
                let color = match verdict {
                    BuildVerdict::Pass => theme.dim_text,
                    BuildVerdict::Fail => theme.foreground,
                    BuildVerdict::InProgress => theme.verdict_warn,
                };
                let dur_text = if build.duration_text.is_empty() {
                    humanize_duration_ms(build.duration_ms)
                } else {
                    build.duration_text.clone()
                };
                let rel_text = if build.started_rel_text.is_empty() {
                    relative_time(&build.start_time_utc, now_utc)
                } else {
                    build.started_rel_text.clone()
                };
                let text = format!(
                    "{} {:<8} {} err   {}  {}",
                    verdict.icon(),
                    truncate_str(&build.name, 8),
                    build.error_count,
                    dur_text,
                    rel_text
                );
                lines.push(Line::from(Span::styled(
                    truncate_str(&text, width),
                    Style::default().fg(color),
                )));
            }
        }
    }

    frame.render_widget(ratatui::widgets::Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn build(name: &str, verdict: &str, errors: u32, start: &str) -> BuildResultFile {
        BuildResultFile {
            name: name.into(),
            verdict: verdict.into(),
            start_time_utc: start.into(),
            duration_ms: 23_000,
            error_count: errors,
            warning_count: 8,
            files_compiled: 42,
            trigger: "foundry port".into(),
            error_summary: vec![
                "undefined reference to 'epoll_create'".into(),
                "sys/epoll.h: No such file or directory".into(),
            ],
            source_path: String::new(),
            duration_text: "23s".to_string(),
            started_rel_text: "just now".to_string(),
        }
    }

    #[test]
    fn trend_detects_decreasing_increasing_and_mixed() {
        // Newest-first lists.
        let decreasing = vec![
            build("spdlog", "FAIL", 47, "2026-12-17T10:03:00Z"),
            build("spdlog", "FAIL", 61, "2026-12-17T10:02:00Z"),
            build("spdlog", "FAIL", 68, "2026-12-17T10:01:00Z"),
        ];
        assert_eq!(trend(&decreasing), Some(Trend::Decreasing));
        let increasing = vec![
            build("spdlog", "FAIL", 68, "2026-12-17T10:03:00Z"),
            build("spdlog", "FAIL", 61, "2026-12-17T10:02:00Z"),
            build("spdlog", "FAIL", 47, "2026-12-17T10:01:00Z"),
        ];
        assert_eq!(trend(&increasing), Some(Trend::Increasing));
        let mixed = vec![
            build("spdlog", "FAIL", 47, "2026-12-17T10:03:00Z"),
            build("spdlog", "FAIL", 68, "2026-12-17T10:02:00Z"),
            build("spdlog", "FAIL", 61, "2026-12-17T10:01:00Z"),
        ];
        assert_eq!(trend(&mixed), None);
        assert_eq!(trend(&decreasing[..2]), None);
    }

    fn frame_text(backend: &TestBackend) -> String {
        let buffer = backend.buffer();
        let mut out = String::new();
        for y in 0..buffer.area().height {
            for x in 0..buffer.area().width {
                out.push_str(buffer[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn panel4_renders_latest_errors_history_trend_and_trace() {
        let mut latest = build("spdlog", "FAIL", 47, "2026-12-17T10:03:00Z");
        latest.error_summary = vec!["undefined reference to 'epoll_create'".into()];
        let data = BuildPanelData {
            recent_builds: vec![
                latest,
                build("spdlog", "FAIL", 61, "2026-12-17T10:02:00Z"),
                build("spdlog", "FAIL", 68, "2026-12-17T10:01:00Z"),
                build("myapp", "PASS", 0, "2026-12-17T09:55:00Z"),
            ],
            trace_verdict: Some(TraceVerdictLine {
                verdict: "ANOMALY".into(),
                checked_at_utc: "2026-12-17T10:02:30Z".into(),
                anomaly_count: 1,
                warning_count: 0,
                checked_rel_text: "1m ago".to_string(),
            }),
            last_updated: Instant::now(),
        };
        let now: DateTime<Utc> = "2026-12-17T10:03:30Z".parse().unwrap();
        let theme = Theme::dark();
        let backend = TestBackend::new(58, 18);
        let mut term = Terminal::new(backend).unwrap();
        term.draw(|f| {
            render(
                f,
                f.area(),
                &data,
                &theme,
                Line::from("Build Results"),
                false,
                now,
                "⏳",
            );
        })
        .unwrap();
        let text = frame_text(term.backend());
        assert!(text.contains("Latest:"), "{text}");
        assert!(text.contains("47 errors"), "{text}");
        assert!(text.contains("epoll_create"), "{text}");
        assert!(text.contains("Trace:"), "{text}");
        assert!(text.contains("ANOMALY"), "{text}");
        assert!(text.contains("error count decreasing"), "{text}");
        assert!(text.contains("61 err"), "{text}");
    }

    #[test]
    fn panel4_empty_state() {
        let theme = Theme::dark();
        let backend = TestBackend::new(48, 10);
        let mut term = Terminal::new(backend).unwrap();
        let now: DateTime<Utc> = "2026-12-17T10:03:30Z".parse().unwrap();
        term.draw(|f| {
            render(
                f,
                f.area(),
                &BuildPanelData::default(),
                &theme,
                Line::from("Build Results"),
                false,
                now,
                "⏳",
            );
        })
        .unwrap();
        let text = frame_text(term.backend());
        assert!(text.contains("No build results yet."), "{text}");
    }

    #[test]
    fn scan_reads_builds_and_verdict() {
        let dir = tempfile::tempdir().unwrap();
        let builds = dir.path().join("builds");
        std::fs::create_dir_all(&builds).unwrap();
        std::fs::write(
            builds.join("20261217-100000-spdlog.json"),
            serde_json::to_string(&build("spdlog", "PASS", 0, "2026-12-17T10:00:00Z")).unwrap(),
        )
        .unwrap();
        std::fs::write(builds.join("junk.json"), "nope").unwrap();
        let verdict_path = dir.path().join("trace-verdict.json");
        std::fs::write(
            &verdict_path,
            r#"{"kev_file":"x.kev","verdict":"NORMAL","checked_at_utc":"2026-12-17T10:01:00Z","duration_s":1.0,"total_events":10,"warning_count":0,"anomaly_count":0}"#,
        )
        .unwrap();
        let data = scan(&builds, &verdict_path);
        assert_eq!(data.recent_builds.len(), 1);
        assert_eq!(data.trace_verdict.as_ref().unwrap().verdict, "NORMAL");
    }
}
