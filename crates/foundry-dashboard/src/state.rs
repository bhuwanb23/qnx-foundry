//! Shared application state (spec 10.2): `AppState` lives
//! exclusively on the render-loop task (single writer — pollers
//! only send messages). Also holds the frame draw dispatch,
//! the action bar, panel titles/blocks, and display-width text
//! helpers shared by every panel renderer.

use std::time::{Duration, Instant};

use chrono::Utc;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph};
use ratatui::Frame;

use crate::build_panel::{self, BuildPanelData};
use crate::freshness::{self, Freshness};
use crate::health::{self, HealthPanelData};
use crate::layout::compute_layout;
use crate::port_panel::{self, PortPanelData};
use crate::qemu_panel::{self, QemuPanelData};
use crate::theme::Theme;
use crate::{actions, DashboardOptions};

/// The four dashboard panels, in tab order (spec 10.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelId {
    Health,
    Qemu,
    Port,
    Build,
}

impl PanelId {
    pub fn title(self) -> &'static str {
        match self {
            PanelId::Health => "Environment Health",
            PanelId::Qemu => "QEMU Instances",
            PanelId::Port => "Port Job Progress",
            PanelId::Build => "Build Results",
        }
    }

    pub fn next(self) -> Self {
        match self {
            PanelId::Health => PanelId::Qemu,
            PanelId::Qemu => PanelId::Port,
            PanelId::Port => PanelId::Build,
            PanelId::Build => PanelId::Health,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            PanelId::Health => PanelId::Build,
            PanelId::Qemu => PanelId::Health,
            PanelId::Port => PanelId::Qemu,
            PanelId::Build => PanelId::Port,
        }
    }

    /// Index into per-panel arrays (lifecycle trackers).
    pub fn index(self) -> usize {
        match self {
            PanelId::Health => 0,
            PanelId::Qemu => 1,
            PanelId::Port => 2,
            PanelId::Build => 3,
        }
    }

    /// Expected poll interval of this panel's data source
    /// (freshness thresholds are multiples of it, spec 10.3).
    pub fn expected_interval(self) -> Duration {
        match self {
            PanelId::Health => health::POLL_INTERVAL,
            PanelId::Qemu => qemu_panel::POLL_INTERVAL,
            PanelId::Port => port_panel::POLL_INTERVAL,
            PanelId::Build => build_panel::POLL_INTERVAL,
        }
    }
}

/// UI-only state (spec 10.2 `UiState`).
#[derive(Debug)]
pub struct UiState {
    pub focused: PanelId,
    /// Selected row in Panel 2 (index into displayed instances).
    pub qemu_selected: usize,
    /// Selected row in Panel 4 history.
    pub build_selected: usize,
    /// Whether the doctor auto-refresh poller is enabled.
    pub doctor_enabled: bool,
    /// `--instance` focus: shown first in Panel 2 (spec 10.0).
    pub focus_instance: Option<String>,
    /// Open modal, if any (spec 10.9).
    pub modal: Option<actions::Modal>,
    /// Render-loop start instant (freshness pulse/spinner phase).
    pub epoch: Instant,
}

/// Rolling frame-time statistics (spec 16.5.5): last 1000
/// `terminal.draw()` wall times, sampled by the render loop when
/// `--perf` is on and shown in the action bar.
#[derive(Debug, Default)]
pub struct FramePerf {
    samples: std::collections::VecDeque<Duration>,
}

impl FramePerf {
    /// Maximum retained samples (spec 16.5.5 rolling window).
    pub const WINDOW: usize = 1000;

