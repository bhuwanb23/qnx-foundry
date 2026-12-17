//! Panel 1: Environment Health (spec 10.4).
//!
//! Data comes from the Health Poller task, which runs
//! `foundry doctor --json` as a subprocess every 30s (spec 10.4;
//! this codebase's doctor uses the global `--json` flag rather
//! than `--format json` — same output contract, documented
//! deviation) and maps the JSON into `HealthPanelData`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::Frame;
use tokio::sync::{mpsc, watch};

use crate::state::{panel_block, truncate_str};
use crate::theme::Theme;
use crate::ActivityLog;

/// Doctor poll interval (spec 10.4).
pub const POLL_INTERVAL: Duration = Duration::from_secs(30);

/// Overall doctor verdict as shown in Panel 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthVerdict {
    Ready,
    Partial,
    NotReady,
    PollerError,
}

impl HealthVerdict {
    pub fn label(self) -> &'static str {
        match self {
            HealthVerdict::Ready => "READY",
            HealthVerdict::Partial => "PARTIAL",
            HealthVerdict::NotReady => "NOT_READY",
            HealthVerdict::PollerError => "POLLER_ERROR",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            HealthVerdict::Ready => "✅",
            HealthVerdict::Partial => "⚠️",
            HealthVerdict::NotReady | HealthVerdict::PollerError => "❌",
        }
    }
}

/// One doctor check outcome (spec 10.4 CheckResult).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckDisplayStatus {
    Pass,
    Fail,
    Warn,
    Skip,
    Info,
}

impl CheckDisplayStatus {
    pub fn icon(self) -> &'static str {
        match self {
            CheckDisplayStatus::Pass => "✅",
            CheckDisplayStatus::Fail => "❌",
            CheckDisplayStatus::Warn => "⚠️",
            CheckDisplayStatus::Skip => "⏭️",
            CheckDisplayStatus::Info => "ℹ️",
        }
    }

    /// Failures section lists Fail + Warn (core `Status::is_bad`).
    pub fn is_bad(self) -> bool {
        matches!(self, CheckDisplayStatus::Fail | CheckDisplayStatus::Warn)
    }
}

/// One displayed check row.
#[derive(Debug, Clone)]
pub struct CheckResultDisplay {
    pub name: String,
    pub status: CheckDisplayStatus,
    pub message: String,
    pub detail: Option<String>,
}

impl CheckResultDisplay {
    /// Text for the failures section: detail when present,
    /// otherwise the one-line message.
    pub fn failure_text(&self) -> &str {
        self.detail.as_deref().unwrap_or(&self.message)
    }
}

/// A doctor check group (spec 10.4 CheckGroup), mapped from the
/// doctor JSON `category` field.
#[derive(Debug, Clone)]
pub struct CheckGroup {
    pub name: String,
    pub checks: Vec<CheckResultDisplay>,
}

impl CheckGroup {
    pub fn passed(&self) -> usize {
        self.checks
            .iter()
            .filter(|c| c.status == CheckDisplayStatus::Pass)
            .count()
    }

    /// Worst-status icon for the group row.
    pub fn icon(&self) -> &'static str {
        if self.checks.iter().any(|c| c.status == CheckDisplayStatus::Fail) {
            "❌"
        } else if self.checks.iter().any(|c| c.status == CheckDisplayStatus::Warn) {
            "⚠️"
        } else {
            "✅"
        }
    }
}

/// Panel 1 data (spec 10.4 `HealthPanelData`).
#[derive(Debug, Clone)]
pub struct HealthPanelData {
    pub verdict: HealthVerdict,
    pub groups: Vec<CheckGroup>,
    pub passed: usize,
    pub total: usize,
    pub doctor_duration_ms: u64,
    pub error_detail: Option<String>,
    pub last_updated: Instant,
}

