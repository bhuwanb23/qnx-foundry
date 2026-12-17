//! Panel 3: Port Job Progress (spec 10.6).
//!
//! Data comes from job state files written by `foundry port`
//! (`<state>/jobs/<job-id>.json`, atomic temp+rename after every
//! pipeline iteration). The Port Watcher polls the directory
//! every 1s; malformed/partial files are skipped, never fatal.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Gauge;
use ratatui::Frame;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

use crate::state::{panel_block, truncate_str};
use crate::theme::Theme;
use crate::ActivityLog;

/// Job-directory polling interval (spec 10.6).
pub const POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Lifecycle status in a job state file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortJobStatus {
    Running,
    Complete,
    Failed,
    Aborted,
    /// State file failed schema validation (spec 16.4.4): the job
    /// is treated as dead rather than silently omitted.
    Dead,
}

impl PortJobStatus {
    pub fn parse(text: &str) -> Self {
        match text {
            "COMPLETE" => PortJobStatus::Complete,
            "FAILED" => PortJobStatus::Failed,
            "ABORTED" => PortJobStatus::Aborted,
            "DEAD" => PortJobStatus::Dead,
            _ => PortJobStatus::Running,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PortJobStatus::Running => "RUNNING",
            PortJobStatus::Complete => "COMPLETE",
            PortJobStatus::Failed => "FAILED",
            PortJobStatus::Aborted => "ABORTED",
            PortJobStatus::Dead => "DEAD",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            PortJobStatus::Running => "⏳",
            PortJobStatus::Complete => "✅",
            PortJobStatus::Failed => "❌",
            PortJobStatus::Aborted => "⛔",
            PortJobStatus::Dead => "💀",
        }
    }
}

/// Job state file schema (spec 10.6) — written by `foundry port`,
/// read here. All fields after the identity pair default leniently
/// so a partially-written file from another foundry version still
/// displays instead of vanishing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PortJobFile {
    pub job_id: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub repo_url: String,
    #[serde(default)]
    pub repo_name: String,
    #[serde(default)]
    pub start_time_utc: String,
    #[serde(default)]
    pub last_update_utc: String,
    #[serde(default)]
    pub current_stage: u32,
    #[serde(default)]
    pub current_stage_name: String,
    #[serde(default)]
    pub iteration_count: u32,
    #[serde(default)]
    pub max_iterations: u32,
    #[serde(default)]
    pub total_errors_at_start: u32,
    #[serde(default)]
    pub current_error_count: u32,
    #[serde(default)]
    pub errors_fixed: u32,
    #[serde(default)]
    pub files_patched: u32,
    #[serde(default)]
    pub rules_applied: Vec<String>,
    #[serde(default)]
    pub last_error_summary: String,
    #[serde(default)]
    pub smoke_test_verdict: Option<String>,
    #[serde(default)]
    pub elapsed_seconds: u64,
    #[serde(default)]
    pub build_log_tail: Vec<String>,
    /// Poller-precomputed elapsed display string (spec 16.5.5):
    /// filled by `scan()`; empty on raw deserialized jobs (render
    /// falls back to `elapsed_human()`).
    #[serde(default, skip_serializing)]
    pub elapsed_text: String,
}

impl PortJobFile {
    pub fn status_enum(&self) -> PortJobStatus {
        PortJobStatus::parse(&self.status)
    }

    /// errors_fixed / total_errors_at_start as 0.0–100.0 (spec 10.6).
    pub fn progress_pct(&self) -> f64 {
        if self.total_errors_at_start == 0 {
            return if self.current_error_count == 0 { 100.0 } else { 0.0 };
        }
        (f64::from(self.errors_fixed) / f64::from(self.total_errors_at_start) * 100.0)
            .clamp(0.0, 100.0)
    }

    /// iteration_count / max_iterations as 0.0–100.0.
    pub fn iteration_pct(&self) -> f64 {
        if self.max_iterations == 0 {
            return 0.0;
        }
        (f64::from(self.iteration_count) / f64::from(self.max_iterations) * 100.0)
            .clamp(0.0, 100.0)
    }

