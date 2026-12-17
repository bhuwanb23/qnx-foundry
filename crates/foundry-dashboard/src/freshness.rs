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

/// Polling-lifecycle state (spec 16.3.4): tracked per panel from
/// poller Started/Data signals, replacing pure timestamp thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollLifecycle {
    /// No poll started yet.
    Idle,
    /// Poll started, not yet returned.
    Polling,
    /// Last poll completed within the expected interval.
    Fresh,
    /// Last completed poll took over 2× the interval to produce
    /// its data ("returned data older than expected").
    Stale,
    /// No poll has completed within 5× the interval.
    Dead,
}

/// Message on a poller channel (spec 16.3.4 lifecycle): `Started`
/// when a poll begins, `Data` with the finished snapshot.
#[derive(Debug)]
pub enum PollMsg<T> {
    Started(Instant),
    Data(T),
}

/// Stagger offset for poller `index` (0-based) with the given
/// interval (spec 16.5.5): `index × interval/4`, so the four
/// pollers fire evenly spread instead of in one burst.
pub fn stagger_offset(index: u32, interval: Duration) -> Duration {
    interval / 4 * index
}

/// Initial stagger sleep for a poller task (spec 16.5.5): sleeps
/// `delay` unless shutdown is signalled first. Returns false when
/// shutdown was requested (caller should exit).
pub async fn sleep_unless_shutdown(
    delay: Duration,
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
) -> bool {
    if delay.is_zero() {
        return !*shutdown.borrow();
    }
    tokio::select! {
        _ = shutdown.changed() => false,
        _ = tokio::time::sleep(delay) => !*shutdown.borrow(),
    }
}

/// Per-panel polling lifecycle accumulator (spec 16.3.4).
///
/// The display freshness is *held* while a poll is in flight and
/// only demoted by events, never by elapsed time alone: FRESH →
/// STALE happens only when a completed poll took >2× the interval
/// to produce its data. That kills the false-STALE flashes the old
/// threshold model produced when a poller legitimately ran long
/// (e.g. the 30s doctor subprocess on a loaded machine). The one
/// time-based transition is DEAD: no completion within 5× the
/// interval (connection/poller likely lost).
#[derive(Debug, Clone, Copy)]
pub struct Lifecycle {
    state: PollLifecycle,
    display: Freshness,
    poll_started: Option<Instant>,
    last_completed: Option<Instant>,
}

impl Default for Lifecycle {
    fn default() -> Self {
        Self::new()
    }
}

impl Lifecycle {
    pub fn new() -> Self {
        Self {
            state: PollLifecycle::Idle,
            display: Freshness::Pending,
            poll_started: None,
            last_completed: None,
        }
    }

    /// Current lifecycle state (before time-based DEAD checks).
    pub fn state(&self) -> PollLifecycle {
        self.state
    }

    /// A poll has started: enter POLLING, hold the displayed
    /// freshness so a slow poll cannot flash STALE.
    pub fn poll_started(&mut self, t: Instant) {
        self.state = PollLifecycle::Polling;
        self.poll_started = Some(t);
    }

    /// A poll completed at `t` with data produced since the
    /// recorded start. Over-2×-interval production time means
    /// the returned data was already old on arrival → STALE;
    /// anything else is FRESH. Completions without a recorded
    /// start (defensive) count as FRESH.
    pub fn poll_completed(&mut self, t: Instant, expected: Duration) {
        let slow = self
            .poll_started
            .is_some_and(|s| t.saturating_duration_since(s) > expected.saturating_mul(2));
        self.state = if slow {
            PollLifecycle::Stale
        } else {
            PollLifecycle::Fresh
        };
        self.display = if slow {
            Freshness::Stale
        } else {
            Freshness::Fresh
        };
        self.poll_started = None;
        self.last_completed = Some(t);
    }

    /// Display freshness at `now`: DEAD when nothing has completed
    /// within 5× the interval, Pending while IDLE or on the first
    /// in-flight poll, otherwise the held completion verdict.
    pub fn freshness_at(&self, expected: Duration, now: Instant) -> Freshness {
        if self.state == PollLifecycle::Idle {
            return Freshness::Pending;
        }
        let limit = expected.saturating_mul(5);
        if let Some(done) = self.last_completed {
            if now.saturating_duration_since(done) > limit {
                return Freshness::Dead;
            }
        } else if let Some(started) = self.poll_started {
            if now.saturating_duration_since(started) > limit {
                return Freshness::Dead;
            }
        }
        if self.state == PollLifecycle::Dead {
            return Freshness::Dead;
        }
        self.display
    }
}

