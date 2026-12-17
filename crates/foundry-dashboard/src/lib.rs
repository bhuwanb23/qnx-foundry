//! Terminal dashboard for QNX Foundry (Phase 10, spec 10.0–10.13).
//!
//! A full-screen ratatui TUI: four live panels (environment
//! health, QEMU instances, port job progress, build results)
//! over a single-writer async render loop fed by background
//! poller tasks (spec 10.2). Rendering is `TestBackend`-testable
//! headlessly; the live loop wires crossterm events + poller
//! channels into the same state.

pub mod actions;
pub mod build_panel;
pub mod freshness;
pub mod health;
pub mod layout;
pub mod port_panel;
pub mod qemu_panel;
pub mod state;
pub mod terminal;
pub mod theme;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{Event, KeyEventKind};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use tokio::sync::{mpsc, watch};

use actions::{KeyOutcome, SuspendedCmd};
use freshness::PollMsg;
use state::AppState;
use theme::Theme;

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
    /// Show frame-time statistics in the action bar (`--perf`,
    /// spec 16.5.5: rolling 1000-frame `terminal.draw()` timings).
    pub perf: bool,
    /// Test-only: panic after startup to prove restore (DoD 10.11).
    pub test_panic: bool,
    /// Path of the running `foundry` binary, for subprocess actions.
    pub foundry_exe: PathBuf,
    /// Foundry state dir (`<data>/qnx-foundry`); instances/, jobs/,
    /// builds/ and trace-verdict.json live beneath it.
    pub state_dir: PathBuf,
    /// Version string shown in the action bar status row.
    pub app_version: String,
    /// `qemu.image` config value pre-filled in the Boot modal.
    pub default_image: Option<PathBuf>,
    /// Default architecture (`x86_64` unless configured) for the Boot modal.
    pub default_arch: String,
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

/// Runs a suspended foreground command (spec 10.8): flush,
/// restore terminal, run child to completion, optionally gate
/// on Enter, re-enter alternate screen, force full redraw.
/// Blocking by design — the render loop pauses while suspended.
fn run_suspended(
    term: &mut Terminal<CrosstermBackend<io::Stdout>>,
    guard: &mut terminal::TerminalGuard,
    cmd: &SuspendedCmd,
    exe: &std::path::Path,
    log: &ActivityLog,
) {
    let (mut command, gate, label) = match cmd {
        SuspendedCmd::Foundry(args) => {
            let mut c = std::process::Command::new(exe);
            c.args(args);
            (c, false, format!("foundry {}", args.join(" ")))
        }
        SuspendedCmd::FoundryGate(args) => {
            let mut c = std::process::Command::new(exe);
            c.args(args);
            (c, true, format!("foundry {}", args.join(" ")))
        }
        SuspendedCmd::Ssh { port } => {
            let mut c = std::process::Command::new("ssh");
            c.args(["-p", &port.to_string(), "root@127.0.0.1"]);
            (c, false, format!("ssh -p {port} root@127.0.0.1"))
        }
        SuspendedCmd::Less(path) => {
            let mut c = std::process::Command::new("less");
            c.arg(path);
            (c, false, format!("less {}", path.display()))
        }
    };
    log.log("suspend_launch", &label);
    let _ = term.flush();
    let _ = guard.suspend();
    println!("Launching {label}…");
    match command.status() {
        Ok(status) => log.log("suspend_exit", &format!("{label} -> {status}")),
        Err(err) => {
            eprintln!("foundry dashboard: could not run {label}: {err}");
            log.log("suspend_spawn_failed", &format!("{label}: {err}"));
        }
    }
    if gate {
        println!("Press Enter to return to the dashboard…");
        let mut line = String::new();
        let _ = io::stdin().read_line(&mut line);
    }
    let _ = guard.resume();
    let _ = term.clear();
}

