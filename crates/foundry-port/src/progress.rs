//! The live pipeline progress display (§5.3.3).
//!
//! A multi-line display over all twelve stages: the running stage
//! shows a spinner, completed stages get ✓, failed stages ✗, plus a
//! live iteration counter and error count during the fix loop. This
//! display is the face of `foundry port`, so the rendering sits
//! behind the [`ProgressReporter`] trait: [`IndicatifProgress`] for
//! interactive terminals, [`PlainProgress`] (stderr lines) for
//! `--quiet`, `--json`, and pipes, where animated bars would corrupt
//! machine-readable output.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressStyle};

use crate::pipeline::Stage;

/// Everything the pipeline needs to say about its own progress.
pub trait ProgressReporter: Send + Sync {
    /// A stage started running (spinner on).
    fn stage_started(&self, stage: Stage);
    /// A stage finished; `ok` selects ✓ or ✗.
    fn stage_finished(&self, stage: Stage, ok: bool);
    /// The fix loop is at iteration `current` of `max` (§5.2.3).
    fn set_iteration(&self, current: u32, max: u32);
    /// `remaining` unresolved errors (§5.3.3 live error count).
    fn set_error_count(&self, remaining: usize);
    /// A free-form line (warnings, stage explanations).
    fn note(&self, message: &str);
}

// ---------------------------------------------------------------------
// Indicatif rendering

/// MultiProgress rendering: one spinner line per stage (§5.3.3).
pub struct IndicatifProgress {
    multi: MultiProgress,
    bars: Mutex<HashMap<Stage, ProgressBar>>,
    iteration: Mutex<(u32, u32)>,
    errors: Mutex<usize>,
}

impl IndicatifProgress {
    /// Creates the display, drawing to stderr at a limited rate.
    pub fn new() -> Self {
        let multi = MultiProgress::new();
        multi.set_draw_target(ProgressDrawTarget::stderr_with_hz(10));
        Self {
            multi,
            bars: Mutex::new(HashMap::new()),
            iteration: Mutex::new((0, 0)),
            errors: Mutex::new(0),
        }
    }

    fn counter_line(&self) -> String {
        let (current, max) = *self.iteration.lock().unwrap();
        let errors = *self.errors.lock().unwrap();
        format!("Iteration {current}/{max} · {errors} errors remaining")
    }
}

impl Default for IndicatifProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl ProgressReporter for IndicatifProgress {
    fn stage_started(&self, stage: Stage) {
        let bar = ProgressBar::new_spinner();
        if let Ok(style) = ProgressStyle::with_template("{spinner:.green} {msg}") {
            bar.set_style(style);
        }
        bar.set_message(stage.label().to_string());
        bar.enable_steady_tick(Duration::from_millis(120));
        self.multi.add(bar.clone());
        self.bars.lock().unwrap().insert(stage, bar);
    }

    fn stage_finished(&self, stage: Stage, ok: bool) {
        let bar = self.bars.lock().unwrap().remove(&stage);
        let mark = if ok { "✓" } else { "✗" };
        match bar {
            Some(bar) => {
                bar.set_style(ProgressStyle::default_bar());
                bar.finish_with_message(format!("{mark} {}", stage.label()));
            }
            None => {
                let _ = self.multi.println(format!("{mark} {}", stage.label()));
            }
        }
    }

    fn set_iteration(&self, current: u32, max: u32) {
        *self.iteration.lock().unwrap() = (current, max);
        let _ = self.multi.println(self.counter_line());
    }

    fn set_error_count(&self, remaining: usize) {
        *self.errors.lock().unwrap() = remaining;
        let (current, max) = *self.iteration.lock().unwrap();
        if max > 0 {
            let _ = self.multi.println(self.counter_line());
        }
        let _ = current;
    }

    fn note(&self, message: &str) {
        let _ = self.multi.println(message);
    }
}

// ---------------------------------------------------------------------
// Plain-line rendering

/// Line-oriented rendering for non-interactive output. Every event
/// is recorded in memory (tests assert on it); `echo` additionally
/// writes lines to stderr.
pub struct PlainProgress {
    echo: bool,
    lines: Mutex<Vec<String>>,
}

impl PlainProgress {
    /// Creates the renderer. With `echo=false` (quiet/JSON mode)
    /// lines are recorded but never printed.
    pub fn new(echo: bool) -> Self {
        Self {
            echo,
            lines: Mutex::new(Vec::new()),
        }
    }

    /// Every line rendered so far, in order.
    pub fn lines(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }

    fn record(&self, line: String) {
        if self.echo {
            eprintln!("{line}");
        }
        self.lines.lock().unwrap().push(line);
    }
}

impl ProgressReporter for PlainProgress {
    fn stage_started(&self, stage: Stage) {
        self.record(format!("▶ {} ({})", stage.label(), stage.spec_section()));
    }

    fn stage_finished(&self, stage: Stage, ok: bool) {
        let mark = if ok { "✓" } else { "✗" };
        self.record(format!("{mark} {}", stage.label()));
    }

    fn set_iteration(&self, current: u32, max: u32) {
        self.record(format!("Iteration {current}/{max}"));
    }

    fn set_error_count(&self, remaining: usize) {
        self.record(format!("{remaining} errors remaining"));
    }

    fn note(&self, message: &str) {
        self.record(format!("  {message}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_progress_renders_stage_lifecycle() {
        let progress = PlainProgress::new(false);
        progress.stage_started(Stage::InputValidation);
        progress.set_iteration(0, 10);
        progress.set_error_count(0);
        progress.note("workspace ready");
        progress.stage_finished(Stage::InputValidation, true);
        progress.stage_finished(Stage::RepositoryClone, false);

        let lines = progress.lines();
        assert!(lines.iter().any(|l| l.contains("Validating Input")), "{lines:?}");
        assert!(lines.iter().any(|l| l == "✓ Validating Input"), "{lines:?}");
        assert!(lines.iter().any(|l| l == "✗ Cloning"), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("Iteration 0/10")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("workspace ready")), "{lines:?}");
    }

    #[test]
    fn indicatif_progress_constructs_and_reports() {
        // Smoke test: constructing and driving the real renderer
        // must not panic (its draw target hides off-TTY).
        let progress = IndicatifProgress::new();
        progress.stage_started(Stage::InputValidation);
        progress.set_iteration(0, 10);
        progress.set_error_count(3);
        progress.note("hello");
        progress.stage_finished(Stage::InputValidation, true);
    }

    #[test]
    fn all_twelve_stage_labels_exist() {
        assert_eq!(Stage::ALL.len(), 12);
        for stage in Stage::ALL {
            assert!(!stage.label().is_empty());
            assert!(stage.spec_section().starts_with("§5."), "{}", stage.spec_section());
        }
    }
}
