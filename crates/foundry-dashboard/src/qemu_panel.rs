//! Panel 2: QEMU Instances (spec 10.5).
//!
//! The QEMU Poller reads instance state files directly every 2s
//! (no subprocess), performs the PID liveness check itself, and
//! TCP-probes SSH every 10s per instance (cached between cycles).
//! A READY/STARTING instance whose PID is dead is reported
//! STOPPED and the state file is updated (DoD dead-process case).

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use foundry_core::qemu::{InstanceState, InstanceStatus, InstanceStore, SystemBackend, VmBackend};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::Frame;
use tokio::sync::{mpsc, watch};

use crate::state::panel_block;
use crate::theme::Theme;
use crate::ActivityLog;

/// State-read polling interval (spec 10.5).
pub const POLL_INTERVAL: Duration = Duration::from_secs(2);
/// SSH TCP probe interval per instance (spec 10.5).
pub const PROBE_INTERVAL: Duration = Duration::from_secs(10);

/// Display status for one instance row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QemuDisplayStatus {
    Starting,
    Ready,
    Stopping,
    Stopped,
    Error,
    Unknown,
}

impl QemuDisplayStatus {
    /// Five-character status code (spec 10.5 columns).
    pub fn code(self) -> &'static str {
        match self {
            QemuDisplayStatus::Starting => "START",
            QemuDisplayStatus::Ready => "READY",
            QemuDisplayStatus::Stopping => "STOPP",
            QemuDisplayStatus::Stopped => "STOP",
            QemuDisplayStatus::Error => "ERROR",
            QemuDisplayStatus::Unknown => "UNKNW",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            QemuDisplayStatus::Starting | QemuDisplayStatus::Stopping => "⏳",
            QemuDisplayStatus::Ready => "✅",
            QemuDisplayStatus::Stopped => "⬛",
            QemuDisplayStatus::Error => "🔴",
            QemuDisplayStatus::Unknown => "❓",
        }
    }

    fn from_state(status: InstanceStatus) -> Self {
        match status {
            InstanceStatus::Starting => QemuDisplayStatus::Starting,
            InstanceStatus::Ready => QemuDisplayStatus::Ready,
            InstanceStatus::Stopping => QemuDisplayStatus::Stopping,
            InstanceStatus::Stopped => QemuDisplayStatus::Stopped,
            InstanceStatus::Error => QemuDisplayStatus::Error,
        }
    }

    /// Whether the row shows an SSH port / KVM state (live-ish).
    fn shows_port(self) -> bool {
        matches!(
            self,
            QemuDisplayStatus::Starting
                | QemuDisplayStatus::Ready
                | QemuDisplayStatus::Stopping
        )
    }
}

/// One rendered instance row (spec 10.5 `QemuInstanceDisplay`).
#[derive(Debug, Clone)]
pub struct QemuInstanceDisplay {
    pub name: String,
    pub status: QemuDisplayStatus,
    pub arch: String,
    pub ssh_port: Option<u16>,
    pub pid: Option<u32>,
    pub kvm_enabled: bool,
    pub memory_mb: u32,
    pub uptime_seconds: Option<u64>,
    pub ssh_verified: bool,
    pub last_active_ago: Option<u64>,
    /// Poller-precomputed display strings (spec 16.5.5): the
    /// render path paints these verbatim instead of recomputing
    /// humanizations per frame. Empty when the value is absent.
    pub uptime_text: String,
    pub last_active_text: String,
}

/// Panel 2 data (spec 10.5 `QemuPanelData`).
#[derive(Debug, Clone)]
pub struct QemuPanelData {
    pub instances: Vec<QemuInstanceDisplay>,
    pub last_updated: Instant,
}

impl Default for QemuPanelData {
    fn default() -> Self {
        Self {
            instances: Vec::new(),
            last_updated: Instant::now(),
        }
    }
}

/// Parses a state-file ISO timestamp (`%Y-%m-%dT%H:%M:%SZ` first,
/// then RFC3339) into UTC.
fn parse_state_time(text: &str) -> Option<DateTime<Utc>> {
    if let Ok(parsed) = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%SZ") {
        return Some(parsed.and_utc());
    }
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

/// Humanizes uptime seconds: `42s`, `42m`, `2h`, `3d` (spec 10.5).
pub fn humanize_uptime(secs: u64) -> String {
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86_400)
    }
}

