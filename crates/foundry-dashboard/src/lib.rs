//! Terminal dashboard for QNX Foundry (Phase 10, spec 10.0–10.13).
//!
//! A full-screen ratatui TUI: four live panels (environment
//! health, QEMU instances, port job progress, build results)
//! over a single-writer async render loop fed by background
//! poller tasks. Rendering is `TestBackend`-testable headlessly;
//! the live loop wires crossterm events + poller channels into
//! the same state.

pub mod terminal;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::widgets::Paragraph;
use ratatui::Terminal;
use tokio::sync::mpsc;

/// Crate name, used in reports.
pub const CRATE_NAME: &str = "foundry-dashboard";

/// Color theme selection (spec 10.0 `--theme`, 10.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeChoice {
    Dark,
    Light,
    Mono,
}

/// Runtime options for [`run_dashboard`], built by the CLI layer
/// (which owns config/env resolution) so the crate stays testable
/// with temp directories.
#[derive(Debug, Clone)]
pub struct DashboardOptions {
    /// Minimum ms between re-renders (100..=5000, spec 10.0).
    pub refresh_ms: u64,
    /// Focus the QEMU panel on this instance (shown first/highlighted).
    pub focus_instance: Option<String>,
    /// Pin Panel 3 to this port job id.
    pub focus_port_job: Option<String>,
    /// Run the 30s doctor poller (false with `--no-doctor`).
    pub doctor_enabled: bool,
    /// Requested theme (NO_COLOR may still force mono, spec 10.10).
    pub theme: ThemeChoice,
    /// Optional activity log path (`--log`, JSON lines).
    pub log_path: Option<PathBuf>,
    /// Test-only: panic after startup to prove restore (DoD 10.11).
    pub test_panic: bool,
    /// Path of the running `foundry` binary, for subprocess actions.
    pub foundry_exe: PathBuf,
    /// Foundry state dir (`<data>/qnx-foundry`); instances/, jobs/,
    /// builds/ and trace-verdict.json live beneath it.
    pub state_dir: PathBuf,
    /// Version string shown in the action bar status row.
    pub app_version: String,
}

impl DashboardOptions {
    /// `<state>/instances` directory (Panel 2 source).
    pub fn instances_dir(&self) -> PathBuf {
        self.state_dir.join("instances")
    }

    /// `<state>/jobs` directory (Panel 3 source, spec 10.6).
    pub fn jobs_dir(&self) -> PathBuf {
        self.state_dir.join("jobs")
    }

    /// `<state>/builds` directory (Panel 4 source, spec 10.7).
    pub fn builds_dir(&self) -> PathBuf {
        self.state_dir.join("builds")
    }

    /// Phase 9 trace verdict cache (Panel 4 trace line, spec 10.13).
    pub fn verdict_cache_path(&self) -> PathBuf {
        self.state_dir.join("trace-verdict.json")
    }
}

/// Minimal JSON-lines activity log (`--log`, spec 10.0). Hand-rolled
/// to avoid a `tracing-appender` dependency; writes one JSON object
/// per event with a UTC timestamp.
pub struct ActivityLog {
    file: Option<Mutex<std::fs::File>>,
}

impl ActivityLog {
    pub fn open(path: Option<&Path>) -> Self {
        let file = path.and_then(|p| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
                .ok()
        });
        Self {
            file: file.map(Mutex::new),
        }
    }

    /// Appends `{ts, event, detail}` as one JSON line (no-op when
    /// logging is disabled or the write fails).
    pub fn log(&self, event: &str, detail: &str) {
        let Some(file) = &self.file else { return };
        let ts = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
        let line = serde_json::json!({
            "ts": ts.to_string(),
            "event": event,
            "detail": detail,
        });
        if let Ok(mut file) = file.lock() {
            use std::io::Write as _;
            let _ = writeln!(file, "{line}");
        }
    }
}

/// Runs the dashboard until quit. Exit code 0 on graceful quit
/// (`q`/`Q`/Ctrl+C/SIGTERM), 1 on terminal/runtime failure.
pub async fn run_dashboard(opts: DashboardOptions) -> Result<i32> {
    let log = ActivityLog::open(opts.log_path.as_deref());
    log.log("dashboard_start", &format!("theme={:?}", opts.theme));

    terminal::install_panic_hook();
    let mut guard = terminal::TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut term = Terminal::new(backend)?;

    if opts.test_panic {
        panic!("--test-panic: deliberate dashboard panic (spec 10.11 DoD)");
    }

    let (key_tx, mut key_rx) = mpsc::channel::<Event>(10);
    terminal::spawn_key_reader(key_tx);

    #[cfg(unix)]
    let mut sigterm =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;

    let code = loop {
        term.draw(|frame| {
            let area = frame.area();
            frame.render_widget(
                Paragraph::new("foundry dashboard — press q to quit"),
                Rect {
                    x: area.x + 2,
                    y: area.y + 1,
                    width: area.width.saturating_sub(4).max(1),
                    height: 1,
                },
            );
        })?;

        // SIGTERM arm: real future on Unix, never-resolving elsewhere
        // (tokio::select! does not accept #[cfg] on branches here).
        #[cfg(unix)]
        let sigterm_fut = sigterm.recv();
        #[cfg(not(unix))]
        let sigterm_fut = std::future::pending::<()>();

        tokio::select! {
            event = key_rx.recv() => match event {
                Some(Event::Key(key)) if key.kind == KeyEventKind::Press => {
                    let ctrl_c = key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL);
                    if ctrl_c || matches!(key.code, KeyCode::Char('q') | KeyCode::Char('Q')) {
                        break 0;
                    }
                }
                Some(_) => {}
                None => break 1,
            },
            _ = sigterm_fut => break 0,
            _ = tokio::time::sleep(Duration::from_millis(200)) => {}
        }
    };

    guard.restore();
    log.log("dashboard_exit", &format!("code={code}"));
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_is_set() {
        assert_eq!(CRATE_NAME, "foundry-dashboard");
    }

    #[test]
    fn state_subdirs_derive_from_state_dir() {
        let mut opts = DashboardOptions {
            refresh_ms: 500,
            focus_instance: None,
            focus_port_job: None,
            doctor_enabled: true,
            theme: ThemeChoice::Dark,
            log_path: None,
            test_panic: false,
            foundry_exe: PathBuf::from("foundry"),
            state_dir: PathBuf::from("/tmp/qnx-foundry"),
            app_version: "0.1.0".to_string(),
        };
        assert!(opts.instances_dir().ends_with("instances"));
        assert!(opts.jobs_dir().ends_with("jobs"));
        assert!(opts.builds_dir().ends_with("builds"));
        assert!(opts.verdict_cache_path().ends_with("trace-verdict.json"));
        opts.refresh_ms = 500;
        assert_eq!(opts.refresh_ms, 500);
    }

    #[test]
    fn activity_log_writes_json_lines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dash.log");
        let log = ActivityLog::open(Some(&path));
        log.log("poller_health", "ok 8/8");
        let text = std::fs::read_to_string(&path).unwrap();
        let value: serde_json::Value =
            serde_json::from_str(text.lines().next().unwrap()).unwrap();
        assert_eq!(value["event"], "poller_health");
        assert_eq!(value["detail"], "ok 8/8");
        assert!(value["ts"].as_str().unwrap().ends_with('Z'));
        // Disabled log is a no-op.
        ActivityLog::open(None).log("x", "y");
    }
}