impl Default for HealthPanelData {
    fn default() -> Self {
        Self {
            verdict: HealthVerdict::PollerError,
            groups: Vec::new(),
            passed: 0,
            total: 0,
            doctor_duration_ms: 0,
            error_detail: None,
            last_updated: Instant::now(),
        }
    }
}

impl HealthPanelData {
    /// All failing/warning checks across groups, in order.
    pub fn failures(&self) -> Vec<&CheckResultDisplay> {
        self.groups
            .iter()
            .flat_map(|g| g.checks.iter())
            .filter(|c| c.status.is_bad())
            .collect()
    }

    fn poller_error(detail: String, duration_ms: u64) -> Self {
        Self {
            verdict: HealthVerdict::PollerError,
            groups: Vec::new(),
            passed: 0,
            total: 0,
            doctor_duration_ms: duration_ms,
            error_detail: Some(detail),
            last_updated: Instant::now(),
        }
    }
}

/// Parses `foundry doctor --json` output into panel data.
/// Groups preserve first-appearance order of the doctor JSON
/// `category` values (checks arrive in category-contiguous id
/// order). Pure — unit-tested with mock JSON (spec DoD).
pub fn parse_doctor_json(text: &str, duration_ms: u64) -> std::result::Result<HealthPanelData, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("invalid doctor JSON: {e}"))?;
    let verdict = match value.get("verdict").and_then(|v| v.as_str()) {
        Some("READY") => HealthVerdict::Ready,
        Some("PARTIAL") => HealthVerdict::Partial,
        Some("NOT_READY") => HealthVerdict::NotReady,
        other => return Err(format!("unknown doctor verdict: {other:?}")),
    };
    let checks = value
        .get("checks")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "doctor JSON missing checks array".to_string())?;

    let mut groups: Vec<CheckGroup> = Vec::new();
    let mut passed = 0usize;
    for check in checks {
        let status = match check.get("status").and_then(|v| v.as_str()) {
            Some("PASS") => CheckDisplayStatus::Pass,
            Some("FAIL") => CheckDisplayStatus::Fail,
            Some("WARN") => CheckDisplayStatus::Warn,
            Some("SKIP") => CheckDisplayStatus::Skip,
            Some("INFO") => CheckDisplayStatus::Info,
            other => return Err(format!("unknown check status: {other:?}")),
        };
        if status == CheckDisplayStatus::Pass {
            passed += 1;
        }
        let display = CheckResultDisplay {
            name: check
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("?")
                .to_string(),
            status,
            message: check
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            detail: check
                .get("detail")
                .and_then(|v| v.as_str())
                .map(str::to_string),
        };
        let category = check
            .get("category")
            .and_then(|v| v.as_str())
            .unwrap_or("Checks")
            .to_string();
        match groups.iter_mut().find(|g| g.name == category) {
            Some(group) => group.checks.push(display),
            None => groups.push(CheckGroup {
                name: category,
                checks: vec![display],
            }),
        }
    }

    Ok(HealthPanelData {
        verdict,
        groups,
        passed,
        total: checks.len(),
        doctor_duration_ms: duration_ms,
        error_detail: None,
        last_updated: Instant::now(),
    })
}

/// Runs one doctor check via subprocess and maps every failure
/// mode (spawn error, timeout, nonzero exit, bad JSON) to a
/// `POLLER_ERROR` payload carrying the detail (spec 10.4).
async fn run_doctor_once(exe: &std::path::Path) -> HealthPanelData {
    let started = Instant::now();
    let output = tokio::time::timeout(
        Duration::from_secs(120),
        tokio::process::Command::new(exe)
            .args(["doctor", "--json"])
            .output(),
    )
    .await;
    let duration_ms = started.elapsed().as_millis() as u64;
    match output {
        Err(_) => HealthPanelData::poller_error("doctor check timed out".into(), duration_ms),
        Ok(Err(err)) => {
            HealthPanelData::poller_error(format!("could not run doctor: {err}"), duration_ms)
        }
        Ok(Ok(out)) if !out.status.success() && out.stdout.is_empty() => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let detail = stderr.lines().next().unwrap_or("doctor failed").trim();
            HealthPanelData::poller_error(detail.to_string(), duration_ms)
        }
        Ok(Ok(out)) => {
            let text = String::from_utf8_lossy(&out.stdout);
            match parse_doctor_json(&text, duration_ms) {
                Ok(data) => data,
                Err(err) => HealthPanelData::poller_error(err, duration_ms),
            }
        }
    }
}

