//! Color theme system (spec 10.10): named color slots looked up
//! at render time; `--theme` swaps the whole `Theme` instance.
//! `NO_COLOR` presence forces mono regardless of `--theme`.

use ratatui::style::{Color, Modifier, Style};

use crate::ThemeChoice;

/// Named color slots for every dashboard surface (spec 10.10).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub background: Color,
    pub foreground: Color,
    pub border_unfocused: Color,
    pub border_focused: Color,
    pub title_text: Color,
    pub verdict_pass: Color,
    pub verdict_warn: Color,
    pub verdict_fail: Color,
    pub progress_low: Color,
    pub progress_mid: Color,
    pub progress_high: Color,
    pub table_header: Color,
    pub table_row_even: Color,
    pub table_row_odd: Color,
    pub table_selected: Color,
    pub freshness_fresh: Color,
    pub freshness_stale: Color,
    pub freshness_dead: Color,
    pub status_running: Color,
    pub status_stopped: Color,
    pub status_error: Color,
    pub dim_text: Color,
}

impl Theme {
    /// Resolves the effective theme: `NO_COLOR` set (any value)
    /// forces mono (spec 10.10); otherwise the requested choice.
    pub fn resolve(choice: ThemeChoice, no_color: bool) -> Self {
        if no_color {
            return Self::mono();
        }
        match choice {
            ThemeChoice::Dark => Self::dark(),
            ThemeChoice::Light => Self::light(),
            ThemeChoice::Mono => Self::mono(),
        }
    }

    /// Dark-terminal calibration (default).
    pub fn dark() -> Self {
        Self {
            background: Color::Reset,
            foreground: Color::White,
            border_unfocused: Color::DarkGray,
            border_focused: Color::Cyan,
            title_text: Color::White,
            verdict_pass: Color::Green,
            verdict_warn: Color::Yellow,
            verdict_fail: Color::Red,
            progress_low: Color::Red,
            progress_mid: Color::Yellow,
            progress_high: Color::Green,
            table_header: Color::Cyan,
            table_row_even: Color::White,
            table_row_odd: Color::Gray,
            table_selected: Color::Blue,
            freshness_fresh: Color::Green,
            freshness_stale: Color::Yellow,
            freshness_dead: Color::Red,
            status_running: Color::Green,
            status_stopped: Color::DarkGray,
            status_error: Color::Red,
            dim_text: Color::DarkGray,
        }
    }

    /// Light-terminal calibration: black text on white, darker
    /// saturated verdict hues for contrast.
    pub fn light() -> Self {
        let pass = Color::Rgb(0, 120, 0);
        let warn = Color::Rgb(146, 110, 0);
        let fail = Color::Rgb(190, 0, 0);
        Self {
            background: Color::White,
            foreground: Color::Black,
            border_unfocused: Color::Gray,
            border_focused: Color::Blue,
            title_text: Color::Black,
            verdict_pass: pass,
            verdict_warn: warn,
            verdict_fail: fail,
            progress_low: fail,
            progress_mid: warn,
            progress_high: pass,
            table_header: Color::Blue,
            table_row_even: Color::Black,
            table_row_odd: Color::Rgb(70, 70, 70),
            table_selected: Color::Blue,
            freshness_fresh: pass,
            freshness_stale: warn,
            freshness_dead: fail,
            status_running: pass,
            status_stopped: Color::Gray,
            status_error: fail,
            dim_text: Color::Rgb(90, 90, 90),
        }
    }

    /// No-color theme: every slot resets; differentiation is via
    /// bold/dim/reversed modifiers at render sites.
    pub fn mono() -> Self {
        Self {
            background: Color::Reset,
            foreground: Color::Reset,
            border_unfocused: Color::Reset,
            border_focused: Color::Reset,
            title_text: Color::Reset,
            verdict_pass: Color::Reset,
            verdict_warn: Color::Reset,
            verdict_fail: Color::Reset,
            progress_low: Color::Reset,
            progress_mid: Color::Reset,
            progress_high: Color::Reset,
            table_header: Color::Reset,
            table_row_even: Color::Reset,
            table_row_odd: Color::Reset,
            table_selected: Color::Reset,
            freshness_fresh: Color::Reset,
            freshness_stale: Color::Reset,
            freshness_dead: Color::Reset,
            status_running: Color::Reset,
            status_stopped: Color::Reset,
            status_error: Color::Reset,
            dim_text: Color::Reset,
        }
    }

    /// Border style for a panel block (spec 10.8 focus indication:
    /// focused = theme focused color; title bold when focused).
    pub fn border_style(&self, focused: bool) -> Style {
        if focused {
            Style::default().fg(self.border_focused)
        } else {
            Style::default().fg(self.border_unfocused)
        }
    }

    /// Title style (bold when focused, spec 10.8).
    pub fn title_style(&self, focused: bool) -> Style {
        let base = Style::default().fg(self.title_text);
        if focused {
            base.add_modifier(Modifier::BOLD)
        } else {
            base
        }
    }

    /// True when every slot is Reset (mono): renderers may skip
    /// color-derived branching (tests assert this for NO_COLOR).
    pub fn is_mono(&self) -> bool {
        *self == Self::mono()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_is_default_and_colorful() {
        let theme = Theme::resolve(ThemeChoice::Dark, false);
        assert_eq!(theme.border_focused, Color::Cyan);
        assert_eq!(theme.border_unfocused, Color::DarkGray);
        assert_eq!(theme.verdict_pass, Color::Green);
        assert!(!theme.is_mono());
    }

    #[test]
    fn light_differs_from_dark() {
        let light = Theme::resolve(ThemeChoice::Light, false);
        let dark = Theme::resolve(ThemeChoice::Dark, false);
        assert_ne!(light, dark);
        assert_eq!(light.foreground, Color::Black);
        assert_eq!(light.background, Color::White);
        assert_eq!(light.border_focused, Color::Blue);
    }

    #[test]
    fn no_color_forces_mono_regardless_of_choice() {
        for choice in [ThemeChoice::Dark, ThemeChoice::Light, ThemeChoice::Mono] {
            let theme = Theme::resolve(choice, true);
            assert!(theme.is_mono(), "NO_COLOR must force mono for {choice:?}");
            assert_eq!(theme.foreground, Color::Reset);
            assert_eq!(theme.border_focused, Color::Reset);
        }
        assert!(Theme::resolve(ThemeChoice::Mono, false).is_mono());
    }

    #[test]
    fn focused_border_is_brighter_and_title_bold() {
        let theme = Theme::dark();
        assert_eq!(theme.border_style(true).fg, Some(Color::Cyan));
        assert_eq!(theme.border_style(false).fg, Some(Color::DarkGray));
        assert!(
            theme
                .title_style(true)
                .add_modifier
                .contains(Modifier::BOLD)
        );
        assert!(
            !theme
                .title_style(false)
                .add_modifier
                .contains(Modifier::BOLD)
        );
    }
}