    pub fn record(&mut self, frame_time: Duration) {
        if self.samples.len() >= Self::WINDOW {
            self.samples.pop_front();
        }
        self.samples.push_back(frame_time);
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    /// `"frame 2.4ms avg 3.1ms"` (one decimal, milliseconds).
    pub fn summary(&self) -> String {
        match (self.samples.back(), self.avg()) {
            (Some(last), Some(avg)) => {
                format!("frame {:.1}ms avg {:.1}ms", last.as_secs_f64() * 1000.0, avg * 1000.0)
            }
            _ => "frame —".to_string(),
        }
    }

    fn avg(&self) -> Option<f64> {
        if self.samples.is_empty() {
            None
        } else {
            let total: Duration = self.samples.iter().sum();
            Some(total.as_secs_f64() / self.samples.len() as f64)
        }
    }
}

/// Single-writer dashboard state (spec 10.2). Mutated only by
/// the render loop when channel messages arrive.
#[derive(Debug)]
pub struct AppState {
    pub health: HealthPanelData,
    pub qemu: QemuPanelData,
    pub port: PortPanelData,
    pub build: BuildPanelData,
    pub health_at: Option<Instant>,
    pub qemu_at: Option<Instant>,
    pub port_at: Option<Instant>,
    pub build_at: Option<Instant>,
    /// Per-panel polling lifecycle (spec 16.3.4), indexed by
    /// `PanelId::index`; drives the freshness dots.
    pub lifecycles: [freshness::Lifecycle; 4],
    /// Frame-time samples (spec 16.5.5; filled only with `--perf`).
    pub perf: FramePerf,
    pub ui: UiState,
}

impl AppState {
    pub fn new(opts: &DashboardOptions) -> Self {
        Self {
            health: HealthPanelData::default(),
            qemu: QemuPanelData::default(),
            port: PortPanelData::default(),
            build: BuildPanelData::default(),
            health_at: None,
            qemu_at: None,
            port_at: None,
            build_at: None,
            lifecycles: [freshness::Lifecycle::new(); 4],
            perf: FramePerf::default(),
            ui: UiState {
                focused: PanelId::Health,
                qemu_selected: 0,
                build_selected: 0,
                doctor_enabled: opts.doctor_enabled,
                focus_instance: opts.focus_instance.clone(),
                modal: None,
                epoch: Instant::now(),
            },
        }
    }

    /// Records that `panel`'s poller has started a poll (spec
    /// 16.3.4 POLLING): the render loop forwards `PollMsg::Started`.
    pub fn poll_started(&mut self, panel: PanelId, t: Instant) {
        self.lifecycles[panel.index()].poll_started(t);
    }

    fn poll_completed(&mut self, panel: PanelId, t: Instant) {
        self.lifecycles[panel.index()]
            .poll_completed(t, panel.expected_interval());
    }

    pub fn apply_health(&mut self, data: HealthPanelData) {
        let now = Instant::now();
        self.health_at = Some(now);
        self.poll_completed(PanelId::Health, now);
        self.health = data;
    }

    pub fn apply_qemu(&mut self, mut data: QemuPanelData) {
        let now = Instant::now();
        self.qemu_at = Some(now);
        self.poll_completed(PanelId::Qemu, now);
        // `--instance` focus: that instance sorts first (spec 10.0).
        if let Some(focus) = &self.ui.focus_instance {
            if let Some(pos) = data.instances.iter().position(|i| &i.name == focus) {
                let inst = data.instances.remove(pos);
                data.instances.insert(0, inst);
                self.ui.qemu_selected = 0;
            }
        }
        if self.ui.qemu_selected >= data.instances.len() {
            self.ui.qemu_selected = 0;
        }
        self.qemu = data;
    }

    pub fn apply_port(&mut self, data: PortPanelData) {
        let now = Instant::now();
        self.port_at = Some(now);
        self.poll_completed(PanelId::Port, now);
        self.port = data;
    }

    pub fn apply_build(&mut self, data: BuildPanelData) {
        let now = Instant::now();
        self.build_at = Some(now);
        self.poll_completed(PanelId::Build, now);
        self.build = data;
    }

    /// Last-received instant for a panel (freshness input).
    pub fn last_received(&self, panel: PanelId) -> Option<Instant> {
        match panel {
            PanelId::Health => self.health_at,
            PanelId::Qemu => self.qemu_at,
            PanelId::Port => self.port_at,
            PanelId::Build => self.build_at,
        }
    }