/// Health Poller task (spec 10.4): immediate first check when
/// enabled, then every 30s or on trigger (`d`/`r`); with
/// `--no-doctor` it idles until triggered. Sends complete
/// `HealthPanelData` snapshots on the channel.
pub async fn spawn_health_poller(
    exe: PathBuf,
    enabled: bool,
    tx: mpsc::Sender<crate::freshness::PollMsg<HealthPanelData>>,
    mut trigger_rx: mpsc::Receiver<()>,
    mut shutdown_rx: watch::Receiver<bool>,
    log: std::sync::Arc<ActivityLog>,
    initial_delay: Duration,
) {
    if !crate::freshness::sleep_unless_shutdown(initial_delay, &mut shutdown_rx).await {
        return;
    }
    let mut first = true;
    loop {
        if *shutdown_rx.borrow() {
            break;
        }
        let due = if first && enabled {
            true
        } else {
            tokio::select! {
                _ = shutdown_rx.changed() => break,
                _ = trigger_rx.recv() => true,
                _ = tokio::time::sleep(POLL_INTERVAL) => true,
            }
        };
        first = false;
        if !due {
            continue;
        }
        if tx
            .send(crate::freshness::PollMsg::Started(
                std::time::Instant::now(),
            ))
            .await
            .is_err()
        {
            break;
        }
        let data = run_doctor_once(&exe).await;
        log.log(
            "poller_health",
            &format!(
                "verdict={} passed={}/{} duration_ms={}",
                data.verdict.label(),
                data.passed,
                data.total,
                data.doctor_duration_ms
            ),
        );
        if tx
            .send(crate::freshness::PollMsg::Data(data))
            .await
            .is_err()
        {
            break; // render loop gone
        }
    }
}