    /// current_stage / 12 as 0.0–100.0.
    pub fn stage_pct(&self) -> f64 {
        (f64::from(self.current_stage.min(12)) / 12.0 * 100.0).clamp(0.0, 100.0)
    }

    /// Elapsed seconds → `12s` / `2m14s` / `1h05m`.
    pub fn elapsed_human(&self) -> String {
        humanize_elapsed(self.elapsed_seconds)
    }
}

/// `12s`, `2m14s`, `1h05m` elapsed formatting (spec 10.6 examples).
pub fn humanize_elapsed(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h{:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

/// Panel 3 data (spec 10.6 `PortPanelData`).
#[derive(Debug, Clone)]
pub struct PortPanelData {
    pub active_job: Option<PortJobFile>,
    pub last_job: Option<PortJobFile>,
    pub job_count: u32,
    pub last_updated: Instant,
}

impl Default for PortPanelData {
    fn default() -> Self {
        Self {
            active_job: None,
            last_job: None,
            job_count: 0,
            last_updated: Instant::now(),
        }
    }
}

impl PortPanelData {
    /// The job to display: focused/active first, else last.
    pub fn displayed(&self) -> Option<&PortJobFile> {
        self.active_job.as_ref().or(self.last_job.as_ref())
    }
}

/// Scans the jobs directory (sync, testable): parses every
/// `*.json` job file, newest `start_time_utc` first. The active
/// (RUNNING) job wins; a `focus` id pins that job regardless.
pub fn scan(jobs_dir: &Path, focus: Option<&str>) -> PortPanelData {
    let mut jobs: Vec<PortJobFile> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(jobs_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let is_job = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                && !path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.contains(".tmp"));
            if !is_job {
                continue;
            }
            let parsed = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| serde_json::from_str::<PortJobFile>(&text).ok())
                .filter(|job| !job.job_id.is_empty());
            match parsed {
                Some(job) => jobs.push(job),
                None => {
                    // Spec 16.4.4: a job file that fails schema
                    // validation (or cannot be read) surfaces as a
                    // DEAD placeholder named by file stem instead
                    // of vanishing from the panel.
                    let stem = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "unknown".to_string());
                    jobs.push(PortJobFile {
                        job_id: stem,
                        status: PortJobStatus::Dead.label().to_string(),
                        last_error_summary:
                            "corrupt or unreadable state file — treated as DEAD (spec 16.4.4)"
                                .to_string(),
                        ..Default::default()
                    });
                }
            }
        }
    }
    jobs.sort_by(|a, b| b.start_time_utc.cmp(&a.start_time_utc));
    for job in &mut jobs {
        job.elapsed_text = humanize_elapsed(job.elapsed_seconds);
    }
    let job_count = jobs.len() as u32;
    let last_job = jobs.first().cloned();
    let active_job = focus
        .and_then(|id| jobs.iter().find(|j| j.job_id == id).cloned())
        .or_else(|| {
            jobs.iter()
                .find(|j| j.status_enum() == PortJobStatus::Running)
                .cloned()
        });
    PortPanelData {
        active_job,
        last_job,
        job_count,
        last_updated: Instant::now(),
    }
}