/// Runs the dashboard until quit. Exit code 0 on graceful quit
/// (`q`/`Q`/Ctrl+C/SIGTERM), 1 on terminal/runtime failure.
// Background port launches (spec 10.9) are detached by design:
// they are reaped via try_wait scans on tick/abort and
// killed+waited at exit, but never block the UI loop on wait.
#[allow(clippy::zombie_processes)]
pub async fn run_dashboard(opts: DashboardOptions) -> Result<i32> {
    let log = std::sync::Arc::new(ActivityLog::open(opts.log_path.as_deref()));
    log.log("dashboard_start", &format!("theme={:?}", opts.theme));

    // Headless invocations (pipes/files) must fail fast, never
    // hang in the console reader: a live TUI needs a real TTY.
    {
        use crossterm::tty::IsTty as _;
        if !io::stdin().is_tty() || !io::stdout().is_tty() {
            anyhow::bail!(
                "foundry dashboard requires an interactive terminal (stdin/stdout is not a TTY)"
            );
        }
    }

    terminal::install_panic_hook();
    let mut guard = terminal::TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut term = Terminal::new(backend)?;

    if opts.test_panic {
        panic!("--test-panic: deliberate dashboard panic (spec 10.11 DoD)");
    }

    let theme = Theme::resolve(opts.theme, std::env::var_os("NO_COLOR").is_some());
    let refresh = Duration::from_millis(opts.refresh_ms.max(1));

    // Five spec channels (10.2): crossterm events via a blocking
    // reader thread (EventStream equivalent), plus one mpsc(10)
    // per poller. Poller triggers are separate unit channels.
    let (key_tx, mut key_rx) = mpsc::channel::<Event>(10);
    terminal::spawn_key_reader(key_tx);
    let (health_tx, mut health_rx) = mpsc::channel(10);
    let (qemu_tx, mut qemu_rx) = mpsc::channel(10);
    let (port_tx, mut port_rx) = mpsc::channel(10);
    let (build_tx, mut build_rx) = mpsc::channel(10);
    let (doctor_trig_tx, doctor_trig_rx) = mpsc::channel::<()>(1);
    let (refresh_trig_tx, refresh_trig_rx) = mpsc::channel::<()>(1);
    let (port_trig_tx, port_trig_rx) = mpsc::channel::<()>(1);
    let (build_trig_tx, build_trig_rx) = mpsc::channel::<()>(1);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // Poller staggering (spec 16.5.5): index x interval/4 initial
    // offsets so the four pollers fire spread out, not in a burst.
    tokio::spawn(health::spawn_health_poller(
        opts.foundry_exe.clone(),
        opts.doctor_enabled,
        health_tx,
        doctor_trig_rx,
        shutdown_rx.clone(),
        log.clone(),
        freshness::stagger_offset(0, health::POLL_INTERVAL),
    ));
    tokio::spawn(qemu_panel::spawn_qemu_poller(
        opts.instances_dir(),
        qemu_tx,
        refresh_trig_rx,
        shutdown_rx.clone(),
        log.clone(),
        freshness::stagger_offset(1, qemu_panel::POLL_INTERVAL),
    ));
    tokio::spawn(port_panel::spawn_port_watcher(
        opts.jobs_dir(),
        opts.focus_port_job.clone(),
        port_tx,
        port_trig_rx,
        shutdown_rx.clone(),
        log.clone(),
        freshness::stagger_offset(2, port_panel::POLL_INTERVAL),
    ));
    tokio::spawn(build_panel::spawn_build_watcher(
        opts.builds_dir(),
        opts.verdict_cache_path(),
        build_tx,
        build_trig_rx,
        shutdown_rx.clone(),
        log.clone(),
        freshness::stagger_offset(3, build_panel::POLL_INTERVAL),
    ));

    #[cfg(unix)]
    let mut sigterm =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;

    let mut state = AppState::new(&opts);
    let mut background: Vec<std::process::Child> = Vec::new();
    let mut last_render = Instant::now() - refresh;
    let mut dirty = true;
    let mut last_size: Option<(u16, u16)> = None;
    let mut code = 0i32;

    'outer: loop {
        // Same-tick resize (spec 16.3.3): poll the backend size
        // every pass; on change, clear and force a redraw in this
        // same pass - no blank intermediate frame and no waiting
        // out the refresh floor with a stale layout on screen.
        let cur_size = term.size().ok().map(|s| (s.width, s.height));
        if last_size.is_none() {
            last_size = cur_size;
        }
        let resized = cur_size.is_some_and(|s| last_size.is_some_and(|p| p != s));
        if resized {
            last_size = cur_size;
            let _ = term.clear();
            dirty = true;
        }
        if dirty
            && (resized || state::render_due(dirty, false, last_render, Instant::now(), refresh))
        {
            let frame_start = Instant::now();
            term.draw(|frame| state::draw(frame, &state, &theme, &opts))?;
            if opts.perf {
                state.perf.record(frame_start.elapsed());
            }
            last_render = Instant::now();
            dirty = false;
        }

        #[cfg(unix)]
        let sigterm_fut = sigterm.recv();
        #[cfg(not(unix))]
        let sigterm_fut = std::future::pending::<()>();

        tokio::select! {
            event = key_rx.recv() => {
                let Some(event) = event else { code = 1; break; };
                let Event::Key(key) = event else {
                    // Resize etc.: the loop-top backend-size poll
                    // detects the new geometry and redraws in the
                    // same pass (spec 16.3.3); just mark dirty here.
                    dirty = true;
                    continue 'outer;
                };
                if key.kind != KeyEventKind::Press {
                    continue 'outer;
                }
                match actions::handle_key(&mut state, key, &opts) {
                    KeyOutcome::Quit => break 'outer,
                    KeyOutcome::None => { dirty = true; }
                    KeyOutcome::RefreshAll => {
                        let _ = doctor_trig_tx.try_send(());
                        let _ = refresh_trig_tx.try_send(());
                        let _ = port_trig_tx.try_send(());
                        let _ = build_trig_tx.try_send(());
                        log.log("refresh_all", "key r");
                        dirty = true;
                    }
                    KeyOutcome::DoctorNow => {
                        let _ = doctor_trig_tx.try_send(());
                        log.log("doctor_now", "key d");
                    }
                    KeyOutcome::Background(argv) => {
                        log.log("background_launch", &argv.join(" "));
                        match std::process::Command::new(&opts.foundry_exe)
                            .args(&argv)
                            .stdin(std::process::Stdio::null())
                            .stdout(std::process::Stdio::null())
                            .stderr(std::process::Stdio::null())
                            .spawn()
                        {
                            Ok(child) => background.push(child),
                            Err(err) => log.log("background_spawn_failed", &err.to_string()),
                        }
                        dirty = true;
                    }
                    KeyOutcome::Suspended(cmd) => {
                        run_suspended(&mut term, &mut guard, &cmd, &opts.foundry_exe, &log);
                        dirty = true;
                        last_render = Instant::now() - refresh; // force redraw next pass
                    }
                    KeyOutcome::AbortJob(job_id) => {
                        log.log("abort_job", &job_id);
                        for child in background.iter_mut() {
                            let _ = child.kill();
                        }
                        let mut i = 0;
                        while i < background.len() {
                            match background[i].try_wait() {
                                Ok(Some(_)) => {
                                    background.remove(i);
                                }
                                _ => i += 1,
                            }
                        }
                        dirty = true;
                    }
                }
                // Keypresses redraw immediately (spec 10.2 zero-delay
                // input) once the refresh floor has passed OR now.
                if dirty && last_render.elapsed() >= refresh {
                    let frame_start = Instant::now();
                    term.draw(|frame| state::draw(frame, &state, &theme, &opts))?;
                    if opts.perf {
                        state.perf.record(frame_start.elapsed());
                    }
                    last_render = Instant::now();
                    dirty = false;
                }
            }
            Some(msg) = health_rx.recv() => {
                match msg {
                    PollMsg::Started(t) => state.poll_started(state::PanelId::Health, t),
                    PollMsg::Data(data) => {
                        state.apply_health(data);
                        dirty = true;
                    }
                }
            }
            Some(msg) = qemu_rx.recv() => {
                match msg {
                    PollMsg::Started(t) => state.poll_started(state::PanelId::Qemu, t),
                    PollMsg::Data(data) => {
                        state.apply_qemu(data);
                        dirty = true;
                    }
                }
            }
            Some(msg) = port_rx.recv() => {
                match msg {
                    PollMsg::Started(t) => state.poll_started(state::PanelId::Port, t),
                    PollMsg::Data(data) => {
                        state.apply_port(data);
                        dirty = true;
                    }
                }
            }
            Some(msg) = build_rx.recv() => {
                match msg {
                    PollMsg::Started(t) => state.poll_started(state::PanelId::Build, t),
                    PollMsg::Data(data) => {
                        state.apply_build(data);
                        dirty = true;
                    }
                }
            }
            _ = sigterm_fut => break 'outer,
            _ = tokio::time::sleep(Duration::from_millis(100)) => {
                // Reap finished background children (port modal
                // launches are detached by design, spec 10.9).
                let mut i = 0;
                while i < background.len() {
                    match background[i].try_wait() {
                        Ok(Some(_)) => {
                            background.remove(i);
                        }
                        _ => i += 1,
                    }
                }
                // Tick: freshness text, DEAD pulse, clock need
                // periodic redraws even without new data.
                if last_render.elapsed() >= refresh {
                    dirty = true;
                }
            }
        }
    }

    let _ = shutdown_tx.send(true);
    for child in background.iter_mut() {
        let _ = child.kill();
        let _ = child.wait();
    }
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
        let opts = DashboardOptions {
            refresh_ms: 500,
            focus_instance: None,
            focus_port_job: None,
            doctor_enabled: true,
            theme: ThemeChoice::Dark,
            log_path: None,
            test_panic: false,
            perf: false,
            foundry_exe: PathBuf::from("foundry"),
            state_dir: PathBuf::from("/tmp/qnx-foundry"),
            app_version: "0.1.0".to_string(),
            default_image: None,
            default_arch: "x86_64".to_string(),
        };
        assert!(opts.instances_dir().ends_with("instances"));
        assert!(opts.jobs_dir().ends_with("jobs"));
        assert!(opts.builds_dir().ends_with("builds"));
        assert!(opts.verdict_cache_path().ends_with("trace-verdict.json"));
    }

    #[tokio::test]
    async fn run_dashboard_requires_tty() {
        // With piped stdin/stdout the dashboard must fail fast
        // (exit-1 error), never hang in the console reader.
        // Skipped under a real terminal, where it would enter
        // the full-screen UI.
        use crossterm::tty::IsTty as _;
        if std::io::stdin().is_tty() && std::io::stdout().is_tty() {
            return;
        }
        let opts = DashboardOptions {
            refresh_ms: 500,
            focus_instance: None,
            focus_port_job: None,
            doctor_enabled: true,
            theme: ThemeChoice::Dark,
            log_path: None,
            test_panic: false,
            perf: false,
            foundry_exe: PathBuf::from("foundry"),
            state_dir: PathBuf::from("/tmp/qnx-foundry"),
            app_version: "0.1.0".to_string(),
            default_image: None,
            default_arch: "x86_64".to_string(),
        };
        let err = run_dashboard(opts).await.unwrap_err();
        assert!(
            err.to_string().contains("interactive terminal"),
            "{err}"
        );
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