/// Renders Panel 1 (spec 10.4): verdict line, check-group table
/// with pass bars, failures section; condensed at ≤12 rows.
#[allow(clippy::too_many_arguments)] // panel render signature (spec 10.4)
pub fn render(
    frame: &mut Frame,
    area: Rect,
    data: &HealthPanelData,
    theme: &Theme,
    title: Line<'static>,
    focused: bool,
    received: bool,
    doctor_enabled: bool,
) {
    let block = panel_block(title, theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let width = inner.width as usize;
    let mut lines: Vec<Line> = Vec::new();

    if !received {
        lines.push(Line::from("Waiting for first doctor check…"));
        if !doctor_enabled {
            lines.push(Line::from(Span::styled(
                "Auto-refresh disabled (--no-doctor). Press d to check now.",
                Style::default().fg(theme.dim_text),
            )));
        }
        frame.render_widget(ratatui::widgets::Paragraph::new(lines), inner);
        return;
    }

    if data.verdict == HealthVerdict::PollerError {
        let detail = data.error_detail.as_deref().unwrap_or("unknown error");
        lines.push(Line::from(vec![
            Span::styled("Doctor check failed: ", Style::default().fg(theme.verdict_fail)),
            Span::raw(truncate_str(detail, width.saturating_sub(21))),
        ]));
        lines.push(Line::from("Press d to retry."));
        if !doctor_enabled {
            lines.push(Line::from(Span::styled(
                "Auto-refresh disabled (--no-doctor).",
                Style::default().fg(theme.dim_text),
            )));
        }
        frame.render_widget(ratatui::widgets::Paragraph::new(lines), inner);
        return;
    }

    let verdict_color = match data.verdict {
        HealthVerdict::Ready => theme.verdict_pass,
        HealthVerdict::Partial => theme.verdict_warn,
        HealthVerdict::NotReady | HealthVerdict::PollerError => theme.verdict_fail,
    };
    lines.push(Line::from(vec![
        Span::raw("Overall: "),
        Span::styled(
            format!("{} {}", data.verdict.icon(), data.verdict.label()),
            Style::default().fg(verdict_color),
        ),
        Span::raw(format!(
            "   ({}/{} checks passed)",
            data.passed, data.total
        )),
    ]));

    let failures = data.failures();
    let condensed = area.height <= 12;
    if condensed {
        let ok_groups = data.groups.iter().filter(|g| g.icon() == "✅").count();
        let warn_groups = data.groups.iter().filter(|g| g.icon() == "⚠️").count();
        let fail_groups = data.groups.len() - ok_groups - warn_groups;
        lines.push(Line::from(truncate_str(
            &format!(
                "{} groups: {} OK, {} warn, {} fail.",
                data.groups.len(),
                ok_groups,
                warn_groups,
                fail_groups
            ),
            width,
        )));
        for failure in failures.iter().take(2) {
            lines.push(failure_line(failure, width));
        }
        if failures.len() > 2 {
            lines.push(Line::from(Span::styled(
                format!("… and {} more. Press d for full report.", failures.len() - 2),
                Style::default().fg(theme.dim_text),
            )));
        }
    } else {
        lines.push(Line::from(Span::styled(
            "Group                   Checks    Status",
            Style::default().fg(theme.table_header),
        )));
        let name_w = 24usize;
        for group in &data.groups {
            if lines.len() >= inner.height as usize {
                break;
            }
            let passed = group.passed();
            let total = group.checks.len();
            let bar: String = std::iter::repeat_n('█', passed)
                .chain(std::iter::repeat_n('░', total - passed))
                .collect();
            lines.push(Line::from(vec![
                Span::raw(format!("{:<name_w$} ", truncate_str(&group.name, name_w))),
                Span::raw(format!(
                    "{passed}/{total}      {bar} {}",
                    group.icon()
                )),
            ]));
        }
        if !failures.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "Failing:",
                Style::default().fg(theme.verdict_fail),
            )));
            let room = (inner.height as usize).saturating_sub(lines.len());
            for failure in failures.iter().take(room.saturating_sub(1).max(0)) {
                lines.push(failure_line(failure, width));
            }
            if failures.len() > room.saturating_sub(1).max(0) {
                let shown = room.saturating_sub(1).max(0);
                lines.push(Line::from(Span::styled(
                    format!(
                        "… and {} more. Press d for full report.",
                        failures.len() - shown
                    ),
                    Style::default().fg(theme.dim_text),
                )));
            }
        }
        if !doctor_enabled {
            lines.push(Line::from(Span::styled(
                "Auto-refresh disabled (--no-doctor). Press d to re-check.",
                Style::default().fg(theme.dim_text),
            )));
        }
    }

    frame.render_widget(ratatui::widgets::Paragraph::new(lines), inner);
}