/// Collects one panel snapshot from the store (sync, testable
/// with a fake `alive` closure and temp store). Returns the data
/// plus state files that must be persisted as STOPPED (dead PID
/// on a READY/STARTING instance, spec 10.5 DoD).
pub fn collect(
    store: &InstanceStore,
    alive: &dyn Fn(u32) -> bool,
    ssh_verified: &HashMap<String, bool>,
    now_utc: DateTime<Utc>,
) -> (QemuPanelData, Vec<InstanceState>) {
    let states = store.list().unwrap_or_default();
    let mut displays = Vec::with_capacity(states.len());
    let mut stopped_updates = Vec::new();
    for state in &states {
        let pid_alive = matches!(state.pid, Some(pid) if alive(pid));
        let mut status = QemuDisplayStatus::from_state(state.status);
        let dead_live = matches!(
            state.status,
            InstanceStatus::Ready | InstanceStatus::Starting
        ) && state.pid.is_some()
            && !pid_alive;
        if dead_live {
            status = QemuDisplayStatus::Stopped;
            let mut updated = state.clone();
            updated.status = InstanceStatus::Stopped;
            updated.pid = None;
            updated.touch();
            stopped_updates.push(updated);
        }
        let uptime_seconds = if status == QemuDisplayStatus::Ready {
            parse_state_time(&state.boot_time_utc)
                .map(|boot| (now_utc - boot).num_seconds().max(0) as u64)
        } else {
            None
        };
        let last_active_ago = parse_state_time(&state.last_active_utc)
            .map(|t| (now_utc - t).num_seconds().max(0) as u64);
        let uptime_text = uptime_seconds.map(humanize_uptime).unwrap_or_default();
        let last_active_text = last_active_ago
            .map(|s| crate::freshness::humanize_ago(Duration::from_secs(s)))
            .unwrap_or_default();
        displays.push(QemuInstanceDisplay {
            name: state.name.clone(),
            status,
            arch: state.arch.as_str().to_string(),
            ssh_port: if status.shows_port() && state.ssh_port > 0 {
                Some(state.ssh_port)
            } else {
                None
            },
            pid: if status == QemuDisplayStatus::Stopped {
                None
            } else {
                state.pid
            },
            kvm_enabled: state.kvm_enabled,
            memory_mb: state.memory_mb,
            uptime_seconds,
            ssh_verified: ssh_verified.get(&state.name).copied().unwrap_or(false),
            last_active_ago,
            uptime_text,
            last_active_text,
        });
    }
    (
        QemuPanelData {
            instances: displays,
            last_updated: Instant::now(),
        },
        stopped_updates,
    )
}

