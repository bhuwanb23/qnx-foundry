//! Data-freshness indicator system (spec 10.3): FRESH/STALE/DEAD
//! thresholds relative to each poller's expected interval, plus
//! humanized "ago" text and the DEAD-state pulse phase.

use std::time::{Duration, Instant};

use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use crate::theme::Theme;

/// Freshness of one panel's data (spec 10.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    /// Updated within 2× the expected interval.
    Fresh,
    /// 2–5× the expected interval.
    Stale,
    /// Beyond 5× the expected interval (poller likely failed).
    Dead,
    /// Never received data yet (startup spinner).
    Pending,
}

/// Computes freshness from the last-update instant. `None` (no
/// data ever received) is `Pending`.
pub fn compute(last: Option<Instant>, expected: Duration, now: Instant) -> Freshness {
    let Some(last) = last else {
        return Freshness::Pending;
    };
    let age = now.saturating_duration_since(last);
    if age <= expected.saturating_mul(2) {
        Freshness::Fresh
    } else if age <= expected.saturating_mul(5) {
        Freshness::Stale
    } else {
        Freshness::Dead
    }
}

/// Human-readable age for panel titles: "just now" under 2s,
/// then "Ns ago" / "Nm ago" / "Nh ago" (spec 10.3 examples).
pub fn humanize_ago(age: Duration) -> String {
    let secs = age.as_secs();
    if secs < 2 {
        "just now".to_string()
    } else if secs < 60 {
        format!("{secs}s ago")
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else {
        format!("{}h ago", secs / 3600)
    }
}

/// DEAD-title pulse phase: alternates every 500ms from `epoch`
/// (spec 10.3 pulsing bright/dim on the 500ms cycle).
pub fn pulse_on(now: Instant, epoch: Instant) -> bool {
    (now.saturating_duration_since(epoch).as_millis() / 500).is_multiple_of(2)
}

/// Spinner frame for PENDING panels at `now` (rotates ~4×/s).
pub fn spinner_frame(now: Instant, epoch: Instant) -> &'static str {
    const FRAMES: [&str; 4] = ["◌", "◍", "◔", "◑"];
    let ticks = now.saturating_duration_since(epoch).as_millis() / 250;
    FRAMES[(ticks as usize) % FRAMES.len()]
}

/// The colored freshness dot span for a panel title (spec 10.3).
/// DEAD dims on alternate pulse phases; PENDING shows a spinner.
pub fn freshness_span(theme: &Theme, freshness: Freshness, pulse: bool, now: Instant, epoch: Instant) -> Span<'static> {
    match freshness {
        Freshness::Pending => Span::styled(
            spinner_frame(now, epoch).to_string(),
            Style::default().fg(theme.dim_text),
        ),
        Freshness::Fresh => Span::styled("●", Style::default().fg(theme.freshness_fresh)),
        Freshness::Stale => Span::styled("●", Style::default().fg(theme.freshness_stale)),
        Freshness::Dead => {
            let mut style = Style::default().fg(theme.freshness_dead);
            if !pulse {
                style = style.add_modifier(Modifier::DIM);
            }
            Span::styled("●", style)
        }
    }
}

/// Age text for a title ("14s ago"); empty for Pending (the
/// spinner alone signals waiting, spec 10.3 title example shows
/// dot + age once data exists).
pub fn ago_text(last: Option<Instant>, now: Instant) -> String {
    match last {
        Some(t) => humanize_ago(now.saturating_duration_since(t)),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freshness_thresholds_match_dod() {
        // DoD: 30s interval — 65s ago = STALE, 180s ago = DEAD.
        let now = Instant::now();
        let expected = Duration::from_secs(30);
        let at = |secs: u64| Some(now - Duration::from_secs(secs));
        assert_eq!(compute(at(0), expected, now), Freshness::Fresh);
        assert_eq!(compute(at(59), expected, now), Freshness::Fresh); // ≤2×60
        assert_eq!(compute(at(60), expected, now), Freshness::Fresh);
        assert_eq!(compute(at(65), expected, now), Freshness::Stale); // DoD case
        assert_eq!(compute(at(150), expected, now), Freshness::Stale); // ≤5×150
        assert_eq!(compute(at(180), expected, now), Freshness::Dead); // DoD case
        assert_eq!(compute(None, expected, now), Freshness::Pending);
    }

    #[test]
    fn humanize_ago_scales() {
        assert_eq!(humanize_ago(Duration::from_secs(0)), "just now");
        assert_eq!(humanize_ago(Duration::from_secs(1)), "just now");
        assert_eq!(humanize_ago(Duration::from_secs(2)), "2s ago");
        assert_eq!(humanize_ago(Duration::from_secs(14)), "14s ago");
        assert_eq!(humanize_ago(Duration::from_secs(59)), "59s ago");
        assert_eq!(humanize_ago(Duration::from_secs(120)), "2m ago");
        assert_eq!(humanize_ago(Duration::from_secs(7200)), "2h ago");
    }

    #[test]
    fn pulse_alternates_every_500ms() {
        let epoch = Instant::now();
        assert!(pulse_on(epoch, epoch));
        assert!(pulse_on(epoch + Duration::from_millis(499), epoch));
        assert!(!pulse_on(epoch + Duration::from_millis(500), epoch));
        assert!(pulse_on(epoch + Duration::from_millis(1000), epoch));
    }

    #[test]
    fn freshness_span_colors_come_from_theme() {
        let theme = Theme::dark();
        let now = Instant::now();
        let fresh = freshness_span(&theme, Freshness::Fresh, true, now, now);
        assert_eq!(fresh.content.as_ref(), "●");
        assert_eq!(fresh.style.fg, Some(theme.freshness_fresh));
        let stale = freshness_span(&theme, Freshness::Stale, true, now, now);
        assert_eq!(stale.style.fg, Some(theme.freshness_stale));
        let dead_on = freshness_span(&theme, Freshness::Dead, true, now, now);
        let dead_off = freshness_span(&theme, Freshness::Dead, false, now, now);
        assert_eq!(dead_on.style.fg, Some(theme.freshness_dead));
        assert!(
            dead_off.style.add_modifier.contains(Modifier::DIM),
            "DEAD pulses dim on alternate phases"
        );
        let pending = freshness_span(&theme, Freshness::Pending, true, now, now);
        assert!(["◌", "◍", "◔", "◑"].contains(&pending.content.as_ref()));
    }
}
