//! Keyboard bindings, action outcomes, and action modals
//! (spec 10.8–10.10, 10.13 `A` key).
//!
//! `handle_key` is a pure state transition: it mutates
//! `AppState` (focus, selection, modal fields) and returns a
//! `KeyOutcome` the render loop executes (quit, refresh
//! triggers, or subprocess launches via suspend-resume).

use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use ratatui::Frame;

use crate::state::{panel_block, truncate_str, AppState, PanelId};
use crate::theme::Theme;
use crate::DashboardOptions;

/// Architectures offered by the Boot modal (spec 10.9).
pub const ARCHES: [&str; 2] = ["x86_64", "aarch64"];
/// Templates offered by the Scaffold modal (spec 10.9).
pub const TEMPLATES: [&str; 4] = ["app", "resmgr", "service", "port"];

/// A foreground command to run with the terminal suspended
/// (spec 10.8 suspend-and-resume), executed by the render loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuspendedCmd {
    /// `foundry <args…>` (exe resolved by the loop).
    Foundry(Vec<String>),
    /// Like `Foundry`, but waits for a keypress before resuming
    /// (scaffold/analyze output review, spec 10.9/10.13).
    FoundryGate(Vec<String>),
    /// `ssh -p <port> root@127.0.0.1`.
    Ssh { port: u16 },
    /// `less <path>`.
    Less(PathBuf),
}

/// What the render loop should do after a keypress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyOutcome {
    /// Nothing (state already updated / key ignored).
    None,
    /// Graceful shutdown (exit 0).
    Quit,
    /// Trigger every poller immediately (`r`).
    RefreshAll,
    /// Trigger an immediate doctor re-check (`d`).
    DoctorNow,
    /// Run in the foreground with the terminal suspended.
    Suspended(SuspendedCmd),
    /// Spawn a background subprocess (port modal; argv[0] is
    /// resolved against the foundry exe by the loop).
    Background(Vec<String>),
    /// Abort a running port job by id (kills the tracked child
    /// when the dashboard launched it; otherwise a no-op note).
    AbortJob(String),
}

/// Boot QEMU modal form state (spec 10.9).
#[derive(Debug, Clone)]
pub struct BootForm {
    pub name: String,
    pub arch_index: usize,
    pub image: String,
    pub memory: String,
    /// Active stop index: fields 0..3 (name, arch, image, memory),
    /// then Confirm (4) and Cancel (5) buttons (spec 16.3.5).
    pub field: usize,
    pub error: Option<String>,
}

/// Port Repository modal form state (spec 10.9).
#[derive(Debug, Clone)]
pub struct PortForm {
    pub url: String,
    pub instance: String,
    pub max_iter: String,
    /// Active stop index: fields 0..2 (url, instance,
    /// max_iterations), then Confirm (3) and Cancel (4).
    pub field: usize,
    pub error: Option<String>,
}

/// Scaffold modal form state (spec 10.9).
#[derive(Debug, Clone)]
pub struct ScaffoldForm {
    pub template_index: usize,
    pub name: String,
    pub dir: String,
    /// Active stop index: fields 0..2 (template, name,
    /// directory), then Confirm (3) and Cancel (4).
    pub field: usize,
    pub error: Option<String>,
}

/// Open modal (spec 10.9). At most one at a time.
#[derive(Debug, Clone)]
pub enum Modal {
    Boot(BootForm),
    Port(PortForm),
    Scaffold(ScaffoldForm),
    Help { scroll: usize },
}

impl BootForm {
    fn new(opts: &DashboardOptions) -> Self {
        let arch_index = ARCHES
            .iter()
            .position(|a| *a == opts.default_arch)
            .unwrap_or(0);
        Self {
            name: "default".to_string(),
            arch_index,
            image: opts
                .default_image
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            memory: "512".to_string(),
            field: 0,
            error: None,
        }
    }

    fn arch(&self) -> &'static str {
        ARCHES[self.arch_index % ARCHES.len()]
    }
}

impl ScaffoldForm {
    fn new() -> Self {
        Self {
            template_index: 0,
            name: String::new(),
            dir: "./".to_string(),
            field: 0,
            error: None,
        }
    }
}

/// Selected QEMU instance display row, if any.
fn selected_qemu(state: &AppState) -> Option<&crate::qemu_panel::QemuInstanceDisplay> {
    state.qemu.instances.get(state.ui.qemu_selected)
}

/// Instance name for stop/ssh actions: selected row, else the
/// `--instance` focus, else "default".
fn action_instance_name(state: &AppState, opts: &DashboardOptions) -> String {
    if let Some(inst) = selected_qemu(state) {
        return inst.name.clone();
    }
    opts.focus_instance.clone().unwrap_or_else(|| "default".to_string())
}

/// SSH port for the selected READY instance.
fn selected_ssh_port(state: &AppState) -> Option<u16> {
    selected_qemu(state).and_then(|inst| {
        if inst.status == crate::qemu_panel::QemuDisplayStatus::Ready {
            inst.ssh_port
        } else {
            None
        }
    })
}