/// One SSH reachability probe (500ms budget, spec 10.5 cadence
/// is the caller's responsibility).
async fn probe_ssh(port: u16) -> bool {
    tokio::time::timeout(
        Duration::from_millis(500),
        tokio::net::TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    .map(|r| r.is_ok())
    .unwrap_or(false)
}

/// QEMU Poller task (spec 10.5): reads state files every 2s,
/// probes SSH every 10s per live instance, persists dead-PID
/// STOPPED transitions, sends complete snapshots.
pub async fn spawn_qemu_poller(
    instances_dir: PathBuf,
    tx: mpsc::Sender<crate::freshness::PollMsg<QemuPanelData>>,
    mut trigger_rx: mpsc::Receiver<()>,
    mut shutdown_rx: watch::Receiver<bool>,
    log: std::sync::Arc<ActivityLog>,
    initial_delay: Duration,
) {
    if !crate::freshness::sleep_unless_shutdown(initial_delay, &mut shutdown_rx).await {
        return;
    }
    let store = InstanceStore::new(instances_dir);
    let backend = SystemBackend;
    let mut verified: HashMap<String, bool> = HashMap::new();
    let mut last_probe = Instant::now() - PROBE_INTERVAL;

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
        if last_probe.elapsed() >= PROBE_INTERVAL {
            if let Ok(states) = store.list() {
                for state in &states {
                    if state.pid.is_some_and(|pid| backend.is_running(pid)) {
                        let ok = probe_ssh(state.ssh_port).await;
                        verified.insert(state.name.clone(), ok);
                    }
                }
            }
            last_probe = Instant::now();
        }
        let (data, stopped) = collect(
            &store,
            &|pid| backend.is_running(pid),
            &verified,
            Utc::now(),
        );
        for state in &stopped {
            log.log("qemu_dead_pid_stopped", &state.name);
            if let Err(err) = store.save(state) {
                log.log("qemu_dead_pid_save_failed", &format!("{}: {err:#}", state.name));
            }
        }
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

/// Renders Panel 2 (spec 10.5): empty state, compressed rows at
/// small heights, full table otherwise. `selected` is the
/// highlighted row index (reversed video); ordering (focused
/// instance first) is the caller's `data` order.
pub fn render(
    frame: &mut Frame,
    area: Rect,
    data: &QemuPanelData,
    theme: &Theme,
    title: Line<'static>,
    focused: bool,
    selected: usize,
) {
    let block = panel_block(title, theme, focused);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let width = inner.width as usize;

    if data.instances.is_empty() {
        let lines = vec![
            Line::from("No instances running."),
            Line::from(""),
            Line::from(Span::styled(
                "Press b to boot a new instance.",
                Style::default().fg(theme.dim_text),
            )),
        ];
        frame.render_widget(ratatui::widgets::Paragraph::new(lines), inner);
        return;
    }

    let row_style = |inst: &QemuInstanceDisplay, is_selected: bool| -> Style {
        if is_selected {
            if theme.is_mono() {
                return Style::default().add_modifier(Modifier::REVERSED);
            }
            return Style::default()
                .fg(Color::White)
                .bg(theme.table_selected);
        }
        let fg = match inst.status {
            QemuDisplayStatus::Ready | QemuDisplayStatus::Unknown => theme.foreground,
            QemuDisplayStatus::Starting | QemuDisplayStatus::Stopping => theme.verdict_warn,
            QemuDisplayStatus::Stopped => theme.dim_text,
            QemuDisplayStatus::Error => theme.status_error,
        };
        Style::default().fg(fg)
    };

    let mut lines: Vec<Line> = Vec::new();
    if inner.height < 6 {
        // Compressed one-line rows (spec 10.5 condensation).
        for (i, inst) in data.instances.iter().enumerate() {
            if lines.len() >= inner.height as usize {
                break;
            }
            let port = inst
                .ssh_port
                .map(|p| p.to_string())
                .unwrap_or_else(|| "—".to_string());
            let uptime = if inst.uptime_text.is_empty() {
                "—".to_string()
            } else {
                inst.uptime_text.clone()
            };
            let text = format!(
                "{}  {}  {}  {}",
                crate::state::truncate_str(&inst.name, 16),
                inst.status.icon(),
                port,
                uptime
            );
            lines.push(Line::from(Span::styled(
                crate::state::truncate_str(&text, width),
                row_style(inst, i == selected),
            )));
        }
    } else {
        let name_w = 12usize.min(width.saturating_sub(34).max(4));
        let header = format!(
            "{:<name_w$} {:<7} {:<8} {:<5} {:<6} KVM",
            "Name", "Arch", "Status", "SSH", "Uptime"
        );
        lines.push(Line::from(Span::styled(
            crate::state::truncate_str(&header, width),
            Style::default().fg(theme.table_header),
        )));
        for (i, inst) in data.instances.iter().enumerate() {
            if lines.len() >= inner.height as usize {
                break;
            }
            let port = inst
                .ssh_port
                .map(|p| p.to_string())
                .unwrap_or_else(|| "—".to_string());
            let uptime = if inst.uptime_text.is_empty() {
                "—".to_string()
            } else {
                inst.uptime_text.clone()
            };
            let kvm = match inst.status {
                QemuDisplayStatus::Stopped => "—",
                _ if inst.kvm_enabled => "✅",
                _ => "❌",
            };
            let name = crate::state::truncate_str(&inst.name, name_w);
            let style = row_style(inst, i == selected);
            let port_style = if inst.ssh_port.is_some() && !inst.ssh_verified {
                style.fg(theme.verdict_warn)
            } else {
                style
            };
            lines.push(Line::from(vec![
                Span::styled(format!("{name:<name_w$} "), style),
                Span::styled(format!("{:<7} ", inst.arch), style),
                Span::styled(
                    format!("{} {:<5}", inst.status.icon(), inst.status.code()),
                    style,
                ),
                Span::raw(" "),
                Span::styled(format!("{port:<5}"), port_style),
                Span::styled(format!(" {uptime:<6} {kvm}"), style),
            ]));
        }
    }
    frame.render_widget(ratatui::widgets::Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use foundry_core::config::Arch;
    use foundry_core::qemu::InstanceStore;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn make_state(name: &str, status: InstanceStatus, pid: Option<u32>) -> InstanceState {
        InstanceState {
            name: name.to_string(),
            status,
            pid,
            ssh_port: 10022,
            qmp_port: None,
            arch: Arch::X86_64,
            image_path: "fake.ifs".into(),
            boot_time_utc: "2026-12-17T10:00:00Z".to_string(),
            last_active_utc: "2026-12-17T10:00:30Z".to_string(),
            kvm_enabled: true,
            memory_mb: 512,
            extra_flags: Vec::new(),
            foundry_version: "0.1.0".to_string(),
        }
    }

    #[test]
    fn collect_maps_statuses_uptime_and_dead_pid() {
        let dir = tempfile::tempdir().unwrap();
        let store = InstanceStore::new(dir.path());
        store
            .save(&make_state("default", InstanceStatus::Ready, Some(111)))
            .unwrap();
        store
            .save(&make_state("arm-test", InstanceStatus::Starting, Some(222)))
            .unwrap();
        store
            .save(&make_state("old-build", InstanceStatus::Stopped, None))
            .unwrap();
        store
            .save(&make_state("broken", InstanceStatus::Error, None))
            .unwrap();
        // 111 alive, 222 dead.
        let alive = |pid: u32| pid == 111;
        let mut verified = HashMap::new();
        verified.insert("default".to_string(), true);
        let now: DateTime<Utc> = "2026-12-17T10:42:00Z".parse().unwrap();
        let (data, stopped) = collect(&store, &alive, &verified, now);
        assert_eq!(data.instances.len(), 4);
        let by_name = |n: &str| data.instances.iter().find(|i| i.name == n).unwrap();
        assert_eq!(by_name("default").status, QemuDisplayStatus::Ready);
        assert_eq!(by_name("default").uptime_seconds, Some(42 * 60));
        assert_eq!(by_name("default").ssh_port, Some(10022));
        assert!(by_name("default").ssh_verified);
        assert_eq!(by_name("arm-test").status, QemuDisplayStatus::Stopped);
        assert_eq!(by_name("arm-test").pid, None);
        assert_eq!(by_name("old-build").ssh_port, None);
        assert_eq!(by_name("broken").status, QemuDisplayStatus::Error);
        assert_eq!(stopped.len(), 1);
        assert_eq!(stopped[0].name, "arm-test");
        assert_eq!(stopped[0].status, InstanceStatus::Stopped);
    }

    #[test]
    fn humanize_uptime_scales() {
        assert_eq!(humanize_uptime(5), "5s");
        assert_eq!(humanize_uptime(42 * 60), "42m");
        assert_eq!(humanize_uptime(2 * 3600), "2h");
        assert_eq!(humanize_uptime(3 * 86_400), "3d");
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
    fn panel2_renders_all_statuses() {
        let now = Instant::now();
        let data = QemuPanelData {
            instances: vec![
                QemuInstanceDisplay {
                    name: "default".into(),
                    status: QemuDisplayStatus::Ready,
                    arch: "x86_64".into(),
                    ssh_port: Some(10022),
                    pid: Some(111),
                    kvm_enabled: true,
                    memory_mb: 512,
                    uptime_seconds: Some(42 * 60),
                    uptime_text: "42m".to_string(),
                    ssh_verified: true,
                    last_active_ago: Some(3),
                    last_active_text: "3s ago".to_string(),
                },
                QemuInstanceDisplay {
                    name: "arm-test".into(),
                    status: QemuDisplayStatus::Starting,
                    arch: "aarch64".into(),
                    ssh_port: Some(10023),
                    pid: Some(222),
                    kvm_enabled: false,
                    memory_mb: 512,
                    uptime_seconds: None,
                    uptime_text: String::new(),
                    ssh_verified: false,
                    last_active_ago: None,
                    last_active_text: String::new(),
                },
                QemuInstanceDisplay {
                    name: "old-build".into(),
                    status: QemuDisplayStatus::Stopped,
                    arch: "x86_64".into(),
                    ssh_port: None,
                    pid: None,
                    kvm_enabled: false,
                    memory_mb: 512,
                    uptime_seconds: None,
                    uptime_text: String::new(),
                    ssh_verified: false,
                    last_active_ago: Some(3600),
                    last_active_text: "1h ago".to_string(),
                },
                QemuInstanceDisplay {
                    name: "broken".into(),
                    status: QemuDisplayStatus::Error,
                    arch: "x86_64".into(),
                    ssh_port: None,
                    pid: None,
                    kvm_enabled: false,
                    memory_mb: 512,
                    uptime_seconds: None,
                    uptime_text: String::new(),
                    ssh_verified: false,
                    last_active_ago: None,
                    last_active_text: String::new(),
                },
            ],
            last_updated: now,
        };
        let theme = Theme::dark();
        let backend = TestBackend::new(56, 12);
        let mut term = Terminal::new(backend).unwrap();
        term.draw(|f| {
            render(
                f,
                f.area(),
                &data,
                &theme,
                Line::from("QEMU Instances"),
                true,
                0,
            );
        })
        .unwrap();
        let text = frame_text(term.backend());
        for expected in ["default", "READY", "10022", "42m", "START", "arm-test", "STOP", "old-build", "ERROR", "broken"] {
            assert!(text.contains(expected), "missing {expected}:\n{text}");
        }
    }

    #[test]
    fn panel2_empty_state_prompts_boot() {
        let data = QemuPanelData::default();
        let theme = Theme::dark();
        let backend = TestBackend::new(40, 8);
        let mut term = Terminal::new(backend).unwrap();
        term.draw(|f| {
            render(f, f.area(), &data, &theme, Line::from("QEMU"), false, 0);
        })
        .unwrap();
        let text = frame_text(term.backend());
        assert!(text.contains("No instances running."), "{text}");
        assert!(text.contains("Press b to boot"), "{text}");
    }
}