fn failure_line(failure: &CheckResultDisplay, width: usize) -> Line<'static> {
    let text = format!(
        "{}  {} │ {}",
        failure.status.icon(),
        failure.name,
        failure.failure_text()
    );
    Line::from(truncate_str(&text, width))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn mock_doctor_json() -> String {
        // 8 groups; verdict NOT_READY; one FAIL (qemu aarch64 binary),
        // two WARNs (one group warn) — shaped like real doctor output.
        let check = |id: u32, name: &str, cat: &str, status: &str, msg: &str| {
            serde_json::json!({
                "id": id, "name": name, "category": cat, "severity": "REQUIRED",
                "status": status, "message": msg, "duration_ms": 3
            })
        };
        let mut checks = Vec::new();
        let mut id = 0;
        let mut push = |name: &str, cat: &str, status: &str, msg: &str| {
            id += 1;
            checks.push(check(id, name, cat, status, msg));
        };
        push("QNX_HOST set", "QNX SDP 8.0 Installation", "PASS", "ok");
        push("qcc found", "QNX SDP 8.0 Installation", "PASS", "ok");
        push("qemu-system-x86_64", "QEMU Installation", "PASS", "ok");
        push("qemu-system-aarch64", "QEMU Installation", "FAIL", "not found");
        push("rustc", "Rust Toolchain & QNX Targets", "WARN", "nightly recommended");
        push("disk space", "System Resources", "PASS", "ok");
        push("ping", "Network Connectivity", "PASS", "ok");
        push("git", "Host System Tools", "SKIP", "skipped (not required)");
        serde_json::json!({
            "tool": "foundry-doctor", "version": "0.1.0", "timestamp": "t",
            "verdict": "NOT_READY",
            "summary": {"total": 8, "passed": 5, "failed": 1, "warned": 2, "skipped": 0},
            "checks": checks,
        })
        .to_string()
    }

    #[test]
    fn parse_doctor_json_groups_and_verdict() {
        let data = parse_doctor_json(&mock_doctor_json(), 42).unwrap();
        assert_eq!(data.verdict, HealthVerdict::NotReady);
        assert_eq!(data.passed, 5);
        assert_eq!(data.total, 8);
        assert_eq!(data.groups.len(), 6);
        let qemu = data.groups.iter().find(|g| g.name == "QEMU Installation").unwrap();
        assert_eq!(qemu.passed(), 1);
        assert_eq!(qemu.checks.len(), 2);
        assert_eq!(qemu.icon(), "❌");
        assert_eq!(data.failures().len(), 2);
        assert_eq!(data.doctor_duration_ms, 42);
    }

    #[test]
    fn parse_doctor_json_rejects_garbage() {
        assert!(parse_doctor_json("not json", 1).is_err());
        assert!(parse_doctor_json("{}", 1).is_err());
        assert!(parse_doctor_json(r#"{"verdict":"MAYBE","checks":[]}"#, 1).is_err());
    }

    fn frame_text(backend: &TestBackend) -> String {
        let buffer = backend.buffer();
        let mut out = String::new();
        for y in 0..backend.buffer().area().height {
            for x in 0..backend.buffer().area().width {
                out.push_str(buffer[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn panel1_renders_verdict_groups_and_failures() {
        let data = parse_doctor_json(&mock_doctor_json(), 42).unwrap();
        let theme = Theme::dark();
        let backend = TestBackend::new(60, 20);
        let mut term = Terminal::new(backend).unwrap();
        term.draw(|f| {
            render(
                f,
                f.area(),
                &data,
                &theme,
                Line::from("Environment Health"),
                true,
                true,
                true,
            );
        })
        .unwrap();
        let text = frame_text(term.backend());
        assert!(text.contains("NOT_READY"), "{text}");
        assert!(text.contains("(5/8 checks passed)"), "{text}");
        assert!(text.contains("QEMU Installation"), "{text}");
        assert!(text.contains("1/2"), "{text}");
        assert!(text.contains("qemu-system-aarch64"), "{text}");
        assert!(text.contains("not found"), "{text}");
    }

    #[test]
    fn panel1_condenses_at_small_height() {
        let data = parse_doctor_json(&mock_doctor_json(), 42).unwrap();
        let theme = Theme::dark();
        let backend = TestBackend::new(50, 10);
        let mut term = Terminal::new(backend).unwrap();
        term.draw(|f| {
            render(
                f,
                f.area(),
                &data,
                &theme,
                Line::from("Environment Health"),
                false,
                true,
                true,
            );
        })
        .unwrap();
        let text = frame_text(term.backend());
        assert!(text.contains("groups:"), "condensed summary expected:\n{text}");
        assert!(text.contains("qemu-system-aarch64"), "{text}");
        assert!(!text.contains("Checks"), "full table must condense away:\n{text}");
    }
}