/// Routes one key press through the binding map (spec 10.8).
/// Caller guarantees `kind == Press`.
pub fn handle_key(state: &mut AppState, key: KeyEvent, opts: &DashboardOptions) -> KeyOutcome {
    if state.ui.modal.is_some() {
        return handle_modal_key(state, key);
    }
    let ctrl_c = key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Char('q') | KeyCode::Char('Q') if !ctrl_c => KeyOutcome::Quit,
        KeyCode::Char('c') if ctrl_c => KeyOutcome::Quit,
        KeyCode::Char('?') => {
            state.ui.modal = Some(Modal::Help { scroll: 0 });
            KeyOutcome::None
        }
        KeyCode::Tab => {
            state.ui.focused = state.ui.focused.next();
            KeyOutcome::None
        }
        KeyCode::BackTab => {
            state.ui.focused = state.ui.focused.prev();
            KeyOutcome::None
        }
        KeyCode::Char('1') => focus(state, PanelId::Health),
        KeyCode::Char('2') => focus(state, PanelId::Qemu),
        KeyCode::Char('3') => focus(state, PanelId::Port),
        KeyCode::Char('4') => focus(state, PanelId::Build),
        KeyCode::Char('r') => KeyOutcome::RefreshAll,
        KeyCode::Char('d') => KeyOutcome::DoctorNow,
        KeyCode::Char('b') => {
            state.ui.modal = Some(Modal::Boot(BootForm::new(opts)));
            KeyOutcome::None
        }
        KeyCode::Char('p') => {
            state.ui.modal = Some(Modal::Port(PortForm {
                url: String::new(),
                instance: action_instance_name(state, opts),
                max_iter: "15".to_string(),
                field: 0,
                error: None,
            }));
            KeyOutcome::None
        }
        KeyCode::Char('s') if state.ui.focused == PanelId::Qemu => {
            KeyOutcome::Suspended(SuspendedCmd::Foundry(vec![
                "qemu".into(),
                "stop".into(),
                action_instance_name(state, opts),
            ]))
        }
        KeyCode::Char('s') => {
            state.ui.modal = Some(Modal::Scaffold(ScaffoldForm::new()));
            KeyOutcome::None
        }
        KeyCode::Char('x') => KeyOutcome::Suspended(SuspendedCmd::Foundry(vec![
            "qemu".into(),
            "stop".into(),
            action_instance_name(state, opts),
        ])),
        KeyCode::Char('S') => match selected_ssh_port(state) {
            Some(port) => KeyOutcome::Suspended(SuspendedCmd::Ssh { port }),
            None => KeyOutcome::None,
        },
        KeyCode::Char('A') => KeyOutcome::Suspended(SuspendedCmd::FoundryGate(vec![
            "analyze".into(),
            "buildfile".into(),
        ])),
        KeyCode::Down => {
            move_selection(state, 1);
            KeyOutcome::None
        }
        KeyCode::Up => {
            move_selection(state, -1);
            KeyOutcome::None
        }
        KeyCode::Enter => handle_enter(state, opts),
        KeyCode::Char('l') if state.ui.focused == PanelId::Qemu => {
            match selected_qemu(state) {
                Some(inst) => KeyOutcome::Suspended(SuspendedCmd::Less(
                    opts.instances_dir().join(format!("{}.log", inst.name)),
                )),
                None => KeyOutcome::None,
            }
        }
        KeyCode::Char('a') if state.ui.focused == PanelId::Port => {
            match state.port.displayed() {
                Some(job) if job.status_enum() == crate::port_panel::PortJobStatus::Running => {
                    KeyOutcome::AbortJob(job.job_id.clone())
                }
                _ => KeyOutcome::None,
            }
        }
        _ => KeyOutcome::None,
    }
}

fn focus(state: &mut AppState, panel: PanelId) -> KeyOutcome {
    state.ui.focused = panel;
    KeyOutcome::None
}

/// Arrow-key selection with wrap-around (spec 10.5/10.7).
fn move_selection(state: &mut AppState, delta: i64) {
    match state.ui.focused {
        PanelId::Qemu => {
            let len = state.qemu.instances.len();
            if len > 0 {
                let cur = state.ui.qemu_selected as i64;
                state.ui.qemu_selected = (cur + delta).rem_euclid(len as i64) as usize;
            }
        }
        PanelId::Build => {
            let len = state.build.recent_builds.len();
            if len > 0 {
                let cur = state.ui.build_selected as i64;
                state.ui.build_selected = (cur + delta).rem_euclid(len as i64) as usize;
            }
        }
        _ => {}
    }
}

fn handle_enter(state: &AppState, opts: &DashboardOptions) -> KeyOutcome {
    match state.ui.focused {
        PanelId::Qemu => match selected_ssh_port(state) {
            Some(port) => KeyOutcome::Suspended(SuspendedCmd::Ssh { port }),
            None => KeyOutcome::None,
        },
        PanelId::Port => match state.port.displayed() {
            Some(job) => KeyOutcome::Suspended(SuspendedCmd::Less(
                PathBuf::from(format!("./ports/{}/PORTING_REPORT.md", job.repo_name)),
            )),
            None => KeyOutcome::None,
        },
        PanelId::Build => match state.build.recent_builds.get(state.ui.build_selected) {
            Some(build) => {
                let _ = opts;
                KeyOutcome::Suspended(SuspendedCmd::Less(PathBuf::from(build.source_path.clone())))
            }
            None => KeyOutcome::None,
        },
        PanelId::Health => KeyOutcome::None,
    }
}