/// Computes freshness from the last-update instant. `None` (no
/// data ever received) is `Pending`.
///
/// Retained as the pure threshold helper (spec 10.3 semantics);
/// the live panels now display `Lifecycle::freshness_at` (spec
/// 16.3.4), which eliminates false-STALE on slow-but-healthy polls.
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

    #[test]
    fn lifecycle_slow_poll_never_flashes_stale_while_polling() {
        // Spec 16.3.4 core case: a poll that runs long (doctor
        // subprocess under load) must not demote FRESH→STALE by
        // elapsed time while it is still in flight.
        let expected = Duration::from_secs(30);
        let t0 = Instant::now();
        let mut lc = Lifecycle::new();
        assert_eq!(lc.freshness_at(expected, t0), Freshness::Pending);
        lc.poll_started(t0);
        lc.poll_completed(t0 + Duration::from_secs(5), expected);
        assert_eq!(lc.state(), PollLifecycle::Fresh);
        // Next poll starts at 30s and runs 40s (>interval, <2x):
        // throughout, display stays FRESH - no time-based demotion.
        let t1 = t0 + Duration::from_secs(30);
        lc.poll_started(t1);
        assert_eq!(
            lc.freshness_at(expected, t1 + Duration::from_secs(39)),
            Freshness::Fresh,
            "in-flight slow poll must not flash STALE"
        );
        lc.poll_completed(t1 + Duration::from_secs(40), expected);
        assert_eq!(lc.state(), PollLifecycle::Fresh);
        assert_eq!(
            lc.freshness_at(expected, t1 + Duration::from_secs(41)),
            Freshness::Fresh
        );
    }

    #[test]
    fn lifecycle_stale_only_when_completed_poll_returns_old_data() {
        // Production time over 2x interval = data arrived old.
        let expected = Duration::from_secs(30);
        let t0 = Instant::now();
        let mut lc = Lifecycle::new();
        lc.poll_started(t0);
        lc.poll_completed(t0 + Duration::from_secs(61), expected);
        assert_eq!(lc.state(), PollLifecycle::Stale);
        assert_eq!(
            lc.freshness_at(expected, t0 + Duration::from_secs(62)),
            Freshness::Stale
        );
        // A subsequent healthy quick poll returns to FRESH.
        let t1 = t0 + Duration::from_secs(90);
        lc.poll_started(t1);
        lc.poll_completed(t1 + Duration::from_secs(2), expected);
        assert_eq!(lc.state(), PollLifecycle::Fresh);
    }

    #[test]
    fn lifecycle_dead_after_5x_without_completion() {
        let expected = Duration::from_secs(30);
        let t0 = Instant::now();
        let mut lc = Lifecycle::new();
        lc.poll_started(t0);
        lc.poll_completed(t0 + Duration::from_secs(3), expected);
        // Last completion was at t0+3s; 5x(30s)=150s of silence
        // after it crosses the DEAD limit.
        assert_eq!(
            lc.freshness_at(expected, t0 + Duration::from_secs(153)),
            Freshness::Fresh,
            "at exactly 5x since completion still counts as alive"
        );
        assert_eq!(
            lc.freshness_at(expected, t0 + Duration::from_secs(154)),
            Freshness::Dead
        );
        // Never-completed first poll running past 5x is also DEAD.
        let mut lc2 = Lifecycle::new();
        lc2.poll_started(t0);
        assert_eq!(
            lc2.freshness_at(expected, t0 + Duration::from_secs(151)),
            Freshness::Dead
        );
        assert_eq!(
            lc2.freshness_at(expected, t0 + Duration::from_secs(10)),
            Freshness::Pending,
            "first poll in flight shows the pending spinner state"
        );
    }

    #[test]
    fn stagger_offsets_spread_across_the_interval() {
        let interval = Duration::from_secs(4);
        assert_eq!(stagger_offset(0, interval), Duration::ZERO);
        assert_eq!(stagger_offset(1, interval), Duration::from_secs(1));
        assert_eq!(stagger_offset(2, interval), Duration::from_secs(2));
        assert_eq!(stagger_offset(3, interval), Duration::from_secs(3));
    }
}