/// Port Watcher task (spec 10.6): polls every 1s, sends a fresh
/// snapshot each cycle (the render loop coalesces bursts).
pub async fn spawn_port_watcher(
    jobs_dir: PathBuf,
    focus: Option<String>,
    tx: mpsc::Sender<crate::freshness::PollMsg<PortPanelData>>,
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
        let data = scan(&jobs_dir, focus.as_deref());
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

/// Errors-bar color band (spec 10.6): >50% green, 20–50% yellow,
/// <20% red.
pub fn errors_bar_color(pct: f64, theme: &Theme) -> ratatui::style::Color {
    if pct > 50.0 {
        theme.progress_high
    } else if pct >= 20.0 {
        theme.progress_mid
    } else {
        theme.progress_low
    }
}

/// Iterations-bar color band (spec 10.6): <50% green, 50–80%
/// yellow, >80% red (approaching the limit).
pub fn iteration_bar_color(pct: f64, theme: &Theme) -> ratatui::style::Color {
    if pct < 50.0 {
        theme.progress_high
    } else if pct <= 80.0 {
        theme.progress_mid
    } else {
        theme.progress_low
    }
}

/// Renders Panel 3 (spec 10.6): empty state, RUNNING with three
/// gauges, COMPLETE/FAILED layouts, one-line condensation.
pub fn render(
    frame: &mut Frame,
    area: Rect,
    data: &PortPanelData,
    theme: &Theme,
    title: Line<'static>,
    focused: bool,
) {
    let block = panel_block(title, theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let width = inner.width as usize;

    let Some(job) = data.displayed() else {
        let lines = vec![
            Line::from("No porting jobs."),
            Line::from(""),
            Line::from(Span::styled(
                "Press p to start a new port job.",
                Style::default().fg(theme.dim_text),
            )),
        ];
        frame.render_widget(ratatui::widgets::Paragraph::new(lines), inner);
        return;
    };

    let status = job.status_enum();

    // Condensation below 8 panel rows: one combined line.
    if area.height < 8 {
        let progress = format!(
            "{}→{} ({:.0}%)",
            job.total_errors_at_start,
            job.current_error_count,
            job.progress_pct()
        );
        let line = format!(
            "{} {} {} {} | iter {}/{} | stage {}/12",
            job.repo_name,
            status.icon(),
            status.label(),
            progress,
            job.iteration_count,
            job.max_iterations,
            job.current_stage
        );
        frame.render_widget(
            ratatui::widgets::Paragraph::new(Line::from(truncate_str(&line, width))),
            inner,
        );
        return;
    }

    // Header line (elapsed text precomputed by the watcher,
    // spec 16.5.5; fallback for hand-built jobs in tests).
    let elapsed = if job.elapsed_text.is_empty() {
        job.elapsed_human()
    } else {
        job.elapsed_text.clone()
    };
    let header = format!(
        "{}  {} {}  Stage {}/12: {}  {}",
        truncate_str(&job.repo_name, 18),
        status.icon(),
        status.label(),
        job.current_stage,
        job.current_stage_name,
        elapsed
    );
    let header_area = Rect {
        height: 1,
        ..inner
    };
    frame.render_widget(
        ratatui::widgets::Paragraph::new(Line::from(truncate_str(&header, width))),
        header_area,
    );

    let mut y = inner.y + 2;
    let mut gauge_row = |label: String, pct: f64, color: ratatui::style::Color, frame: &mut Frame| {
        if y >= inner.y + inner.height {
            return;
        }
        let row = Rect {
            x: inner.x,
            y,
            width: inner.width,
            height: 1,
        };
        y += 1;
        frame.render_widget(
            Gauge::default()
                .percent(pct.clamp(0.0, 100.0) as u16)
                .gauge_style(Style::default().fg(color))
                .label(label),
            row,
        );
    };

    match status {
        PortJobStatus::Running => {
            gauge_row(
                format!(
                    "Errors: {} → {} ({:.0}%)",
                    job.total_errors_at_start,
                    job.current_error_count,
                    job.progress_pct()
                ),
                job.progress_pct(),
                errors_bar_color(job.progress_pct(), theme),
                frame,
            );
            gauge_row(
                format!("Iters: iter {}/{}", job.iteration_count, job.max_iterations),
                job.iteration_pct(),
                iteration_bar_color(job.iteration_pct(), theme),
                frame,
            );
            gauge_row(
                format!("Stage: {}/12", job.current_stage),
                job.stage_pct(),
                theme.progress_high,
                frame,
            );
        }
        PortJobStatus::Complete => {
            gauge_row(
                "100%  all clear".to_string(),
                100.0,
                theme.progress_high,
                frame,
            );
        }
        PortJobStatus::Failed | PortJobStatus::Aborted | PortJobStatus::Dead => {
            gauge_row(
                format!(
                    "{:.0}%  stalled",
                    job.progress_pct()
                ),
                job.progress_pct(),
                errors_bar_color(job.progress_pct(), theme),
                frame,
            );
        }
    }

    // Text lines under the gauges.
    let mut lines: Vec<Line> = Vec::new();
    match status {
        PortJobStatus::Running => {
            lines.push(Line::from(format!(
                "Fixed:   {} errors  │  Patched: {} files",
                job.errors_fixed, job.files_patched
            )));
            if !job.rules_applied.is_empty() {
                let shown: Vec<&str> = job.rules_applied.iter().take(3).map(|s| s.as_str()).collect();
                let suffix = if job.rules_applied.len() > 3 {
                    format!(" …+{} more", job.rules_applied.len() - 3)
                } else {
                    String::new()
                };
                lines.push(Line::from(format!("Rules:   {}{suffix}", shown.join(", "))));
            }
            if !job.last_error_summary.is_empty() {
                lines.push(Line::from(format!(
                    "Build:  \"{}\"",
                    truncate_str(&job.last_error_summary, width.saturating_sub(9))
                )));
            }
        }
        PortJobStatus::Complete => {
            let smoke = job.smoke_test_verdict.as_deref().unwrap_or("—");
            lines.push(Line::from(format!(
                "Fixed:   {} errors  │  Smoke: {} {}    │  Iters: {}/{}",
                job.errors_fixed,
                if smoke == "PASS" { "✅" } else { "❌" },
                smoke,
                job.iteration_count,
                job.max_iterations
            )));
            lines.push(Line::from(format!(
                "Report: ./ports/{}/PORTING_REPORT.md",
                job.repo_name
            )));
        }
        PortJobStatus::Failed | PortJobStatus::Aborted | PortJobStatus::Dead => {
            lines.push(Line::from(format!(
                "Fixed:   {} errors  │  Remaining: {} unresolved",
                job.errors_fixed, job.current_error_count
            )));
            let reason = if job.iteration_count >= job.max_iterations && job.max_iterations > 0 {
                format!(
                    "Convergence failure (stall at iter {})",
                    job.max_iterations
                )
            } else if !job.last_error_summary.is_empty() {
                job.last_error_summary.clone()
            } else {
                "Job failed".to_string()
            };
            lines.push(Line::from(format!("Reason:  {}", truncate_str(&reason, width.saturating_sub(9)))));
            lines.push(Line::from(format!(
                "Log: ./ports/{}/foundry-port.log",
                job.repo_name
            )));
        }
    }
    let text_area = Rect {
        y,
        height: inner.height.saturating_sub(y - inner.y),
        ..inner
    };
    if text_area.height > 0 {
        frame.render_widget(ratatui::widgets::Paragraph::new(lines), text_area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn job(status: &str) -> PortJobFile {
        PortJobFile {
            job_id: "job-1".into(),
            status: status.into(),
            repo_name: "spdlog".into(),
            current_stage: 7,
            current_stage_name: "AST Patcher".into(),
            iteration_count: 6,
            max_iterations: 15,
            total_errors_at_start: 48,
            current_error_count: 23,
            errors_fixed: 25,
            files_patched: 8,
            rules_applied: vec![
                "MIGRATE-NET-001".into(),
                "RULE-005".into(),
                "RULE-023".into(),
                "RULE-999".into(),
            ],
            last_error_summary: "undefined reference to 'epoll_create'".into(),
            smoke_test_verdict: Some("PASS".into()),
            elapsed_seconds: 134,
            ..Default::default()
        }
    }

    #[test]
    fn computed_percentages_match_dod() {
        let j = job("RUNNING");
        assert!((j.progress_pct() - 52.0833).abs() < 0.01, "{}", j.progress_pct());
        assert_eq!(j.iteration_pct(), 40.0);
        assert!((j.stage_pct() - 58.333).abs() < 0.01);
        assert_eq!(j.elapsed_human(), "2m14s");
    }

    #[test]
    fn bar_color_bands_match_dod() {
        let theme = Theme::dark();
        assert_eq!(errors_bar_color(70.0, &theme), theme.progress_high);
        assert_eq!(errors_bar_color(40.0, &theme), theme.progress_mid);
        assert_eq!(errors_bar_color(15.0, &theme), theme.progress_low);
        assert_eq!(iteration_bar_color(40.0, &theme), theme.progress_high);
        assert_eq!(iteration_bar_color(70.0, &theme), theme.progress_mid);
        assert_eq!(iteration_bar_color(90.0, &theme), theme.progress_low);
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

    fn render_job(j: PortJobFile, w: u16, h: u16) -> String {
        let data = PortPanelData {
            active_job: Some(j.clone()),
            last_job: Some(j),
            job_count: 1,
            last_updated: Instant::now(),
        };
        let theme = Theme::dark();
        let backend = TestBackend::new(w, h);
        let mut term = Terminal::new(backend).unwrap();
        term.draw(|f| render(f, f.area(), &data, &theme, Line::from("Port"), false))
            .unwrap();
        frame_text(term.backend())
    }

    #[test]
    fn panel3_running_complete_failed_frames() {
        let running = render_job(job("RUNNING"), 56, 16);
        assert!(running.contains("RUNNING"), "{running}");
        assert!(running.contains("Stage 7/12"), "{running}");
        assert!(running.contains("48 → 23"), "{running}");
        assert!(running.contains("iter 6/15"), "{running}");
        assert!(running.contains("Fixed:"), "{running}");
        assert!(running.contains("…+1 more"), "{running}");
        assert!(running.contains("epoll_create"), "{running}");

        let complete = render_job(job("COMPLETE"), 56, 14);
        assert!(complete.contains("COMPLETE"), "{complete}");
        assert!(complete.contains("all clear"), "{complete}");
        assert!(complete.contains("PASS"), "{complete}");
        assert!(complete.contains("PORTING_REPORT.md"), "{complete}");

        let mut failed = job("FAILED");
        failed.iteration_count = 15;
        let failed_text = render_job(failed, 56, 14);
        assert!(failed_text.contains("FAILED"), "{failed_text}");
        assert!(failed_text.contains("Convergence failure"), "{failed_text}");
        assert!(failed_text.contains("foundry-port.log"), "{failed_text}");
    }

    #[test]
    fn panel3_empty_and_condensed() {
        let theme = Theme::dark();
        let backend = TestBackend::new(48, 10);
        let mut term = Terminal::new(backend).unwrap();
        term.draw(|f| {
            render(
                f,
                f.area(),
                &PortPanelData::default(),
                &theme,
                Line::from("Port"),
                false,
            );
        })
        .unwrap();
        let text = frame_text(term.backend());
        assert!(text.contains("No porting jobs."), "{text}");
        assert!(text.contains("Press p to start"), "{text}");

        let condensed = render_job(job("RUNNING"), 56, 7);
        assert!(condensed.contains("48→23"), "{condensed}");
        assert!(!condensed.contains("Rules:"), "condensed drops rules:\n{condensed}");
    }

    #[test]
    fn scan_selects_active_and_focus() {
        let dir = tempfile::tempdir().unwrap();
        let mut old = job("COMPLETE");
        old.job_id = "old".into();
        old.start_time_utc = "2026-12-17T09:00:00Z".into();
        let mut active = job("RUNNING");
        active.job_id = "active".into();
        active.start_time_utc = "2026-12-17T10:00:00Z".into();
        std::fs::write(
            dir.path().join("old.json"),
            serde_json::to_string(&old).unwrap(),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("active.json"),
            serde_json::to_string(&active).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.path().join("junk.json"), "{not json").unwrap();

        let data = scan(dir.path(), None);
        // Spec 16.4.4: the corrupt junk.json now surfaces as a DEAD
        // placeholder instead of vanishing (job_count 3, not 2).
        assert_eq!(data.job_count, 3);
        assert_eq!(data.active_job.as_ref().unwrap().job_id, "active");
        assert_eq!(data.last_job.as_ref().unwrap().job_id, "active");
        let focused_dead = scan(dir.path(), Some("junk"));
        let dead = focused_dead.active_job.as_ref().unwrap();
        assert_eq!(dead.status_enum(), PortJobStatus::Dead);
        assert!(dead.last_error_summary.contains("DEAD"), "{dead:?}");

        let focused = scan(dir.path(), Some("old"));
        assert_eq!(focused.active_job.as_ref().unwrap().job_id, "old");
        assert_eq!(focused.last_job.as_ref().unwrap().job_id, "active");
    }
}