    /// Display freshness from the panel's polling lifecycle
    /// (spec 16.3.4) — never demoted by elapsed time alone.
    pub fn freshness(&self, panel: PanelId, now: Instant) -> Freshness {
        self.lifecycles[panel.index()].freshness_at(panel.expected_interval(), now)
    }
}

/// Render-loop gate (spec 10.2): draw when dirty and either the
/// event was a keypress (immediate) or the minimum refresh
/// interval has elapsed (burst coalescing). Pure — unit-tested.
pub fn render_due(dirty: bool, is_key: bool, last_render: Instant, now: Instant, refresh: Duration) -> bool {
    dirty && (is_key || now.saturating_duration_since(last_render) >= refresh)
}

/// Display width of a string (emoji/wide chars count 2, variation
/// selectors 0) — enough for panel column alignment.
pub fn str_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

fn char_width(ch: char) -> usize {
    let cp = ch as u32;
    if (0xFE00..=0xFE0F).contains(&cp) {
        0 // variation selectors
    } else if (0x1100..=0x115F).contains(&cp)
        || (0x2E80..=0xA4CF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE30..=0xFE4F).contains(&cp)
        || (0xFF00..=0xFF60).contains(&cp)
        || (0x1F300..=0x1FAFF).contains(&cp)
        || (0x2300..=0x23FF).contains(&cp)
        || (0x2600..=0x27BF).contains(&cp)
        || (0x2B00..=0x2BFF).contains(&cp)
    {
        2
    } else {
        1
    }
}

/// Truncates to `max_width` display columns, ending with `…`
/// when anything was cut (spec 10.5/10.7 truncation rules).
pub fn truncate_str(s: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if str_width(s) <= max_width {
        return s.to_string();
    }
    let budget = max_width.saturating_sub(1);
    let mut out = String::new();
    let mut used = 0usize;
    for ch in s.chars() {
        let w = char_width(ch);
        if used + w > budget {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

/// Left-pads `s` with spaces to `width` display columns.
pub fn pad_right(s: &str, width: usize) -> String {
    let w = str_width(s);
    if w >= width {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(width - w))
    }
}

/// Rounded panel block with focus-aware border/title styles.
pub fn panel_block(title: Line<'static>, theme: &Theme, focused: bool) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border_style(focused))
        .title(title)
}

/// Panel title line: bold name when focused, freshness dot, age.
pub fn panel_title(
    panel: PanelId,
    theme: &Theme,
    focused: bool,
    freshness: Freshness,
    last: Option<Instant>,
    now: Instant,
    epoch: Instant,
) -> Line<'static> {
    let pulse = freshness::pulse_on(now, epoch);
    let mut spans = vec![
        Span::styled(panel.title().to_string(), theme.title_style(focused)),
        Span::raw(" "),
        freshness::freshness_span(theme, freshness, pulse, now, epoch),
    ];
    let ago = freshness::ago_text(last, now);
    if !ago.is_empty() {
        spans.push(Span::styled(
            format!("  {ago}"),
            Style::default().fg(theme.dim_text),
        ));
    }
    // DEAD pulse: title text dims on alternate phases (spec 10.3).
    if freshness == Freshness::Dead && !pulse {
        spans[0] = spans[0].clone().style(Style::default().fg(theme.dim_text));
    }
    Line::from(spans)
}

/// Draws one full frame: too-small message, or the 2×2 grid +
/// action bar (spec 10.1/10.8). Modal overlay drawn last (10.9).
pub fn draw(frame: &mut Frame, state: &AppState, theme: &Theme, opts: &DashboardOptions) {
    let area = frame.area();
    let layout = compute_layout(area);
    if layout.too_small {
        let msg = "Terminal too small. Resize to at least 80×24 to use the dashboard.";
        let y = area.y + area.height.saturating_sub(1) / 2;
        let rect = Rect {
            x: area.x,
            y,
            width: area.width,
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(msg).alignment(ratatui::layout::Alignment::Center),
            rect,
        );
        return;
    }

    let now = Instant::now();
    let epoch = state.ui.epoch;
    let title = |panel: PanelId| {
        panel_title(
            panel,
            theme,
            state.ui.focused == panel,
            state.freshness(panel, now),
            state.last_received(panel),
            now,
            epoch,
        )
    };

    health::render(
        frame,
        layout.health,
        &state.health,
        theme,
        title(PanelId::Health),
        state.ui.focused == PanelId::Health,
        state.health_at.is_some(),
        state.ui.doctor_enabled,
    );
    qemu_panel::render(
        frame,
        layout.qemu,
        &state.qemu,
        theme,
        title(PanelId::Qemu),
        state.ui.focused == PanelId::Qemu,
        state.ui.qemu_selected,
    );
    port_panel::render(
        frame,
        layout.port,
        &state.port,
        theme,
        title(PanelId::Port),
        state.ui.focused == PanelId::Port,
    );
    build_panel::render(
        frame,
        layout.build,
        &state.build,
        theme,
        title(PanelId::Build),
        state.ui.focused == PanelId::Build,
        Utc::now(),
        freshness::spinner_frame(now, epoch),
    );
    draw_action_bar(frame, layout.action_bar, state, theme, opts);
    if let Some(modal) = &state.ui.modal {
        actions::render_modal(frame, area, modal, theme);
    }
}

/// Key-hint row (row 2) for the focused panel (spec 10.8).
pub fn context_hints(focused: PanelId) -> &'static str {
    match focused {
        PanelId::Health => "[d] Re-check now   [?] Help",
        PanelId::Qemu => "[Enter] Shell into instance  [s] Stop instance  [l] View logs",
        PanelId::Port => "[Enter] View full report  [a] Abort job",
        PanelId::Build => "[Enter] View build log",
    }
}

/// The 3-row action bar (spec 10.8). No border box: the bar is
/// exactly 3 content rows (a bordered box would halve them).
pub fn draw_action_bar(
    frame: &mut Frame,
    area: Rect,
    state: &AppState,
    theme: &Theme,
    opts: &DashboardOptions,
) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let instance_label = state
        .qemu
        .instances
        .get(state.ui.qemu_selected)
        .map(|i| i.name.clone())
        .or_else(|| opts.focus_instance.clone())
        .unwrap_or_else(|| "all".to_string());
    let clock = chrono::Local::now().format("%H:%M:%S");
    let mut row3 = format!(
        "foundry dashboard — QNX Foundry v{} — instance: {} — {}   Focused: {}",
        opts.app_version,
        instance_label,
        clock,
        state.ui.focused.title()
    );
    if opts.perf {
        // Frame-time overlay (spec 16.5.5, `--perf`).
        row3.push_str(&format!(" — {}", state.perf.summary()));
    }
    let lines = vec![
        Line::from("  [d] Doctor   [b] Boot QEMU   [p] Port repo   [s] Scaffold   [q] Quit"),
        Line::from(Span::styled(
            format!("  {}", context_hints(state.ui.focused)),
            Style::default().fg(theme.dim_text),
        )),
        Line::from(Span::styled(
            truncate_str(&row3, area.width as usize),
            Style::default().fg(theme.dim_text),
        )),
    ];
    frame.render_widget(ratatui::widgets::Paragraph::new(lines), area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_coordinates_at_120x40() {
        // Spec DoD restated through the state draw path helpers.
        let layout = compute_layout(Rect {
            x: 0,
            y: 0,
            width: 120,
            height: 40,
        });
        assert_eq!((layout.health.x, layout.health.y, layout.health.width, layout.health.height), (0, 0, 60, 18));
        assert_eq!((layout.qemu.x, layout.qemu.width), (60, 60));
        assert_eq!(layout.action_bar.y, 37);
    }

    #[test]
    fn render_due_coalesces_bursts_but_keys_are_immediate() {
        let now = Instant::now();
        let last = now - Duration::from_millis(10);
        let refresh = Duration::from_millis(500);
        // Data burst inside the refresh window: no render yet.
        assert!(!render_due(true, false, last, now, refresh));
        // Key event bypasses the floor (zero-delay input, spec 10.2).
        assert!(render_due(true, true, last, now, refresh));
        // Not dirty: never renders.
        assert!(!render_due(false, true, last, now, refresh));
        // Window elapsed: renders.
        assert!(render_due(true, false, last, now + Duration::from_millis(600), refresh));
    }

    #[test]
    fn text_width_and_truncation_handle_emoji() {
        assert_eq!(str_width("abc"), 3);
        assert_eq!(str_width("✅ READY"), 8); // emoji(2)+space+5
        assert_eq!(str_width("⚠️"), 2); // warning + variation selector(0)
        assert_eq!(truncate_str("hello world", 8), "hello w…");
        assert_eq!(truncate_str("short", 8), "short");
        assert_eq!(pad_right("ab", 5), "ab   ");
    }

    #[test]
    fn context_hints_match_dod_strings() {
        assert_eq!(
            context_hints(PanelId::Qemu),
            "[Enter] Shell into instance  [s] Stop instance  [l] View logs"
        );
        assert_eq!(
            context_hints(PanelId::Port),
            "[Enter] View full report  [a] Abort job"
        );
    }

    #[test]
    fn frame_perf_rolls_last_1000_and_summarizes() {
        // Spec 16.5.5: rolling 1000-frame window over draw times.
        let mut perf = FramePerf::default();
        assert!(perf.is_empty());
        assert_eq!(perf.summary(), "frame —");
        perf.record(Duration::from_micros(2400));
        perf.record(Duration::from_micros(3600));
        assert_eq!(perf.summary(), "frame 3.6ms avg 3.0ms");
        for _ in 0..1005 {
            perf.record(Duration::from_millis(1));
        }
        assert_eq!(perf.len(), FramePerf::WINDOW);
        assert_eq!(perf.summary(), "frame 1.0ms avg 1.0ms");
    }

    #[test]
    fn panel_index_matches_tab_order() {
        assert_eq!(PanelId::Health.index(), 0);
        assert_eq!(PanelId::Qemu.index(), 1);
        assert_eq!(PanelId::Port.index(), 2);
        assert_eq!(PanelId::Build.index(), 3);
    }

    #[test]
    fn focus_cycles_in_tab_order() {
        assert_eq!(PanelId::Health.next(), PanelId::Qemu);
        assert_eq!(PanelId::Qemu.next(), PanelId::Port);
        assert_eq!(PanelId::Port.next(), PanelId::Build);
        assert_eq!(PanelId::Build.next(), PanelId::Health);
        assert_eq!(PanelId::Health.prev(), PanelId::Build);
        assert_eq!(PanelId::Qemu.prev(), PanelId::Health);
    }
}
