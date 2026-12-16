//! Convergence tracking for the auto-fix loop (§5.2.3).
//!
//! After each rebuild the current diagnostic set is compared with the
//! previous iteration's. Identical sets mean the rules are stuck
//! ([`Convergence::Stall`]); a strict subset means good progress; new
//! fingerprints mean a patch regressed the build; an empty set means
//! success. The max-iterations safety valve stops the loop even while
//! progress is being made, so [`should_stop`] is checked every round.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use crate::state::DiagnosticFingerprint;

/// Hashes one diagnostic into its error fingerprint (§5.2.3 step 1):
/// file path + line number + message text. The column is excluded on
/// purpose — reformatted code may shift columns without changing the
/// underlying error.
pub fn fingerprint(file: &str, line: u32, message: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    file.hash(&mut hasher);
    line.hash(&mut hasher);
    message.hash(&mut hasher);
    hasher.finish()
}

/// Fingerprint of a recorded diagnostic.
pub fn fingerprint_of(diagnostic: &DiagnosticFingerprint) -> u64 {
    fingerprint(&diagnostic.file, diagnostic.line, &diagnostic.message)
}

/// The fingerprint set of one iteration's diagnostics (§5.2.3 step 2).
pub fn fingerprint_set(diagnostics: &[DiagnosticFingerprint]) -> HashSet<u64> {
    diagnostics.iter().map(fingerprint_of).collect()
}

/// How an iteration compares with its predecessor (§5.2.3 steps 4–7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Convergence {
    /// Current set is empty: the build succeeds (§5.2.3 step 7).
    Success,
    /// Strict subset of the previous set: errors fixed, none added.
    Progress,
    /// Identical sets: the loop is stuck (§5.2.3 step 4).
    Stall,
    /// Contains fingerprints the previous set did not: a patch made
    /// things worse. Handled specially by the regression handler
    /// (§5.11.3); the loop itself may continue.
    Regression,
}

/// Compares two fingerprint sets (§5.2.3 steps 3–7).
pub fn compare(previous: &HashSet<u64>, current: &HashSet<u64>) -> Convergence {
    if current.is_empty() {
        return Convergence::Success;
    }
    if current == previous {
        return Convergence::Stall;
    }
    if current.is_subset(previous) {
        return Convergence::Progress;
    }
    Convergence::Regression
}

/// Why the auto-fix loop stopped (§5.2.1 exit conditions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// Zero errors remain.
    Success,
    /// The same errors appeared twice in a row.
    Stall,
    /// The configured iteration bound was reached (§5.2.3).
    MaxIterations,
}

/// Decides whether the loop must stop after iteration `iteration`
/// (1-based, the iteration that just finished).
///
/// Success and stall stop immediately; reaching `max_iterations`
/// stops regardless of progress (the safety valve). Regression does
/// not stop the loop on its own — §5.11.3 rolls the patch back and
/// retries — but the bound still applies to it.
pub fn should_stop(
    iteration: u32,
    max_iterations: u32,
    convergence: Convergence,
) -> Option<StopReason> {
    match convergence {
        Convergence::Success => Some(StopReason::Success),
        Convergence::Stall => Some(StopReason::Stall),
        Convergence::Progress | Convergence::Regression => {
            if iteration >= max_iterations {
                Some(StopReason::MaxIterations)
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(file: &str, line: u32, message: &str) -> u64 {
        fingerprint(file, line, message)
    }

    #[test]
    fn fingerprint_ignores_column_by_construction() {
        // The fingerprint inputs have no column parameter at all, and
        // identical file/line/message always hash identically.
        assert_eq!(fp("a.cpp", 42, "boom"), fp("a.cpp", 42, "boom"));
        assert_ne!(fp("a.cpp", 42, "boom"), fp("a.cpp", 43, "boom"));
        assert_ne!(fp("a.cpp", 42, "boom"), fp("b.cpp", 42, "boom"));
        assert_ne!(fp("a.cpp", 42, "boom"), fp("a.cpp", 42, "bang"));
    }

    #[test]
    fn empty_current_is_success_even_after_empty_previous() {
        let empty: HashSet<u64> = HashSet::new();
        assert_eq!(compare(&empty, &empty), Convergence::Success);
    }

    #[test]
    fn identical_sets_are_stall() {
        let prev: HashSet<u64> = [fp("a.cpp", 1, "x"), fp("a.cpp", 2, "y")].into();
        assert_eq!(compare(&prev, &prev.clone()), Convergence::Stall);
    }

    #[test]
    fn strict_subset_is_progress() {
        let prev: HashSet<u64> = [fp("a.cpp", 1, "x"), fp("a.cpp", 2, "y")].into();
        let cur: HashSet<u64> = [fp("a.cpp", 1, "x")].into();
        assert_eq!(compare(&prev, &cur), Convergence::Progress);
    }

    #[test]
    fn new_fingerprint_is_regression() {
        let prev: HashSet<u64> = [fp("a.cpp", 1, "x")].into();
        let cur: HashSet<u64> = [fp("a.cpp", 1, "x"), fp("a.cpp", 9, "new")].into();
        assert_eq!(compare(&prev, &cur), Convergence::Regression);
        // A disjoint set is also a regression: everything changed.
        let other: HashSet<u64> = [fp("a.cpp", 9, "new")].into();
        assert_eq!(compare(&prev, &other), Convergence::Regression);
    }

    #[test]
    fn stop_reasons_follow_exit_conditions() {
        assert_eq!(
            should_stop(3, 10, Convergence::Success),
            Some(StopReason::Success)
        );
        assert_eq!(
            should_stop(3, 10, Convergence::Stall),
            Some(StopReason::Stall)
        );
        assert_eq!(should_stop(3, 10, Convergence::Progress), None);
        assert_eq!(should_stop(3, 10, Convergence::Regression), None);
        assert_eq!(
            should_stop(10, 10, Convergence::Progress),
            Some(StopReason::MaxIterations)
        );
        assert_eq!(
            should_stop(10, 10, Convergence::Regression),
            Some(StopReason::MaxIterations)
        );
        // Success/stall outrank the bound at the final iteration too.
        assert_eq!(
            should_stop(10, 10, Convergence::Success),
            Some(StopReason::Success)
        );
        assert_eq!(
            should_stop(10, 10, Convergence::Stall),
            Some(StopReason::Stall)
        );
    }

    #[test]
    fn fingerprint_set_deduplicates() {
        let diag = DiagnosticFingerprint {
            file: "a.cpp".into(),
            line: 7,
            message: "same error twice".into(),
        };
        let set = fingerprint_set(&[diag.clone(), diag]);
        assert_eq!(set.len(), 1);
    }
}