/// Name validation shared by Boot/Scaffold forms (spec 10.9):
/// alphanumeric, hyphens, underscores; non-empty.
fn valid_instance_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Modal key routing: Esc/close keys, field editing, form
/// navigation, and confirm validation (spec 10.9).
fn handle_modal_key(state: &mut AppState, key: KeyEvent) -> KeyOutcome {
    // Help modal: scroll + close only.
    if matches!(state.ui.modal, Some(Modal::Help { .. })) {
        if let Some(Modal::Help { scroll }) = &mut state.ui.modal {
            match key.code {
                KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Down => *scroll = scroll.saturating_add(1),
                KeyCode::Esc | KeyCode::Char('?') => state.ui.modal = None,
                _ => {}
            }
        }
        return KeyOutcome::None;
    }

    match key.code {
        KeyCode::Esc => {
            state.ui.modal = None;
            KeyOutcome::None
        }
        // Enter on a focused Cancel button dismisses exactly like
        // Escape (spec 16.3.5 dismiss consistency); Enter anywhere
        // else confirms.
        KeyCode::Enter if cancel_focused(state) => {
            state.ui.modal = None;
            KeyOutcome::None
        }
        KeyCode::Enter => confirm_modal(state),
        KeyCode::Tab => {
            tab_cycle(state, 1);
            KeyOutcome::None
        }
        KeyCode::BackTab => {
            tab_cycle(state, -1);
            KeyOutcome::None
        }
        KeyCode::Down => {
            cycle_field(state, 1);
            KeyOutcome::None
        }
        KeyCode::Up => {
            cycle_field(state, -1);
            KeyOutcome::None
        }
        KeyCode::Left | KeyCode::Right => {
            cycle_dropdown(state, if key.code == KeyCode::Right { 1 } else { -1 });
            KeyOutcome::None
        }
        KeyCode::Backspace => {
            edit_field(state, |s| {
                s.pop();
            });
            KeyOutcome::None
        }
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
            edit_field(state, |s| s.push(c));
            KeyOutcome::None
        }
        _ => KeyOutcome::None,
    }
}

/// Focus stops per modal (spec 16.3.5): form fields first, then
/// the Confirm and Cancel buttons. Boot: 4 fields + 2 buttons;
/// Port/Scaffold: 3 fields + 2 buttons.
fn modal_confirm_index(modal: &Modal) -> usize {
    match modal {
        Modal::Boot(_) => 4,
        Modal::Port(_) | Modal::Scaffold(_) => 3,
        Modal::Help { .. } => usize::MAX,
    }
}

fn modal_cancel_index(modal: &Modal) -> usize {
    modal_confirm_index(modal) + 1
}

fn modal_form_mut(state: &mut AppState) -> Option<(usize, &mut usize, &mut Option<String>)> {
    match &mut state.ui.modal {
        Some(Modal::Boot(f)) => Some((6, &mut f.field, &mut f.error)),
        Some(Modal::Port(f)) => Some((5, &mut f.field, &mut f.error)),
        Some(Modal::Scaffold(f)) => Some((5, &mut f.field, &mut f.error)),
        _ => None,
    }
}

/// Tab/Shift+Tab cycles focus through every stop: fields, then
/// Confirm, then Cancel (spec 16.3.5). Dropdown values are cycled
/// with ←/→ (`cycle_dropdown`), keeping Tab for focus movement.
fn tab_cycle(state: &mut AppState, delta: i64) {
    cycle_field(state, delta);
}

/// True when the Cancel button stop is focused.
fn cancel_focused(state: &AppState) -> bool {
    match &state.ui.modal {
        Some(m) => field_of(m) == modal_cancel_index(m),
        None => false,
    }
}

fn field_of(modal: &Modal) -> usize {
    match modal {
        Modal::Boot(f) => f.field,
        Modal::Port(f) => f.field,
        Modal::Scaffold(f) => f.field,
        Modal::Help { .. } => usize::MAX,
    }
}

/// Moves the active form field (↑/↓ arrows always move fields).
fn cycle_field(state: &mut AppState, delta: i64) {
    if let Some((count, field, _)) = modal_form_mut(state) {
        *field = (*field as i64 + delta).rem_euclid(count as i64) as usize;
    }
}

fn cycle_dropdown(state: &mut AppState, delta: i64) {
    match &mut state.ui.modal {
        Some(Modal::Boot(f)) if f.field == 1 => {
            f.arch_index =
                (f.arch_index as i64 + delta).rem_euclid(ARCHES.len() as i64) as usize;
        }
        Some(Modal::Scaffold(f)) if f.field == 0 => {
            f.template_index =
                (f.template_index as i64 + delta).rem_euclid(TEMPLATES.len() as i64) as usize;
        }
        _ => {}
    }
}

fn edit_field(state: &mut AppState, edit: impl Fn(&mut String)) {
    match &mut state.ui.modal {
        Some(Modal::Boot(f)) => match f.field {
            0 => edit(&mut f.name),
            2 => edit(&mut f.image),
            3 => edit(&mut f.memory),
            _ => {}
        },
        Some(Modal::Port(f)) => match f.field {
            0 => edit(&mut f.url),
            1 => edit(&mut f.instance),
            2 => edit(&mut f.max_iter),
            _ => {}
        },
        Some(Modal::Scaffold(f)) => match f.field {
            1 => edit(&mut f.name),
            2 => edit(&mut f.dir),
            _ => {}
        },
        _ => {}
    }
    // Inline validation (spec 16.3.5): re-validate the edited
    // field after every keystroke (Char or Backspace) so the
    // error line under the field tracks the current value instead
    // of only surfacing at submit. Advisory for the Boot image
    // path (existence) - submit still hard-requires non-empty only.
    let err = inline_error(state);
    match &mut state.ui.modal {
        Some(Modal::Boot(f)) => f.error = err,
        Some(Modal::Port(f)) => f.error = err,
        Some(Modal::Scaffold(f)) => f.error = err,
        _ => {}
    }
}

