//! §6.6 — runtime confidence modifiers.
//!
//! Applied to the **final deduplicated** finding set (after §6.5),
//! combining each finding's §6.4 base confidence with the
//! preprocessor guard context recorded by Engine B's guard map:
//!
//! | Guard context | Effect |
//! |---|---|
//! | `IfdefQnx` (`#ifdef __QNX__`) | +1 level (deliberate QNX code) |
//! | `IfndefQnx` (`#ifndef __QNX__`) | −2 levels, shown `(guarded — may already be handled)` |
//! | `IfLinux` (`#ifdef __linux__` / `defined(__linux__)`) | −2 levels, same qualifier |
//! | `IfZero` (`#if 0`) | suppressed entirely — dead code, even with `--include-comments` |
//! | `VersionConditional` (`__QNX_MAJOR__`/`__QNX_MINOR__` test) | unchanged confidence, `review_required = true` |
//! | `None` | unchanged |
//!
//! Display qualifiers for the resulting confidence levels
//! (HIGH/MEDIUM_HIGH plain, MEDIUM ⚠️ note, LOW condensed,
//! VERY_LOW hidden unless `--include-comments`) are renderer
//! concerns and live in `output`.

use crate::types::{Finding, GuardContext};

/// Apply §6.6 modifiers to the deduplicated finding set.
/// `#if 0` findings are dropped; order is otherwise preserved.
pub fn apply(findings: Vec<Finding>) -> Vec<Finding> {
    findings
        .into_iter()
        .filter_map(|mut f| {
            match f.guard_context {
                GuardContext::IfZero => None,
                GuardContext::IfdefQnx => {
                    f.confidence = f.confidence.shifted(1);
                    Some(f)
                }
                GuardContext::IfndefQnx | GuardContext::IfLinux => {
                    f.confidence = f.confidence.shifted(-2);
                    Some(f)
                }
                GuardContext::VersionConditional => {
                    f.review_required = true;
                    Some(f)
                }
                GuardContext::None => Some(f),
            }
        })
        .collect()
}

/// True when the finding sits in a guard that downgraded it
/// (`#ifndef __QNX__` / `__linux__` block) — renderers show the
/// `(guarded — may already be handled)` qualifier for these.
pub fn is_guarded(finding: &Finding) -> bool {
    matches!(
        finding.guard_context,
        GuardContext::IfndefQnx | GuardContext::IfLinux
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Category, Confidence, Engine, Severity};

    fn finding(confidence: Confidence, guard: GuardContext) -> Finding {
        Finding {
            pattern_id: "MIGRATE-INT-001".into(),
            category: Category::Interrupt,
            severity: Severity::Breaking,
            confidence,
            engine: Engine::B,
            file: "src/x.c".into(),
            line: 1,
            col: 1,
            matched_text: "InterruptAttach".into(),
            node_kind: Some("call_expression".into()),
            guard_context: guard,
            co_located_patterns: Vec::new(),
            header_cascade_count: 0,
            review_required: false,
        }
    }

    #[test]
    fn confidence_shift_clamps_both_ends() {
        assert_eq!(Confidence::High.shifted(1), Confidence::High);
        assert_eq!(Confidence::Medium.shifted(1), Confidence::MediumHigh);
        assert_eq!(Confidence::MediumHigh.shifted(-2), Confidence::Low);
        assert_eq!(Confidence::Low.shifted(-2), Confidence::VeryLow);
        assert_eq!(Confidence::VeryLow.shifted(-1), Confidence::VeryLow);
        assert_eq!(Confidence::High.shifted(0), Confidence::High);
    }

    #[test]
    fn ifdef_qnx_upgrades_one_level() {
        // DoD §6.6: same pattern guarded vs unguarded — the guarded
        // finding is upgraded, the other stays at base confidence.
        let out = apply(vec![
            finding(Confidence::Medium, GuardContext::None),
            finding(Confidence::Medium, GuardContext::IfdefQnx),
        ]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].confidence, Confidence::Medium);
        assert_eq!(out[1].confidence, Confidence::MediumHigh);
    }

    #[test]
    fn ifndef_and_linux_downgrade_two_levels() {
        let out = apply(vec![
            finding(Confidence::High, GuardContext::IfndefQnx),
            finding(Confidence::High, GuardContext::IfLinux),
            finding(Confidence::Medium, GuardContext::IfndefQnx),
        ]);
        assert_eq!(out[0].confidence, Confidence::Medium);
        assert_eq!(out[1].confidence, Confidence::Medium);
        assert_eq!(out[2].confidence, Confidence::VeryLow);
        assert!(out.iter().all(is_guarded));
    }

    #[test]
    fn if_zero_is_suppressed_entirely() {
        let out = apply(vec![
            finding(Confidence::High, GuardContext::IfZero),
            finding(Confidence::High, GuardContext::None),
        ]);
        assert_eq!(out.len(), 1, "the #if 0 finding must not appear");
        assert_eq!(out[0].guard_context, GuardContext::None);
    }

    #[test]
    fn version_conditional_marks_review_required() {
        let out = apply(vec![finding(
            Confidence::High,
            GuardContext::VersionConditional,
        )]);
        assert_eq!(out.len(), 1);
        assert!(out[0].review_required);
        assert_eq!(out[0].confidence, Confidence::High, "confidence unchanged");
    }

    #[test]
    fn verdict_and_effort_band_boundaries() {
        use crate::types::{effort_score, EffortBand, Verdict};
        assert_eq!(effort_score(2, 3), 16);
        assert_eq!(effort_score(0, 0), 0);
        assert_eq!(EffortBand::from_score(0), EffortBand::Clean);
        assert_eq!(EffortBand::from_score(1), EffortBand::Minor);
        assert_eq!(EffortBand::from_score(10), EffortBand::Minor);
        assert_eq!(EffortBand::from_score(11), EffortBand::Moderate);
        assert_eq!(EffortBand::from_score(50), EffortBand::Moderate);
        assert_eq!(EffortBand::from_score(51), EffortBand::Significant);
        assert_eq!(EffortBand::from_score(150), EffortBand::Significant);
        assert_eq!(EffortBand::from_score(151), EffortBand::Major);
        assert_eq!(Verdict::from_counts(1, 1, 1), Verdict::MigrationRequired);
        assert_eq!(Verdict::from_counts(0, 1, 1), Verdict::WarningsPresent);
        assert_eq!(Verdict::from_counts(0, 0, 1), Verdict::ReviewRecommended);
        assert_eq!(Verdict::from_counts(0, 0, 0), Verdict::Clean);
    }
}