/// Per-keystroke validation of the currently focused field.
/// Empty values stay silent while typing (submit-time checks
/// catch them); invalid non-empty values flag immediately.
fn inline_error(state: &AppState) -> Option<String> {
    const NAME_MSG: &str = "Name must be alphanumeric, hyphens, underscores only.";
    match &state.ui.modal {
        Some(Modal::Boot(f)) => match f.field {
            0 if !f.name.is_empty() && !valid_instance_name(&f.name) => {
                Some(NAME_MSG.to_string())
            }
            2 if !f.image.is_empty() && !std::path::Path::new(&f.image).exists() => {
                Some("Image path not found.".to_string())
            }
            3 if !f.memory.is_empty()
                && f.memory.trim().parse::<u64>().map_or(true, |m| m < 256) =>
            {
                Some("Memory must be a number ≥ 256.".to_string())
            }
            _ => None,
        },
        Some(Modal::Port(f)) => match f.field {
            0 if !f.url.is_empty() && !looks_like_repo(&f.url) => {
                Some("Enter a repository URL or local path.".to_string())
            }
            1 if !f.instance.is_empty() && !valid_instance_name(&f.instance) => {
                Some(NAME_MSG.to_string())
            }
            2 if !f.max_iter.is_empty()
                && f.max_iter
                    .trim()
                    .parse::<u64>()
                    .map_or(true, |n| !(1..=1000).contains(&n)) =>
            {
                Some("Max iterations must be a number 1–1000.".to_string())
            }
            _ => None,
        },
        Some(Modal::Scaffold(f)) => match f.field {
            1 if !f.name.is_empty() && !valid_instance_name(&f.name) => {
                Some(NAME_MSG.to_string())
            }
            _ => None,
        },
        _ => None,
    }
}

fn looks_like_repo(s: &str) -> bool {
    s.contains("://")
        || s.starts_with('/')
        || s.starts_with('.')
        || s.ends_with(".git")
        || s.contains('\\')
}

fn confirm_modal(state: &mut AppState) -> KeyOutcome {
    match &state.ui.modal {
        Some(Modal::Boot(f)) => {
            if !valid_instance_name(&f.name) {
                if let Some(Modal::Boot(f)) = &mut state.ui.modal {
                    f.error = Some(
                        "Name must be alphanumeric, hyphens, underscores only.".to_string(),
                    );
                }
                return KeyOutcome::None;
            }
            if f.image.trim().is_empty() {
                if let Some(Modal::Boot(f)) = &mut state.ui.modal {
                    f.error = Some("Image path is required.".to_string());
                }
                return KeyOutcome::None;
            }
            let memory: u64 = f.memory.trim().parse().unwrap_or(0);
            if memory < 256 {
                if let Some(Modal::Boot(f)) = &mut state.ui.modal {
                    f.error = Some("Memory must be a number ≥ 256.".to_string());
                }
                return KeyOutcome::None;
            }
            let argv = vec![
                "qemu".to_string(),
                "boot".to_string(),
                f.name.clone(),
                "--arch".to_string(),
                f.arch().to_string(),
                "--image".to_string(),
                f.image.clone(),
                "--memory".to_string(),
                memory.to_string(),
                "--detach".to_string(),
            ];
            state.ui.modal = None;
            KeyOutcome::Suspended(SuspendedCmd::Foundry(argv))
        }
        Some(Modal::Port(f)) => {
            if f.url.trim().is_empty() {
                if let Some(Modal::Port(f)) = &mut state.ui.modal {
                    f.error = Some("Repository URL or path is required.".to_string());
                }
                return KeyOutcome::None;
            }
            let max_iter: u64 = f.max_iter.trim().parse().unwrap_or(0);
            if max_iter < 1 {
                if let Some(Modal::Port(f)) = &mut state.ui.modal {
                    f.error = Some("Max iterations must be a number ≥ 1.".to_string());
                }
                return KeyOutcome::None;
            }
            let argv = vec![
                "port".to_string(),
                f.url.clone(),
                "--instance".to_string(),
                f.instance.clone(),
                "--max-iter".to_string(),
                max_iter.to_string(),
                "--format".to_string(),
                "json".to_string(),
            ];
            state.ui.modal = None;
            KeyOutcome::Background(argv)
        }
        Some(Modal::Scaffold(f)) => {
            if !valid_instance_name(&f.name) {
                if let Some(Modal::Scaffold(f)) = &mut state.ui.modal {
                    f.error = Some(
                        "Name must be alphanumeric, hyphens, underscores only.".to_string(),
                    );
                }
                return KeyOutcome::None;
            }
            let argv = vec![
                "scaffold".to_string(),
                TEMPLATES[f.template_index % TEMPLATES.len()].to_string(),
                f.name.clone(),
                "--output".to_string(),
                f.dir.clone(),
            ];
            state.ui.modal = None;
            KeyOutcome::Suspended(SuspendedCmd::FoundryGate(argv))
        }
        _ => KeyOutcome::None,
    }
}

/// Centered modal rect: 60% of width (spec 10.9), given height.
fn centered_rect(area: Rect, height: u16) -> Rect {
    let w = (area.width * 60) / 100;
    let h = height.min(area.height);
    Rect {
        x: area.x + area.width.saturating_sub(w) / 2,
        y: area.y + area.height.saturating_sub(h) / 2,
        width: w,
        height: h,
    }
}

fn field_line(label: &str, value: &str, active: bool, width: usize) -> Line<'static> {
    let shown = truncate_str(value, width.saturating_sub(label.chars().count() + 4));
    let cursor = if active { "▌" } else { " " };
    let text = format!("  {label:<18} [{shown}{cursor}]");
    if active {
        Line::from(Span::styled(text, Style::default().add_modifier(Modifier::REVERSED)))
    } else {
        Line::from(text)
    }
}

/// Help modal content lines (spec 10.8/10.9 bindings by category).
pub fn help_lines() -> Vec<Line<'static>> {
    let row = |k: &str, a: &str| Line::from(format!("  {k:<14} {a}"));
    vec![
        Line::from("Global"),
        row("q / Q / Ctrl+C", "Quit dashboard"),
        row("?", "This help"),
        row("Tab / Shift+Tab", "Cycle panel focus (1→2→3→4)"),
        row("1 2 3 4", "Focus a panel directly"),
        row("r", "Refresh all data now"),
        Line::from(""),
        Line::from("Actions"),
        row("d", "Doctor re-check now"),
        row("b", "Boot QEMU…"),
        row("p", "Port repository…"),
        row("s", "Scaffold project… (QEMU panel: stop instance)"),
        row("x", "Stop focused/default instance"),
        row("S", "SSH into selected instance"),
        row("A", "Analyze buildfile"),
        Line::from(""),
        Line::from("Panel 2 — QEMU Instances"),
        row("↑ ↓", "Select instance"),
        row("Enter", "SSH into selected instance"),
        row("s", "Stop selected instance"),
        row("l", "View serial console log"),
        Line::from(""),
        Line::from("Panel 3 — Port Job"),
        row("Enter", "View full porting report"),
        row("a", "Abort running job"),
        Line::from(""),
        Line::from("Panel 4 — Build Results"),
        row("↑ ↓", "Select build"),
        row("Enter", "View build record"),
        Line::from(""),
        Line::from("Modals: [Enter] Confirm   [Esc] Cancel   [Tab] Next field"),
    ]
}

/// Confirm/Cancel button row (spec 16.3.5): the focused stop is
/// bold in the title color, the other dimmed.
fn buttons_line(confirm_focused: bool, cancel_focused: bool, theme: &Theme) -> Line<'static> {
    let styled = |label: &str, focused: bool| {
        let style = if focused {
            Style::default()
                .fg(theme.title_text)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.dim_text)
        };
        Span::styled(label.to_string(), style)
    };
    Line::from(vec![
        Span::raw("  "),
        styled("[ Confirm ]", confirm_focused),
        Span::raw("  "),
        styled("[ Cancel ]", cancel_focused),
    ])
}

/// Draws the open modal over the dashboard (spec 10.9). Called
/// by `state::draw` after the panels. Modal state lives in
/// `AppState` independent of geometry (spec 16.3.5), so a resize
/// never loses in-progress field values.
pub fn render_modal(frame: &mut Frame, area: Rect, modal: &Modal, theme: &Theme) {
    let (title, height) = match modal {
        Modal::Boot(_) => ("Boot QEMU", 10u16),
        Modal::Port(_) => ("Port Repository", 9u16),
        Modal::Scaffold(_) => ("Scaffold Project", 9u16),
        Modal::Help { .. } => ("Help — Keyboard Bindings", (area.height * 70 / 100).max(6)),
    };
    let rect = centered_rect(area, height);
    frame.render_widget(Clear, rect);
    let block = panel_block(Line::from(title.to_string()), theme, true);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let width = inner.width as usize;
    let mut lines: Vec<Line> = Vec::new();
    // (confirm stop index, current focus stop) for the button row.
    // Assigned in every form arm below; the Help arm returns early.
    let focus_stop: Option<(usize, usize)>;
    let error: Option<&str> = match modal {
        Modal::Boot(f) => {
            lines.push(Line::from(""));
            lines.push(field_line("Instance name:", &f.name, f.field == 0, width));
            lines.push(field_line("Architecture:", &format!("{} ▼", f.arch()), f.field == 1, width));
            lines.push(field_line("Image path:", &f.image, f.field == 2, width));
            lines.push(field_line("Memory (MB):", &f.memory, f.field == 3, width));
            focus_stop = Some((modal_confirm_index(modal), f.field));
            f.error.as_deref()
        }
        Modal::Port(f) => {
            lines.push(Line::from("  Repository URL or path:"));
            lines.push(field_line("", &f.url, f.field == 0, width));
            lines.push(Line::from(""));
            lines.push(field_line("QEMU instance:", &f.instance, f.field == 1, width));
            lines.push(field_line("Max iterations:", &f.max_iter, f.field == 2, width));
            focus_stop = Some((modal_confirm_index(modal), f.field));
            f.error.as_deref()
        }
        Modal::Scaffold(f) => {
            lines.push(field_line(
                "Template:",
                &format!("{} ▼", TEMPLATES[f.template_index % TEMPLATES.len()]),
                f.field == 0,
                width,
            ));
            lines.push(field_line("Name:", &f.name, f.field == 1, width));
            lines.push(field_line("Directory:", &f.dir, f.field == 2, width));
            focus_stop = Some((modal_confirm_index(modal), f.field));
            f.error.as_deref()
        }
        Modal::Help { scroll } => {
            let all = help_lines();
            let skip = (*scroll).min(all.len());
            let take = (inner.height.saturating_sub(1)) as usize;
            lines.extend(all.into_iter().skip(skip).take(take));
            lines.push(Line::from(Span::styled(
                "  [↑↓] Scroll   [Esc] Close",
                Style::default().fg(theme.dim_text),
            )));
            frame.render_widget(Paragraph::new(lines), inner);
            return;
        }
    };

    // Confirm/Cancel button row (spec 16.3.5): focus stops after
    // the last field; the focused button renders bold.
    if let Some((confirm_idx, field)) = focus_stop {
        lines.push(buttons_line(
            field == confirm_idx,
            field == confirm_idx + 1,
            theme,
        ));
    }
    if let Some(err) = error {
        lines.push(Line::from(Span::styled(
            truncate_str(&format!("  {err}"), width),
            Style::default().fg(theme.verdict_fail),
        )));
    }
    // Help line pinned to the last inner row.
    let help_text = "  [Enter] Confirm  [Esc] Cancel  [Tab] Next";
    let help_y = inner.y + inner.height.saturating_sub(1);
    while lines.len() + 1 < inner.height as usize {
        lines.push(Line::from(""));
    }
    lines.push(Line::from(Span::styled(
        truncate_str(help_text, width),
        Style::default().fg(theme.dim_text),
    )));
    let _ = help_y;
    frame.render_widget(Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEventKind, KeyModifiers};

    fn opts() -> DashboardOptions {
        DashboardOptions {
            refresh_ms: 500,
            focus_instance: None,
            focus_port_job: None,
            doctor_enabled: true,
            theme: crate::ThemeChoice::Dark,
            log_path: None,
            test_panic: false,
            perf: false,
            foundry_exe: PathBuf::from("foundry"),
            state_dir: PathBuf::from("/tmp/qnx-foundry"),
            app_version: "0.1.0".into(),
            default_image: None,
            default_arch: "x86_64".into(),
        }
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    #[test]
    fn quit_and_focus_keys() {
        let o = opts();
        let mut state = AppState::new(&o);
        assert_eq!(handle_key(&mut state, key(KeyCode::Tab), &o), KeyOutcome::None);
        assert_eq!(state.ui.focused, PanelId::Qemu);
        handle_key(&mut state, key(KeyCode::Tab), &o);
        assert_eq!(state.ui.focused, PanelId::Port);
        handle_key(&mut state, key(KeyCode::BackTab), &o);
        assert_eq!(state.ui.focused, PanelId::Qemu);
        handle_key(&mut state, key(KeyCode::Char('4')), &o);
        assert_eq!(state.ui.focused, PanelId::Build);
        handle_key(&mut state, key(KeyCode::Char('1')), &o);
        assert_eq!(state.ui.focused, PanelId::Health);
        assert_eq!(handle_key(&mut state, key(KeyCode::Char('q')), &o), KeyOutcome::Quit);
        let ctrl_c = KeyEvent {
            code: KeyCode::Char('c'),
            modifiers: KeyModifiers::CONTROL,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        };
        assert_eq!(handle_key(&mut state, ctrl_c, &o), KeyOutcome::Quit);
        assert_eq!(
            handle_key(&mut state, key(KeyCode::Char('r')), &o),
            KeyOutcome::RefreshAll
        );
        assert_eq!(
            handle_key(&mut state, key(KeyCode::Char('d')), &o),
            KeyOutcome::DoctorNow
        );
    }

    #[test]
    fn boot_modal_validation_and_confirm() {
        let o = opts();
        let mut state = AppState::new(&o);
        handle_key(&mut state, key(KeyCode::Char('b')), &o);
        assert!(matches!(state.ui.modal, Some(Modal::Boot(_))));
        // Type an invalid char into the name field, confirm -> error.
        handle_key(&mut state, key(KeyCode::Char('!')), &o);
        assert_eq!(handle_key(&mut state, key(KeyCode::Enter), &o), KeyOutcome::None);
        match &state.ui.modal {
            Some(Modal::Boot(f)) => {
                assert_eq!(
                    f.error.as_deref(),
                    Some("Name must be alphanumeric, hyphens, underscores only.")
                );
            }
            _ => panic!("boot modal expected"),
        }
        // Backspace the bad char, supply image via field 2, confirm.
        handle_key(&mut state, key(KeyCode::Backspace), &o);
        handle_key(&mut state, key(KeyCode::Tab), &o); // arch field
        handle_key(&mut state, key(KeyCode::Down), &o); // image field (↓ always moves fields)
        for c in "fake.ifs".chars() {
            handle_key(&mut state, key(KeyCode::Char(c)), &o);
        }
        let outcome = handle_key(&mut state, key(KeyCode::Enter), &o);
        assert!(state.ui.modal.is_none(), "modal closes on confirm");
        match outcome {
            KeyOutcome::Suspended(SuspendedCmd::Foundry(argv)) => {
                assert_eq!(&argv[..2], ["qemu", "boot"]);
                assert!(argv.contains(&"--detach".to_string()), "{argv:?}");
                assert!(argv.contains(&"512".to_string()), "{argv:?}");
            }
            other => panic!("expected suspended boot, got {other:?}"),
        }
    }

    #[test]
    fn esc_cancels_modal_and_help_opens() {
        let o = opts();
        let mut state = AppState::new(&o);
        handle_key(&mut state, key(KeyCode::Char('p')), &o);
        assert!(matches!(state.ui.modal, Some(Modal::Port(_))));
        handle_key(&mut state, key(KeyCode::Esc), &o);
        assert!(state.ui.modal.is_none());
        handle_key(&mut state, key(KeyCode::Char('?')), &o);
        assert!(matches!(state.ui.modal, Some(Modal::Help { .. })));
        // q inside help scrolls/ignored, does not quit.
        assert_eq!(handle_key(&mut state, key(KeyCode::Char('q')), &o), KeyOutcome::None);
        handle_key(&mut state, key(KeyCode::Down), &o);
        match &state.ui.modal {
            Some(Modal::Help { scroll }) => assert_eq!(*scroll, 1),
            _ => panic!("help modal expected"),
        }
        handle_key(&mut state, key(KeyCode::Esc), &o);
        assert!(state.ui.modal.is_none());
    }

    #[test]
    fn modal_inline_validation_fires_per_keystroke() {
        // Spec 16.3.5: invalid input flags immediately on the
        // keystroke, without waiting for submit.
        let o = opts();
        let mut state = AppState::new(&o);
        handle_key(&mut state, key(KeyCode::Char('b')), &o);
        handle_key(&mut state, key(KeyCode::Char('!')), &o);
        match &state.ui.modal {
            Some(Modal::Boot(f)) => assert_eq!(
                f.error.as_deref(),
                Some("Name must be alphanumeric, hyphens, underscores only."),
                "inline error appears before any Enter"
            ),
            _ => panic!("boot modal expected"),
        }
        handle_key(&mut state, key(KeyCode::Backspace), &o);
        match &state.ui.modal {
            Some(Modal::Boot(f)) => {
                assert_eq!(f.error, None, "backspacing to a valid value clears it");
            }
            _ => panic!("boot modal expected"),
        }
    }

    #[test]
    fn tab_cycles_to_buttons_and_enter_on_cancel_dismisses() {
        // Spec 16.3.5: Tab cycles fields AND buttons; Enter on the
        // focused Cancel dismisses exactly like Escape.
        let o = opts();
        let mut state = AppState::new(&o);
        handle_key(&mut state, key(KeyCode::Char('p')), &o);
        // Port stops: 0 url, 1 instance, 2 max_iter, 3 Confirm, 4 Cancel.
        for _ in 0..4 {
            handle_key(&mut state, key(KeyCode::Tab), &o);
        }
        match &state.ui.modal {
            Some(Modal::Port(f)) => assert_eq!(f.field, 4, "Tab lands on the Cancel stop"),
            _ => panic!("port modal expected"),
        }
        let outcome = handle_key(&mut state, key(KeyCode::Enter), &o);
        assert_eq!(outcome, KeyOutcome::None);
        assert!(state.ui.modal.is_none(), "Enter on Cancel dismisses");
        // Focus wraps from Cancel back to the first field.
        handle_key(&mut state, key(KeyCode::Char('p')), &o);
        for _ in 0..5 {
            handle_key(&mut state, key(KeyCode::Tab), &o);
        }
        match &state.ui.modal {
            Some(Modal::Port(f)) => assert_eq!(f.field, 0, "Tab wraps Cancel -> URL field"),
            _ => panic!("port modal expected"),
        }
    }

    #[test]
    fn enter_on_confirm_stop_confirms() {
        let o = opts();
        let mut state = AppState::new(&o);
        handle_key(&mut state, key(KeyCode::Char('p')), &o);
        for c in "https://example.com/repo.git".chars() {
            handle_key(&mut state, key(KeyCode::Char(c)), &o);
        }
        for _ in 0..3 {
            handle_key(&mut state, key(KeyCode::Tab), &o);
        }
        match &state.ui.modal {
            Some(Modal::Port(f)) => assert_eq!(f.field, 3, "Tab lands on the Confirm stop"),
            _ => panic!("port modal expected"),
        }
        let outcome = handle_key(&mut state, key(KeyCode::Enter), &o);
        assert!(matches!(outcome, KeyOutcome::Background(_)), "{outcome:?}");
        assert!(state.ui.modal.is_none());
    }

    #[test]
    fn modal_state_survives_resize() {
        // Spec 16.3.5: resizing with a modal open preserves the
        // typed field values (state is geometry-independent).
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let o = opts();
        let mut state = AppState::new(&o);
        handle_key(&mut state, key(KeyCode::Char('b')), &o);
        handle_key(&mut state, key(KeyCode::Char('X')), &o);
        let draw_text = |w: u16, h: u16| {
            let backend = TestBackend::new(w, h);
            let mut term = Terminal::new(backend).unwrap();
            term.draw(|f| crate::state::draw(f, &state, &Theme::dark(), &o))
                .unwrap();
            let buffer = term.backend().buffer();
            let mut out = String::new();
            for y in 0..buffer.area().height {
                for x in 0..buffer.area().width {
                    out.push_str(buffer[(x, y)].symbol());
                }
                out.push('\n');
            }
            out
        };
        let big = draw_text(120, 40);
        assert!(big.contains("defaultX"), "typed value rendered at 120x40:\n{big}");
        assert!(big.contains("[ Confirm ]"), "button row rendered:\n{big}");
        let small = draw_text(80, 24);
        assert!(small.contains("defaultX"), "typed value survives resize to 80x24:\n{small}");
        assert!(matches!(state.ui.modal, Some(Modal::Boot(_))));
    }

    #[test]
    fn port_modal_confirm_launches_background() {
        let o = opts();
        let mut state = AppState::new(&o);
        handle_key(&mut state, key(KeyCode::Char('p')), &o);
        for c in "https://example.com/repo.git".chars() {
            handle_key(&mut state, key(KeyCode::Char(c)), &o);
        }
        let outcome = handle_key(&mut state, key(KeyCode::Enter), &o);
        match outcome {
            KeyOutcome::Background(argv) => {
                assert_eq!(argv[0], "port");
                assert!(argv.contains(&"--format".to_string()));
                assert!(argv.contains(&"json".to_string()));
            }
            other => panic!("expected background launch, got {other:?}"),
        }
        assert!(state.ui.modal.is_none());
    }

    #[test]
    fn qemu_selection_wraps_with_arrow_keys() {
        let o = opts();
        let mut state = AppState::new(&o);
        state.ui.focused = PanelId::Qemu;
        let inst = |name: &str| crate::qemu_panel::QemuInstanceDisplay {
            name: name.into(),
            status: crate::qemu_panel::QemuDisplayStatus::Ready,
            arch: "x86_64".into(),
            ssh_port: Some(2222),
            pid: Some(4242),
            kvm_enabled: false,
            memory_mb: 512,
            uptime_seconds: Some(60),
            uptime_text: "1m".to_string(),
            ssh_verified: true,
            last_active_ago: Some(0),
            last_active_text: "just now".to_string(),
        };
        state.apply_qemu(crate::qemu_panel::QemuPanelData {
            instances: vec![inst("alpha"), inst("beta")],
            last_updated: std::time::Instant::now(),
        });
        assert_eq!(state.ui.qemu_selected, 0);
        handle_key(&mut state, key(KeyCode::Down), &o);
        assert_eq!(state.ui.qemu_selected, 1);
        handle_key(&mut state, key(KeyCode::Down), &o);
        assert_eq!(state.ui.qemu_selected, 0, "wraps past the end");
        handle_key(&mut state, key(KeyCode::Up), &o);
        assert_eq!(state.ui.qemu_selected, 1, "wraps before the start");
    }

    #[test]
    fn mono_theme_frame_uses_no_colors() {
        use ratatui::backend::TestBackend;
        use ratatui::style::Color;
        use ratatui::Terminal;
        let o = opts();
        let state = AppState::new(&o);
        let theme = Theme::mono();
        let backend = TestBackend::new(120, 40);
        let mut term = Terminal::new(backend).unwrap();
        term.draw(|f| crate::state::draw(f, &state, &theme, &o))
            .unwrap();
        let buffer = term.backend().buffer();
        let mut saw_bold = false;
        for y in 0..40u16 {
            for x in 0..120u16 {
                let cell = &buffer[(x, y)];
                assert_eq!(cell.fg, Color::Reset, "mono fg at ({x},{y}): {:?}", cell.fg);
                assert_eq!(cell.bg, Color::Reset, "mono bg at ({x},{y}): {:?}", cell.bg);
                if cell.modifier.contains(Modifier::BOLD) {
                    saw_bold = true;
                }
            }
        }
        assert!(saw_bold, "focused title should still be bold in mono");
    }

    #[test]
    fn render_latency_p99_under_5ms_at_120x40() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        use std::time::{Duration, Instant};
        let o = opts();
        let mut state = AppState::new(&o);
        let health_json = r#"{"verdict":"READY","checks":[
            {"name":"qcc","category":"QNX SDP 8.0 Installation","status":"PASS","message":"ok"},
            {"name":"qemu","category":"QEMU Installation","status":"PASS","message":"ok"},
            {"name":"rustc","category":"Rust Toolchain","status":"WARN","message":"nightly recommended"}
        ]}"#;
        state.apply_health(crate::health::parse_doctor_json(health_json, 5).unwrap());
        state.apply_qemu(crate::qemu_panel::QemuPanelData {
            instances: vec![crate::qemu_panel::QemuInstanceDisplay {
                name: "alpha".into(),
                status: crate::qemu_panel::QemuDisplayStatus::Ready,
                arch: "x86_64".into(),
                ssh_port: Some(2222),
                pid: Some(4242),
                kvm_enabled: false,
                memory_mb: 512,
                uptime_seconds: Some(3600),
                uptime_text: "1h".to_string(),
                ssh_verified: true,
                last_active_ago: Some(3),
                last_active_text: "3s ago".to_string(),
            }],
            last_updated: Instant::now(),
        });
        let job: crate::port_panel::PortJobFile = serde_json::from_str(
            r#"{"job_id":"j1","status":"RUNNING","repo_name":"spdlog","current_stage":9,
                "current_stage_name":"Rebuilding","iteration_count":6,"max_iterations":15,
                "total_errors_at_start":48,"current_error_count":23,"errors_fixed":25,
                "files_patched":4,"rules_applied":["R5: epoll"],
                "last_error_summary":"undefined reference to epoll_create","elapsed_seconds":134}"#,
        )
        .unwrap();
        state.apply_port(crate::port_panel::PortPanelData {
            active_job: Some(job),
            last_job: None,
            job_count: 1,
            last_updated: Instant::now(),
        });
        let build: crate::build_panel::BuildResultFile = serde_json::from_str(
            r#"{"name":"spdlog","verdict":"FAIL","start_time_utc":"2026-12-17T10:00:00Z",
                "duration_ms":23000,"error_count":47,"warning_count":8,
                "error_summary":["undefined reference to epoll_create"]}"#,
        )
        .unwrap();
        state.apply_build(crate::build_panel::BuildPanelData {
            recent_builds: vec![build],
            trace_verdict: None,
            last_updated: Instant::now(),
        });
        let theme = Theme::dark();
        let backend = TestBackend::new(120, 40);
        let mut term = Terminal::new(backend).unwrap();
        for _ in 0..20 {
            term.draw(|f| crate::state::draw(f, &state, &theme, &o)).unwrap();
        }
        let mut samples = Vec::with_capacity(1000);
        for _ in 0..1000 {
            let start = Instant::now();
            term.draw(|f| crate::state::draw(f, &state, &theme, &o)).unwrap();
            samples.push(start.elapsed());
        }
        samples.sort();
        let p99 = samples[990];
        assert!(
            p99 < Duration::from_millis(5),
            "render p99 {p99:?} exceeds 5ms budget (spec 10.12 DoD)"
        );
    }
}
