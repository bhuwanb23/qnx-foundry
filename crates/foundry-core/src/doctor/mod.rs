//! `foundry doctor` — environment health checker (Phase 2).
//!
//! 39 checks in 9 categories, run in parallel where safe, then one of three
//! verdicts. Every check explains what is wrong and how to fix it, and the
//! whole report is available as JSON for CI.
//!
//! Checks never modify the machine. Only `--fix` does, and it asks first.

pub mod checks;
pub mod fix;
pub mod host;
pub mod mock;

use std::path::Path;

use serde::{Serialize, Serializer};

pub use host::{Host, Os};
pub use mock::host_from_mock_file;

/// How much a failed check matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Severity {
    /// Without it, QNX Foundry cannot work.
    Required,
    /// Most features work; some are limited.
    Recommended,
    /// Nice to have.
    Optional,
}

impl Severity {
    /// Upper-case label used in JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Required => "REQUIRED",
            Severity::Recommended => "RECOMMENDED",
            Severity::Optional => "OPTIONAL",
        }
    }
}

/// Outcome of one check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Status {
    /// Works.
    Pass,
    /// Broken.
    Fail,
    /// Present but not right, or cannot be confirmed.
    Warn,
    /// A prerequisite failed, so this was not run.
    Skip,
    /// A note, never a failure.
    Info,
}

impl Status {
    /// Icon used in the terminal.
    pub fn icon(self) -> &'static str {
        match self {
            Status::Pass => "✅",
            Status::Fail => "❌",
            Status::Warn => "⚠️",
            Status::Skip => "⏭️",
            Status::Info => "ℹ️",
        }
    }

    fn is_bad(self) -> bool {
        matches!(self, Status::Fail | Status::Warn)
    }
}

/// The nine check groups, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// Checks 1-6.
    Environment,
    /// Checks 7-10.
    Sdp,
    /// Checks 11-15.
    Compiler,
    /// Checks 16-19.
    Utilities,
    /// Checks 20-25.
    Rust,
    /// Checks 26-29.
    Qemu,
    /// Checks 30-35.
    HostTools,
    /// Checks 36-37.
    Resources,
    /// Checks 38-39.
    Network,
}

impl Serialize for Category {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl Category {
    /// Stable label used in JSON and headings.
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Environment => "Environment Variables",
            Category::Sdp => "QNX SDP 8.0 Installation",
            Category::Compiler => "QNX Compiler (qcc)",
            Category::Utilities => "QNX Build Utilities",
            Category::Rust => "Rust Toolchain & QNX Targets",
            Category::Qemu => "QEMU Installation",
            Category::HostTools => "Host System Tools",
            Category::Resources => "System Resources",
            Category::Network => "Network Connectivity",
        }
    }
}

/// One check result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckResult {
    /// 1-39, fixed by the spec.
    pub id: u32,
    /// Short name shown in the checklist.
    pub name: String,
    /// Group the check belongs to.
    pub category: Category,
    /// How much a failure matters.
    pub severity: Severity,
    /// Outcome.
    pub status: Status,
    /// One-line result.
    pub message: String,
    /// Full explanation, only on FAIL/WARN.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// How to fix it, only on FAIL/WARN.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// How long the check took.
    pub duration_ms: u64,
    /// Detected version, used in the environment block.
    #[serde(skip)]
    pub value: Option<String>,
}

impl CheckResult {
    /// Starts a result with an empty status; use a builder method next.
    pub fn new(id: u32, name: impl Into<String>, category: Category, severity: Severity) -> Self {
        Self {
            id,
            name: name.into(),
            category,
            severity,
            status: Status::Info,
            message: String::new(),
            detail: None,
            fix: None,
            duration_ms: 0,
            value: None,
        }
    }

    /// Marks the check as passed.
    pub fn pass(mut self, message: impl Into<String>) -> Self {
        self.status = Status::Pass;
        self.message = message.into();
        self
    }

    /// Marks the check as failed, with an explanation and a fix.
    pub fn fail(
        mut self,
        message: impl Into<String>,
        detail: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        self.status = Status::Fail;
        self.message = message.into();
        self.detail = non_empty(detail.into());
        self.fix = non_empty(fix.into());
        self
    }

    /// Marks a warning (or "cannot confirm").
    pub fn warn(
        mut self,
        message: impl Into<String>,
        detail: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        self.status = Status::Warn;
        self.message = message.into();
        self.detail = non_empty(detail.into());
        self.fix = non_empty(fix.into());
        self
    }

    /// Marks the check as skipped.
    pub fn skip(mut self, reason: impl Into<String>) -> Self {
        self.status = Status::Skip;
        self.message = format!("Skipped — {}", reason.into());
        self
    }

    /// Marks an informational note.
    pub fn info(mut self, message: impl Into<String>) -> Self {
        self.status = Status::Info;
        self.message = message.into();
        self
    }

    /// Attaches a detected version for the environment block.
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Stamps how long the check took.
    ///
    /// Pure filesystem checks finish in well under a millisecond, so their
    /// `duration_ms` stays 0; command-backed checks report real numbers.
    pub fn took(mut self, start: std::time::Instant) -> Self {
        self.duration_ms = start.elapsed().as_millis() as u64;
        self
    }
}

fn non_empty(text: String) -> Option<String> {
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Overall result of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Verdict {
    /// All required and recommended checks pass.
    Ready,
    /// Required checks pass, but something recommended is missing.
    Partial,
    /// At least one required check fails.
    NotReady,
}

impl Verdict {
    /// Exit code convention from spec 2.14.4.
    pub fn exit_code(self) -> i32 {
        match self {
            Verdict::Ready => 0,
            Verdict::Partial => 1,
            Verdict::NotReady => 2,
        }
    }

    /// Stable label used in JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Ready => "READY",
            Verdict::Partial => "PARTIAL",
            Verdict::NotReady => "NOT_READY",
        }
    }
}

/// Counts by status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    /// Number of checks in the report.
    pub total: usize,
    /// Passed.
    pub passed: usize,
    /// Failed.
    pub failed: usize,
    /// Warned.
    pub warned: usize,
    /// Skipped.
    pub skipped: usize,
}

/// Detected versions, printed as the environment block.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Environment {
    /// Host OS family.
    pub host_os: String,
    /// Host CPU.
    pub host_arch: String,
    /// SDP version, when check 7 read it.
    pub qnx_sdp_version: Option<String>,
    /// qcc version, from check 12.
    pub qcc_version: Option<String>,
    /// rustc version, from check 20.
    pub rust_version: Option<String>,
    /// QEMU x86_64 version, from check 26.
    pub qemu_x86_version: Option<String>,
    /// QEMU aarch64 version, from check 27.
    pub qemu_aarch64_version: Option<String>,
}

/// Everything one doctor run produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorReport {
    /// All 39 checks, in id order.
    pub checks: Vec<CheckResult>,
    /// Detected versions.
    pub environment: Environment,
}

impl DoctorReport {
    /// Builds a report and fixes the skip chain.
    pub fn new(mut checks: Vec<CheckResult>, environment: Environment) -> Self {
        enforce_skips(&mut checks);
        Self {
            checks,
            environment,
        }
    }

    /// Counts by status.
    pub fn summary(&self) -> Summary {
        let mut out = Summary {
            total: self.checks.len(),
            ..Default::default()
        };
        for check in &self.checks {
            match check.status {
                Status::Pass => out.passed += 1,
                Status::Fail => out.failed += 1,
                Status::Warn => out.warned += 1,
                Status::Skip => out.skipped += 1,
                Status::Info => {}
            }
        }
        out
    }

    /// Applies the verdict rules.
    pub fn verdict(&self) -> Verdict {
        let required_broken = self
            .checks
            .iter()
            .any(|c| c.severity == Severity::Required && c.status == Status::Fail);
        if required_broken {
            return Verdict::NotReady;
        }
        let required_unknown = self
            .checks
            .iter()
            .any(|c| c.severity == Severity::Required && c.status == Status::Warn);
        // Spec 2.14: only a RECOMMENDED fail/warn makes the verdict PARTIAL.
        // An OPTIONAL fail or warn never changes the verdict.
        let recommended_broken = self.checks.iter().any(|c| {
            c.severity == Severity::Recommended && matches!(c.status, Status::Fail | Status::Warn)
        });
        if required_unknown || recommended_broken {
            Verdict::Partial
        } else {
            Verdict::Ready
        }
    }

    /// Checks that need a detail block, in checklist order.
    pub fn problems(&self) -> Vec<&CheckResult> {
        self.checks.iter().filter(|c| c.status.is_bad()).collect()
    }

    /// JSON document with the schema from spec 2.13.2.
    pub fn to_json(&self, version: &str, timestamp: &str) -> String {
        let summary = self.summary();
        let value = serde_json::json!({
            "tool": "foundry-doctor",
            "version": version,
            "timestamp": timestamp,
            "verdict": self.verdict().as_str(),
            "summary": {
                "total": summary.total,
                "passed": summary.passed,
                "failed": summary.failed,
                "warned": summary.warned,
                "skipped": summary.skipped,
            },
            "checks": self.checks,
            "environment": self.environment,
        });
        serde_json::to_string_pretty(&value).expect("doctor report serialises")
    }

    /// Terminal checklist, detail section, and verdict banner.
    pub fn render(&self, color: bool, verbose: bool) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "foundry doctor — {} checks\n\n",
            self.checks.len()
        ));

        let mut current: Option<Category> = None;
        for check in &self.checks {
            if current != Some(check.category) {
                if current.is_some() {
                    out.push('\n');
                }
                out.push_str(&format!("{}\n", check.category.as_str()));
                current = Some(check.category);
            }
            let icon = check.status.icon();
            let line = format!("  {icon} {}", check.name);
            let code = line_color(check);
            out.push_str(&paint(&line, code, color));
            out.push_str(&format!("  {}\n", check.message));
            if verbose && check.status == Status::Pass {
                if let Some(detail) = &check.detail {
                    out.push_str(&format!("      {detail}\n"));
                }
            }
        }

        let problems = self.problems();
        if !problems.is_empty() {
            out.push_str("\n──────────────────────────────────────────────────────\n");
            out.push_str("What to fix\n\n");
            for check in problems {
                out.push_str(&paint(
                    &format!(
                        "{} (#{} {})\n",
                        check.name,
                        check.id,
                        check.severity.as_str()
                    ),
                    "\x1b[1m",
                    color,
                ));
                if let Some(detail) = &check.detail {
                    out.push_str(&format!("  {detail}\n"));
                }
                if let Some(fix) = &check.fix {
                    // Spec 2.12.4: fix instructions as a numbered list.
                    out.push_str(&format!("  1. {fix}\n"));
                }
                out.push('\n');
            }
        }

        out.push_str(&self.banner(color));
        out
    }

    /// The three-line verdict banner (spec 2.14).
    pub fn banner(&self, color: bool) -> String {
        let verdict = self.verdict();
        let (icon, title, line2, line3, code) = match verdict {
            Verdict::Ready => (
                "✅",
                "QNX FOUNDRY — ENVIRONMENT READY",
                "All systems go. You can use all foundry",
                "features with this machine.",
                "\x1b[1;32m",
            ),
            Verdict::Partial => (
                "⚠️ ",
                "QNX FOUNDRY — ENVIRONMENT PARTIAL",
                "Core features work. Some features are limited.",
                "See above for what to fix.",
                "\x1b[1;33m",
            ),
            Verdict::NotReady => (
                "❌",
                "QNX FOUNDRY — ENVIRONMENT NOT READY",
                "Critical issues found. Foundry will not work",
                "correctly until these are resolved.",
                "\x1b[1;31m",
            ),
        };

        // Spec box is 52 chars wide: corner + 50 + corner.
        let width = 50;
        let mut out = String::new();
        out.push_str(&paint(&format!("╔{}╗\n", "═".repeat(width)), code, color));
        for text in [
            format!("{icon} {title}"),
            line2.to_string(),
            line3.to_string(),
        ] {
            // Emoji take two columns, so pad by measured width, not chars.
            let padding = (width - 2).saturating_sub(text_width(&text));
            out.push_str(&paint(
                &format!("║ {text}{} ║\n", " ".repeat(padding)),
                code,
                color,
            ));
        }
        out.push_str(&paint(&format!("╚{}╝\n", "═".repeat(width)), code, color));

        out.push_str(&format!(
            "\n{} passed · {} failed · {} warned · {} skipped\n",
            self.summary().passed,
            self.summary().failed,
            self.summary().warned,
            self.summary().skipped
        ));
        if verdict == Verdict::Partial {
            out.push_str("Run `foundry doctor --fix` to see the exact fix commands.\n");
        }
        out
    }
}

/// Rough terminal width: emoji and symbols count as two columns.
fn text_width(text: &str) -> usize {
    text.chars()
        .map(|c| match c {
            '\u{FE0F}' => 0,
            '\u{2705}' | '\u{274C}' | '\u{26A0}' | '\u{23ED}' | '\u{2139}' => 2,
            c if (c as u32) >= 0x1F300 => 2,
            _ => 1,
        })
        .sum()
}

/// Colour for one checklist line (spec 2.12.3).
///
/// Green pass, blue info, grey skip. Red is only a REQUIRED failure.
/// Yellow is a RECOMMENDED failure or any warning.
fn line_color(check: &CheckResult) -> &'static str {
    match check.status {
        Status::Pass => "\x1b[32m",
        Status::Info => "\x1b[34m",
        Status::Skip => "\x1b[90m",
        Status::Warn => "\x1b[33m",
        Status::Fail => {
            if check.severity == Severity::Required {
                "\x1b[31m"
            } else {
                "\x1b[33m"
            }
        }
    }
}

fn paint(text: &str, code: &str, enabled: bool) -> String {
    if enabled {
        format!("{code}{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

/// Ids whose failure makes another check meaningless.
fn dependencies(id: u32) -> &'static [u32] {
    match id {
        3 => &[1],
        4 => &[1, 2],
        5 => &[1, 3],
        7 | 11 | 16..=19 => &[1, 3],
        8..=10 => &[2, 4],
        12 => &[11],
        13 | 14 => &[11, 12],
        15 => &[11],
        21 => &[20],
        22..=25 => &[20, 22],
        _ => &[],
    }
}

/// Turns checks with a failed prerequisite into SKIP, so one root cause
/// does not produce fifteen failures (spec 2.12.2).
fn enforce_skips(checks: &mut [CheckResult]) {
    for index in 0..checks.len() {
        let deps = dependencies(checks[index].id);
        if deps.is_empty() {
            continue;
        }
        let blocker = deps.iter().find_map(|dep| {
            checks
                .iter()
                .find(|c| c.id == *dep && matches!(c.status, Status::Fail | Status::Skip))
                .map(|c| c.name.clone())
        });
        if let Some(blocker) = blocker {
            let check = &mut checks[index];
            check.status = Status::Skip;
            check.detail = None;
            check.fix = None;
            check.message = format!("Skipped — requires {blocker} to pass first");
        }
    }
}

/// Runs all checks on `host`.
///
/// Environment checks run first and in order. The seven middle groups run
/// together. Network checks run last because they can wait on timeouts.
pub async fn diagnose(host: &Host, image: Option<&Path>) -> DoctorReport {
    let mut all = checks::environment(host).await;

    let (mut sdp, mut compiler, mut utilities, mut rust_tool, mut qemu_checks, mut tools, mut res) = tokio::join!(
        checks::sdp(host),
        checks::compiler(host),
        checks::utilities(host),
        checks::rust(host),
        checks::qemu(host, image),
        checks::host_tools(host),
        checks::resources(host),
    );

    all.append(&mut sdp);
    all.append(&mut compiler);
    all.append(&mut utilities);
    all.append(&mut rust_tool);
    all.append(&mut qemu_checks);
    all.append(&mut tools);
    all.append(&mut res);

    let mut network = checks::network(host).await;
    all.append(&mut network);
    all.sort_by_key(|check| check.id);

    let environment = Environment {
        host_os: host.os.as_str().to_string(),
        host_arch: host.arch.clone(),
        qnx_sdp_version: value_of(&all, 7),
        qcc_version: value_of(&all, 12),
        rust_version: value_of(&all, 20),
        qemu_x86_version: value_of(&all, 26),
        qemu_aarch64_version: value_of(&all, 27),
    };

    DoctorReport::new(all, environment)
}

fn value_of(checks: &[CheckResult], id: u32) -> Option<String> {
    checks
        .iter()
        .find(|check| check.id == id)
        .and_then(|check| check.value.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use crate::proc::{CommandSpec, ProcessOutput, Runner};

    fn sample_checks() -> Vec<CheckResult> {
        vec![
            CheckResult::new(
                1,
                "QNX_HOST is set",
                Category::Environment,
                Severity::Required,
            )
            .pass("QNX_HOST=/opt/qnx800/host"),
            CheckResult::new(
                11,
                "qcc binary exists",
                Category::Compiler,
                Severity::Required,
            )
            .fail("qcc not found", "no compiler", "install SDP"),
            CheckResult::new(
                12,
                "qcc --version works",
                Category::Compiler,
                Severity::Required,
            )
            .pass("unreachable in real life"),
            CheckResult::new(
                16,
                "mkifs is available",
                Category::Utilities,
                Severity::Recommended,
            )
            .warn("mkifs not found", "linter only", "install SDP"),
            CheckResult::new(19, "note", Category::Utilities, Severity::Optional)
                .info("target-side only"),
        ]
    }

    #[test]
    fn spec_skip_map_skips_every_listed_dependent() {
        // Spec 2.12.2: check 1 fail skips 3,4,5,7,8,9,10,11-15,16-19;
        // check 2 fail skips 8,9,10,13,14; check 11 fail skips 12,13,14;
        // check 20 fail skips 21,22,23,24,25.
        let failing = [1u32, 2, 11, 20];
        let mut checks: Vec<_> = (1..=39u32)
            .map(|id| {
                let sev = Severity::Recommended;
                let c = CheckResult::new(id, format!("check {id}"), Category::Environment, sev);
                if failing.contains(&id) {
                    c.fail("broken", "d", "f")
                } else {
                    c.pass("ok")
                }
            })
            .collect();
        enforce_skips(&mut checks);
        let status = |id: u32| checks.iter().find(|c| c.id == id).unwrap().status;
        // Checks 1, 2 and 20 have no prerequisites, so they stay FAIL.
        // Check 11 depends on check 1, so it skips (spec: check 1 fail
        // skips 11-15) even though it was marked FAIL in this setup.
        for id in [1u32, 2, 20] {
            assert_eq!(status(id), Status::Fail, "#{id} itself stays FAIL");
        }
        assert_eq!(status(11), Status::Skip, "#11 skips because #1 failed");
        for id in [
            3u32, 4, 5, 7, 8, 9, 10, 12, 13, 14, 15, 16, 17, 18, 19, 21, 22, 23, 24, 25,
        ] {
            assert_eq!(status(id), Status::Skip, "#{id} must SKIP");
        }
        for id in [6u32, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39] {
            assert_eq!(status(id), Status::Pass, "#{id} must stay PASS");
        }
        // Skip text names the blocking check.
        let c12 = checks.iter().find(|c| c.id == 12).unwrap();
        assert!(c12.message.contains("requires check 11"), "{}", c12.message);
    }

    #[test]
    fn line_colors_follow_spec_2_12_3() {
        let cases = [
            (Severity::Required, Status::Pass, "\x1b[32m"),
            (Severity::Required, Status::Fail, "\x1b[31m"),
            (Severity::Recommended, Status::Fail, "\x1b[33m"),
            (Severity::Recommended, Status::Warn, "\x1b[33m"),
            (Severity::Required, Status::Warn, "\x1b[33m"),
            (Severity::Optional, Status::Skip, "\x1b[90m"),
            (Severity::Optional, Status::Info, "\x1b[34m"),
        ];
        for (severity, status, expected) in cases {
            let mut c = CheckResult::new(1, "n", Category::Environment, severity);
            c.status = status;
            assert_eq!(line_color(&c), expected, "{severity:?} {status:?}");
        }
    }

    #[test]
    fn verdict_is_not_ready_when_a_required_check_fails() {
        let report = DoctorReport::new(sample_checks(), Environment::default());
        assert_eq!(report.verdict(), Verdict::NotReady);
        assert_eq!(report.verdict().exit_code(), 2);
    }

    #[test]
    fn failed_prerequisite_skips_dependents() {
        let report = DoctorReport::new(sample_checks(), Environment::default());
        let version = report.checks.iter().find(|c| c.id == 12).unwrap();
        assert_eq!(version.status, Status::Skip);
        assert!(
            version
                .message
                .contains("requires qcc binary exists to pass first"),
            "{}",
            version.message
        );
    }

    #[test]
    fn partial_when_only_recommended_checks_fail() {
        let checks = vec![
            CheckResult::new(1, "required", Category::Environment, Severity::Required).pass("ok"),
            CheckResult::new(
                16,
                "optional tool",
                Category::Utilities,
                Severity::Recommended,
            )
            .warn("missing", "some features", "install"),
        ];
        let report = DoctorReport::new(checks, Environment::default());
        assert_eq!(report.verdict(), Verdict::Partial);
        assert_eq!(report.verdict().exit_code(), 1);
    }

    #[test]
    fn optional_failure_does_not_change_verdict() {
        // Spec 2.14: READY when all REQUIRED and RECOMMENDED checks pass.
        // An OPTIONAL fail or warn must not make the verdict PARTIAL.
        let checks =
            vec![
                CheckResult::new(1, "required", Category::Environment, Severity::Required)
                    .pass("ok"),
                CheckResult::new(16, "optional tool", Category::Utilities, Severity::Optional)
                    .warn("missing", "some features", "install"),
                CheckResult::new(19, "optional note", Category::Utilities, Severity::Optional)
                    .fail("missing", "nice to have", "install"),
            ];
        let report = DoctorReport::new(checks, Environment::default());
        assert_eq!(report.verdict(), Verdict::Ready);
        assert_eq!(report.verdict().exit_code(), 0);
    }

    #[test]
    fn banner_matches_spec_2_14_for_every_verdict() {
        // Each banner line is 52 terminal columns wide (spec box).
        type Case = (
            Vec<CheckResult>,
            Verdict,
            &'static str,
            &'static str,
            &'static str,
            &'static str,
            Option<&'static str>,
        );
        let cases: [Case; 3] = [
            (
                vec![
                    CheckResult::new(1, "r", Category::Environment, Severity::Required).pass("ok"),
                ],
                Verdict::Ready,
                "ENVIRONMENT READY",
                "All systems go. You can use all foundry",
                "features with this machine.",
                "\x1b[1;32m",
                None,
            ),
            (
                vec![
                    CheckResult::new(1, "r", Category::Environment, Severity::Required).pass("ok"),
                    CheckResult::new(16, "rec", Category::Utilities, Severity::Recommended).warn(
                        "missing",
                        "some features",
                        "install",
                    ),
                ],
                Verdict::Partial,
                "ENVIRONMENT PARTIAL",
                "Core features work. Some features are limited.",
                "See above for what to fix.",
                "\x1b[1;33m",
                Some("Run `foundry doctor --fix` to see the exact fix commands."),
            ),
            (
                vec![
                    CheckResult::new(1, "r", Category::Environment, Severity::Required)
                        .fail("broken", "detail", "fix"),
                ],
                Verdict::NotReady,
                "ENVIRONMENT NOT READY",
                "Critical issues found. Foundry will not work",
                "correctly until these are resolved.",
                "\x1b[1;31m",
                None,
            ),
        ];
        for (checks, want_verdict, title, line2, line3, code, fix_line) in cases {
            let report = DoctorReport::new(checks, Environment::default());
            assert_eq!(report.verdict(), want_verdict, "{title}");
            let banner = report.banner(true);
            assert!(banner.contains(title), "{title} missing in:\n{banner}");
            assert!(banner.contains(line2), "{line2} missing in:\n{banner}");
            assert!(banner.contains(line3), "{line3} missing in:\n{banner}");
            assert!(banner.contains(code), "bold color {code:?} missing");
            match fix_line {
                Some(line) => assert!(banner.contains(line), "fix line missing"),
                None => assert!(
                    !banner.contains("exact fix commands"),
                    "fix line only belongs to PARTIAL"
                ),
            }
            // Box shape, without ANSI codes: top, 3 body rows, bottom.
            let plain = report.banner(false);
            let box_lines: Vec<&str> = plain.lines().take(5).collect();
            assert_eq!(box_lines.len(), 5, "{title}");
            for line in &box_lines {
                assert_eq!(text_width(line), 52, "{title}: {line:?}");
            }
            assert!(box_lines[0].starts_with("╔"));
            assert!(box_lines[4].starts_with("╚"));
        }
    }

    #[test]
    fn ready_when_everything_passes() {
        let checks = vec![
            CheckResult::new(1, "required", Category::Environment, Severity::Required).pass("ok"),
            CheckResult::new(19, "note", Category::Utilities, Severity::Optional).info("hello"),
        ];
        let report = DoctorReport::new(checks, Environment::default());
        assert_eq!(report.verdict(), Verdict::Ready);
        assert_eq!(report.verdict().exit_code(), 0);
        assert!(report.problems().is_empty());
    }

    #[test]
    fn json_matches_the_documented_schema() {
        let report = DoctorReport::new(sample_checks(), Environment::default());
        let json = report.to_json("0.1.0", "2026-12-14T10:00:00Z");
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["tool"], "foundry-doctor");
        assert_eq!(value["version"], "0.1.0");
        assert_eq!(value["verdict"], "NOT_READY");
        assert_eq!(value["timestamp"], "2026-12-14T10:00:00Z");
        assert_eq!(value["summary"]["total"], 5);
        assert_eq!(value["summary"]["failed"], 1);
        assert_eq!(value["summary"]["warned"], 1);
        assert_eq!(value["summary"]["skipped"], 1);
        let first = &value["checks"][0];
        for key in [
            "id",
            "name",
            "category",
            "severity",
            "status",
            "message",
            "duration_ms",
        ] {
            assert!(first.get(key).is_some(), "missing {key}");
        }
        assert_eq!(first["severity"], "REQUIRED");
        // Category is the category name, not the enum variant (spec 2.13.2).
        assert_eq!(first["category"], "Environment Variables");
        // Schema spot values for the spec's exact example check.
        let c13 = value["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == 11)
            .unwrap();
        assert_eq!(c13["detail"], "no compiler");
        assert!(value["environment"]["host_os"].is_string());
        for key in [
            "host_os",
            "host_arch",
            "qnx_sdp_version",
            "qcc_version",
            "rust_version",
            "qemu_x86_version",
            "qemu_aarch64_version",
        ] {
            assert!(
                value["environment"].get(key).is_some(),
                "missing env {}",
                key
            );
        }
    }

    #[test]
    fn human_output_shows_details_only_for_problems() {
        let report = DoctorReport::new(sample_checks(), Environment::default());
        let text = report.render(false, false);
        assert!(text.contains("What to fix"));
        // Fix shows as a numbered list (spec 2.12.4), first step is 1.
        assert!(text.contains("  1. install SDP"), "{text}");
        assert!(text.contains("NOT READY"));
        assert!(text.contains("✅"));
        assert!(text.contains("❌"));
    }

    #[test]
    fn clean_report_has_no_detail_section() {
        let checks =
            vec![
                CheckResult::new(1, "required", Category::Environment, Severity::Required)
                    .pass("ok")
                    .with_value("8.0"),
            ];
        let report = DoctorReport::new(checks, Environment::default());
        let text = report.render(false, false);
        assert!(!text.contains("What to fix"));
        assert!(text.contains("ENVIRONMENT READY"));
    }

    #[tokio::test]
    async fn env_checks_1_to_6_pass_on_a_good_machine() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let host_dir = root.join("host").join("x86_64");
        let bin = host_dir.join("usr").join("bin");
        let target_dir = root.join("target");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&target_dir).unwrap();
        let lic_dir = root
            .join("home")
            .join(".qnx")
            .join("license")
            .join("licenses");
        std::fs::create_dir_all(&lic_dir).unwrap();
        std::fs::write(lic_dir.join("qnx.lic"), b"x").unwrap();

        let mut env = BTreeMap::new();
        env.insert("QNX_HOST".into(), host_dir.display().to_string());
        env.insert("QNX_TARGET".into(), target_dir.display().to_string());

        let host = Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home: root.join("home"),
            env,
            path_dirs: vec![bin],
            runner: Arc::new(crate::proc::SystemRunner),
            image: None,
            kvm_device: std::path::PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        };
        let checks = super::checks::environment(&host).await;
        assert_eq!(checks.len(), 6);
        for c in &checks {
            assert_eq!(
                c.status,
                Status::Pass,
                "#{} {}: {}",
                c.id,
                c.name,
                c.message
            );
            assert_eq!(
                c.severity,
                Severity::Required,
                "check #{} must be REQUIRED",
                c.id
            );
            assert_eq!(c.category, Category::Environment);
        }
    }

    #[tokio::test]
    async fn env_checks_fail_fast_when_vars_are_unset() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home: dir.path().to_path_buf(),
            env: BTreeMap::new(),
            path_dirs: Vec::new(),
            runner: Arc::new(crate::proc::SystemRunner),
            image: None,
            kvm_device: std::path::PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        };
        let checks = super::checks::environment(&host).await;
        let by_id = |id: u32| checks.iter().find(|c| c.id == id).unwrap();
        assert_eq!(by_id(1).status, Status::Fail);
        assert!(by_id(1)
            .fix
            .as_deref()
            .unwrap_or("")
            .contains("qnxsdp-env.sh"));
        assert_eq!(by_id(2).status, Status::Fail);
        assert_eq!(
            by_id(3).status,
            Status::Skip,
            "check 3 must skip when QNX_HOST is unset"
        );
        assert_eq!(by_id(4).status, Status::Skip);
        assert_eq!(by_id(5).status, Status::Skip);
        assert_eq!(by_id(6).status, Status::Fail);
    }

    #[tokio::test]
    async fn env_checks_catch_stale_paths_and_missing_path_entry() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope");
        let mut env = BTreeMap::new();
        env.insert("QNX_HOST".into(), missing.display().to_string());
        env.insert("QNX_TARGET".into(), dir.path().display().to_string());
        let host = Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home: dir.path().to_path_buf(),
            env,
            path_dirs: Vec::new(),
            runner: Arc::new(crate::proc::SystemRunner),
            image: None,
            kvm_device: std::path::PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        };
        let checks = super::checks::environment(&host).await;
        let by_id = |id: u32| checks.iter().find(|c| c.id == id).unwrap();
        assert_eq!(by_id(1).status, Status::Pass, "var is set");
        assert_eq!(by_id(3).status, Status::Fail, "stale path must fail");
        assert_eq!(by_id(5).status, Status::Fail, "bin not in PATH must fail");
    }

    #[tokio::test]
    async fn env_checks_accept_qnx_license_var() {
        let dir = tempfile::tempdir().unwrap();
        let lic = dir.path().join("my.lic");
        std::fs::write(&lic, b"x").unwrap();
        let mut env = BTreeMap::new();
        env.insert("QNX_LICENSE".into(), lic.display().to_string());
        let host = Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home: dir.path().to_path_buf(),
            env,
            path_dirs: Vec::new(),
            runner: Arc::new(crate::proc::SystemRunner),
            image: None,
            kvm_device: std::path::PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        };
        let checks = super::checks::environment(&host).await;
        let c6 = checks.iter().find(|c| c.id == 6).unwrap();
        assert_eq!(c6.status, Status::Pass);
    }

    /// Builds a fake SDP tree a good machine would have.
    /// Returns `(root, host, target)` paths.
    fn fake_sdp(
        root: &std::path::Path,
    ) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let host = root.join("linux").join("x86_64");
        let target = root.join("target").join("qnx");
        for header in super::checks::QNX_HEADERS {
            let file = target.join("usr").join("include").join(header);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, b"x").unwrap();
        }
        for arch in ["x86_64", "aarch64le"] {
            for lib in super::checks::QNX_LIBS {
                let file = target.join(arch).join("lib").join(lib);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(&file, b"x").unwrap();
            }
        }
        (root.to_path_buf(), host, target)
    }

    fn host_for_sdp(
        root: &std::path::Path,
        host_dir: &std::path::Path,
        target_dir: &std::path::Path,
    ) -> Host {
        let mut env = BTreeMap::new();
        env.insert("QNX_HOST".into(), host_dir.display().to_string());
        env.insert("QNX_TARGET".into(), target_dir.display().to_string());
        Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home: root.join("home"),
            env,
            path_dirs: Vec::new(),
            runner: Arc::new(crate::proc::SystemRunner),
            image: None,
            kvm_device: std::path::PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        }
    }

    #[tokio::test]
    async fn sdp_checks_7_to_10_pass_on_a_good_machine() {
        let dir = tempfile::tempdir().unwrap();
        let (root, host_dir, target_dir) = fake_sdp(dir.path());
        std::fs::write(
            root.join("version.xml"),
            "<sdp><version>8.0.1</version></sdp>",
        )
        .unwrap();
        std::fs::create_dir_all(&host_dir).unwrap();
        let host = host_for_sdp(&root, &host_dir, &target_dir);
        let checks = super::checks::sdp(&host).await;
        assert_eq!(checks.len(), 4);
        for c in &checks {
            assert_eq!(
                c.status,
                Status::Pass,
                "#{} {}: {}",
                c.id,
                c.name,
                c.message
            );
            assert_eq!(c.category, Category::Sdp);
        }
        assert_eq!(checks[0].severity, Severity::Required);
        assert_eq!(checks[3].severity, Severity::Recommended);
    }

    #[tokio::test]
    async fn sdp_check_7_fails_on_wrong_version() {
        let dir = tempfile::tempdir().unwrap();
        let (root, host_dir, target_dir) = fake_sdp(dir.path());
        std::fs::write(root.join("version.xml"), "<version>7.1.0</version>").unwrap();
        std::fs::create_dir_all(&host_dir).unwrap();
        let host = host_for_sdp(&root, &host_dir, &target_dir);
        let checks = super::checks::sdp(&host).await;
        let c7 = checks.iter().find(|c| c.id == 7).unwrap();
        assert_eq!(c7.status, Status::Fail);
        assert!(c7.message.contains("7.1.0"));
        assert!(c7.fix.as_deref().unwrap_or("").contains("SDP 8.0"));
    }

    #[tokio::test]
    async fn sdp_check_7_ignores_the_xml_declaration_version() {
        let dir = tempfile::tempdir().unwrap();
        let (root, host_dir, target_dir) = fake_sdp(dir.path());
        std::fs::write(
            root.join("version.xml"),
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<sdp><version>8.0.1</version></sdp>",
        )
        .unwrap();
        std::fs::create_dir_all(&host_dir).unwrap();
        let host = host_for_sdp(&root, &host_dir, &target_dir);
        let checks = super::checks::sdp(&host).await;
        let c7 = checks.iter().find(|c| c.id == 7).unwrap();
        assert_eq!(
            c7.status,
            Status::Pass,
            "the XML declaration version 1.0 is not the SDP version: {}",
            c7.message
        );
        assert!(c7.message.contains("8.0.1"), "{}", c7.message);
    }

    #[tokio::test]
    async fn sdp_check_7_fails_when_no_version_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        let (root, host_dir, target_dir) = fake_sdp(dir.path());
        std::fs::create_dir_all(&host_dir).unwrap();
        let host = host_for_sdp(&root, &host_dir, &target_dir);
        let checks = super::checks::sdp(&host).await;
        let c7 = checks.iter().find(|c| c.id == 7).unwrap();
        assert_eq!(
            c7.status,
            Status::Fail,
            "a missing version file must fail a REQUIRED check, not warn"
        );
    }

    #[tokio::test]
    async fn sdp_check_9_uses_lib_subdir_and_skips_on_empty_env() {
        let dir = tempfile::tempdir().unwrap();
        let (root, host_dir, target_dir) = fake_sdp(dir.path());
        std::fs::create_dir_all(&host_dir).unwrap();

        // Libraries at the arch root also count (mirrored installs).
        let host = host_for_sdp(&root, &host_dir, &target_dir);
        let checks = super::checks::sdp(&host).await;
        assert_eq!(
            checks.iter().find(|c| c.id == 9).unwrap().status,
            Status::Pass
        );

        // Remove the lib/ copies: with my root-mirror fallback they still
        // pass, so delete every copy to force the failure.
        for arch in ["x86_64", "aarch64le"] {
            for lib in super::checks::QNX_LIBS {
                let _ = std::fs::remove_file(target_dir.join(arch).join("lib").join(lib));
                let _ = std::fs::remove_file(target_dir.join(arch).join(lib));
            }
        }
        let checks = super::checks::sdp(&host).await;
        let c9 = checks.iter().find(|c| c.id == 9).unwrap();
        assert_eq!(c9.status, Status::Fail);
        assert!(c9.message.contains("x86_64/lib/libc.so"));

        // Libraries only at the arch root also count (mirrored installs).
        for arch in ["x86_64", "aarch64le"] {
            for lib in super::checks::QNX_LIBS {
                let file = target_dir.join(arch).join(lib);
                std::fs::write(&file, b"x").unwrap();
            }
        }
        let checks = super::checks::sdp(&host).await;
        assert_eq!(
            checks.iter().find(|c| c.id == 9).unwrap().status,
            Status::Pass,
            "arch-root copies must pass check 9"
        );

        // Empty environment: every SDP check skips, nothing panics.
        let bare = Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home: dir.path().to_path_buf(),
            env: BTreeMap::new(),
            path_dirs: Vec::new(),
            runner: Arc::new(crate::proc::SystemRunner),
            image: None,
            kvm_device: std::path::PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        };
        let checks = super::checks::sdp(&bare).await;
        for c in &checks {
            assert_eq!(
                c.status,
                Status::Skip,
                "#{} must skip without env vars",
                c.id
            );
        }
    }

    #[tokio::test]
    async fn sdp_check_10_warns_when_one_arch_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let (root, host_dir, target_dir) = fake_sdp(dir.path());
        std::fs::create_dir_all(&host_dir).unwrap();
        std::fs::remove_dir_all(target_dir.join("aarch64le")).unwrap();
        let host = host_for_sdp(&root, &host_dir, &target_dir);
        let checks = super::checks::sdp(&host).await;
        let c10 = checks.iter().find(|c| c.id == 10).unwrap();
        assert_eq!(c10.status, Status::Warn);
        assert!(c10.message.contains("x86_64"));
        assert!(c10.fix.as_deref().unwrap_or("").contains("aarch64le"));
    }

    /// A fake `qcc`/`q++` runner. `--version` answers are scripted;
    /// a compile call writes the `-o` file when `compile_ok` is set.
    struct FakeQccRunner {
        qcc_exit: i32,
        qcc_stdout: String,
        qpp_exit: i32,
        compile_ok: bool,
    }

    #[async_trait::async_trait]
    impl Runner for FakeQccRunner {
        async fn run(&self, spec: &CommandSpec) -> anyhow::Result<ProcessOutput> {
            let program = spec.program.to_string_lossy().to_lowercase();
            let is_qpp = program.contains("q++");
            if spec.args.iter().any(|a| a == "--version") {
                let (exit, stdout) = if is_qpp {
                    (self.qpp_exit, "q++ 8.0.0".to_string())
                } else {
                    (self.qcc_exit, self.qcc_stdout.clone())
                };
                return Ok(ProcessOutput {
                    exit_code: Some(exit),
                    stdout,
                    ..Default::default()
                });
            }
            // Compile call: qcc -V... -o <binary> <source>
            if self.compile_ok {
                if let Some(pos) = spec.args.iter().position(|a| a == "-o") {
                    if let Some(out) = spec.args.get(pos + 1) {
                        std::fs::write(out, b"fake binary")?;
                    }
                }
                Ok(ProcessOutput {
                    exit_code: Some(0),
                    duration_ms: 1,
                    ..Default::default()
                })
            } else {
                Ok(ProcessOutput {
                    exit_code: Some(1),
                    stderr: "boom: licence check failed".into(),
                    ..Default::default()
                })
            }
        }
    }

    fn tool_name(name: &str) -> String {
        if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.to_string()
        }
    }

    fn write_tool(dir: &std::path::Path, name: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let file = dir.join(tool_name(name));
        std::fs::write(&file, b"fake tool").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&file).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&file, perms).unwrap();
        }
    }

    /// Host with `QNX_HOST=<root>/host`, fake qcc/q++ in `usr/bin`,
    /// and the given runner. `path_extra` adds PATH dirs (tests put a
    /// stray q++ there to prove check 15 ignores PATH).
    fn compiler_host(
        root: &std::path::Path,
        with_qcc: bool,
        with_qpp: bool,
        path_extra: Vec<std::path::PathBuf>,
        runner: FakeQccRunner,
    ) -> Host {
        let host_dir = root.join("host");
        let bin = host_dir.join("usr").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        if with_qcc {
            write_tool(&bin, "qcc");
        }
        if with_qpp {
            write_tool(&bin, "q++");
        }
        let mut env = BTreeMap::new();
        env.insert("QNX_HOST".into(), host_dir.display().to_string());
        let mut path_dirs = vec![bin];
        path_dirs.extend(path_extra);
        Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home: root.join("home"),
            env,
            path_dirs,
            runner: Arc::new(runner),
            image: None,
            kvm_device: std::path::PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        }
    }

    fn good_runner() -> FakeQccRunner {
        FakeQccRunner {
            qcc_exit: 0,
            qcc_stdout: "QCC 8.0.0".into(),
            qpp_exit: 0,
            compile_ok: true,
        }
    }

    fn by_id(checks: &[CheckResult], id: u32) -> &CheckResult {
        checks.iter().find(|c| c.id == id).unwrap()
    }

    #[tokio::test]
    async fn compiler_checks_11_to_15_pass_on_a_good_machine() {
        let dir = tempfile::tempdir().unwrap();
        let host = compiler_host(dir.path(), true, true, Vec::new(), good_runner());
        let checks = super::checks::compiler(&host).await;
        assert_eq!(checks.len(), 5);
        for c in &checks {
            assert_eq!(
                c.status,
                Status::Pass,
                "#{} {}: {}",
                c.id,
                c.name,
                c.message
            );
            assert_eq!(c.category, Category::Compiler);
        }
        assert!(by_id(&checks, 12).message.contains("8.0.0"));
        assert_eq!(by_id(&checks, 12).value.as_deref(), Some("8.0.0"));
        assert_eq!(by_id(&checks, 11).severity, Severity::Required);
        assert_eq!(by_id(&checks, 13).severity, Severity::Required);
        assert_eq!(by_id(&checks, 14).severity, Severity::Recommended);
        assert_eq!(by_id(&checks, 15).severity, Severity::Recommended);
    }

    #[tokio::test]
    async fn compiler_check_12_fails_on_bad_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        let mut runner = good_runner();
        runner.qcc_exit = 1;
        let host = compiler_host(dir.path(), true, true, Vec::new(), runner);
        let checks = super::checks::compiler(&host).await;
        assert_eq!(by_id(&checks, 12).status, Status::Fail);
        assert!(
            by_id(&checks, 12).message.contains("exit 1"),
            "{}",
            by_id(&checks, 12).message
        );
        assert_eq!(by_id(&checks, 13).status, Status::Skip);
        assert_eq!(by_id(&checks, 14).status, Status::Skip);
    }

    #[tokio::test]
    async fn compiler_check_12_fails_on_unparseable_version() {
        let dir = tempfile::tempdir().unwrap();
        let mut runner = good_runner();
        runner.qcc_stdout = "no numbers here".into();
        let host = compiler_host(dir.path(), true, true, Vec::new(), runner);
        let checks = super::checks::compiler(&host).await;
        assert_eq!(by_id(&checks, 12).status, Status::Fail);
        assert_eq!(by_id(&checks, 13).status, Status::Skip);
        assert_eq!(by_id(&checks, 14).status, Status::Skip);
    }

    #[tokio::test]
    async fn compiler_check_13_fails_when_qcc_cannot_compile() {
        let dir = tempfile::tempdir().unwrap();
        let mut runner = good_runner();
        runner.compile_ok = false;
        let host = compiler_host(dir.path(), true, true, Vec::new(), runner);
        let checks = super::checks::compiler(&host).await;
        assert_eq!(by_id(&checks, 12).status, Status::Pass);
        assert_eq!(by_id(&checks, 13).status, Status::Fail);
        assert!(by_id(&checks, 13)
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("boom"));
    }

    #[tokio::test]
    async fn compiler_missing_qcc_fails_11_and_skips_12_to_14() {
        let dir = tempfile::tempdir().unwrap();
        let host = compiler_host(dir.path(), false, false, Vec::new(), good_runner());
        let checks = super::checks::compiler(&host).await;
        assert_eq!(by_id(&checks, 11).status, Status::Fail);
        assert!(by_id(&checks, 11).message.contains("$QNX_HOST/usr/bin/qcc"));
        assert_eq!(by_id(&checks, 12).status, Status::Skip);
        assert_eq!(by_id(&checks, 13).status, Status::Skip);
        assert_eq!(by_id(&checks, 14).status, Status::Skip);
        assert_eq!(by_id(&checks, 15).status, Status::Fail);
    }

    #[tokio::test]
    async fn compiler_check_15_needs_qpp_in_qnx_host_and_good_exit() {
        // q++ only on PATH (not in $QNX_HOST/usr/bin) must not pass.
        let dir = tempfile::tempdir().unwrap();
        let stray = dir.path().join("stray-bin");
        write_tool(&stray, "q++");
        let host = compiler_host(dir.path(), true, false, vec![stray], good_runner());
        let checks = super::checks::compiler(&host).await;
        assert_eq!(by_id(&checks, 15).status, Status::Fail);

        // q++ in place but --version exits 1: warn, not pass.
        let dir2 = tempfile::tempdir().unwrap();
        let mut runner = good_runner();
        runner.qpp_exit = 1;
        let host2 = compiler_host(dir2.path(), true, true, Vec::new(), runner);
        let checks2 = super::checks::compiler(&host2).await;
        assert_eq!(by_id(&checks2, 15).status, Status::Warn);
        assert!(by_id(&checks2, 15).message.contains("exit 1"));
    }

    struct FakeMkifsRunner {
        help_exit: i32,
        version_exit: i32,
    }

    #[async_trait::async_trait]
    impl Runner for FakeMkifsRunner {
        async fn run(&self, spec: &CommandSpec) -> anyhow::Result<ProcessOutput> {
            let program = spec.program.to_string_lossy().to_lowercase();
            if program.contains("mkifs") {
                let bad_help = spec.args.iter().any(|a| a == "--help");
                let exit = if bad_help {
                    self.help_exit
                } else {
                    self.version_exit
                };
                return Ok(ProcessOutput {
                    exit_code: Some(exit),
                    stdout: "mkifs 8.0".into(),
                    ..Default::default()
                });
            }
            Ok(ProcessOutput {
                exit_code: Some(0),
                ..Default::default()
            })
        }
    }

    fn utilities_host(root: &std::path::Path, tools: &[&str], runner: FakeMkifsRunner) -> Host {
        let host_dir = root.join("host");
        let bin = host_dir.join("usr").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for tool in tools {
            write_tool(&bin, tool);
        }
        let mut env = BTreeMap::new();
        env.insert("QNX_HOST".into(), host_dir.display().to_string());
        Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home: root.join("home"),
            env,
            path_dirs: vec![bin],
            runner: Arc::new(runner),
            image: None,
            kvm_device: std::path::PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        }
    }

    fn good_mkifs_runner() -> FakeMkifsRunner {
        FakeMkifsRunner {
            help_exit: 0,
            version_exit: 0,
        }
    }

    const ALL_UTILITY_TOOLS: [&str; 6] = [
        "mkifs",
        "ntox86_64-ar",
        "ntox86_64-objdump",
        "ntoaarch64le-ar",
        "ntoaarch64le-objdump",
        "usemsg",
    ];

    #[tokio::test]
    async fn utilities_checks_16_to_19_pass_on_good_machine() {
        let dir = tempfile::tempdir().unwrap();
        let host = utilities_host(dir.path(), &ALL_UTILITY_TOOLS, good_mkifs_runner());
        let checks = super::checks::utilities(&host).await;
        assert_eq!(checks.len(), 4);
        assert_eq!(by_id(&checks, 16).status, Status::Pass);
        assert_eq!(by_id(&checks, 17).status, Status::Pass);
        assert_eq!(by_id(&checks, 18).status, Status::Pass);
        assert_eq!(by_id(&checks, 19).status, Status::Info);
        for c in &checks {
            assert_eq!(c.category, Category::Utilities);
        }
        assert_eq!(by_id(&checks, 16).severity, Severity::Recommended);
        assert_eq!(by_id(&checks, 17).severity, Severity::Recommended);
        assert_eq!(by_id(&checks, 18).severity, Severity::Optional);
        assert!(by_id(&checks, 19).message.contains("target-side"));
        assert!(by_id(&checks, 19).message.contains("pidin"));
    }

    #[tokio::test]
    async fn mkifs_check_16_fails_when_missing_or_no_probe_works() {
        let dir = tempfile::tempdir().unwrap();
        let tools: Vec<&str> = ALL_UTILITY_TOOLS
            .into_iter()
            .filter(|t| *t != "mkifs")
            .collect();
        let host = utilities_host(dir.path(), &tools, good_mkifs_runner());
        let checks = super::checks::utilities(&host).await;
        assert_eq!(by_id(&checks, 16).status, Status::Fail);
        assert!(by_id(&checks, 16).message.contains("mkifs"));
        assert!(by_id(&checks, 16)
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("SDP 8.0"));
        let dir2 = tempfile::tempdir().unwrap();
        let bad = FakeMkifsRunner {
            help_exit: 1,
            version_exit: 1,
        };
        let host2 = utilities_host(dir2.path(), &ALL_UTILITY_TOOLS, bad);
        let checks2 = super::checks::utilities(&host2).await;
        assert_eq!(by_id(&checks2, 16).status, Status::Fail);
        assert!(by_id(&checks2, 16).message.contains("--help"));
    }

    #[tokio::test]
    async fn utilities_checks_17_and_18_fail_and_warn() {
        // Check 17: partial binutils (both objdump tools missing) must
        // FAIL and name the missing tools.
        let dir = tempfile::tempdir().unwrap();
        let tools: Vec<&str> = ALL_UTILITY_TOOLS
            .into_iter()
            .filter(|t| !t.contains("objdump"))
            .collect();
        let host = utilities_host(dir.path(), &tools, good_mkifs_runner());
        let checks = super::checks::utilities(&host).await;
        let c17 = by_id(&checks, 17);
        assert_eq!(c17.status, Status::Fail);
        assert!(c17.message.contains("ntox86_64-objdump"), "{}", c17.message);
        assert!(
            c17.message.contains("ntoaarch64le-objdump"),
            "{}",
            c17.message
        );
        assert!(c17.detail.as_deref().unwrap_or("").contains("archiver"));
        assert!(c17
            .fix
            .as_deref()
            .unwrap_or("")
            .contains("$QNX_HOST/usr/bin"));

        // Check 18: missing usemsg on an otherwise good host is a WARN.
        // Check 19 stays an informational note, never a failure.
        let dir2 = tempfile::tempdir().unwrap();
        let tools2: Vec<&str> = ALL_UTILITY_TOOLS
            .into_iter()
            .filter(|t| *t != "usemsg")
            .collect();
        let host2 = utilities_host(dir2.path(), &tools2, good_mkifs_runner());
        let checks2 = super::checks::utilities(&host2).await;
        assert_eq!(by_id(&checks2, 18).status, Status::Warn);
        assert!(by_id(&checks2, 18).message.contains("usemsg"));
        assert_eq!(by_id(&checks2, 19).status, Status::Info);
    }

    struct FakeRustRunner {
        rustc_exit: i32,
        cargo_exit: i32,
        rustc_stdout: String,
        rustup_exit: i32,
        targets: String,
        components: String,
    }

    #[async_trait::async_trait]
    impl Runner for FakeRustRunner {
        async fn run(&self, spec: &CommandSpec) -> anyhow::Result<ProcessOutput> {
            let program = spec.program.to_string_lossy().to_lowercase();
            let args: Vec<&str> = spec.args.iter().map(|a| a.as_str()).collect();
            let (exit, stdout, stderr) = if program.contains("rustc") {
                (self.rustc_exit, self.rustc_stdout.clone(), String::new())
            } else if program.contains("cargo") {
                (self.cargo_exit, "cargo 1.94.0".to_string(), String::new())
            } else if program.contains("rustup") {
                if args.contains(&"target") {
                    (self.rustup_exit, self.targets.clone(), String::new())
                } else if args.contains(&"component") {
                    (self.rustup_exit, self.components.clone(), String::new())
                } else {
                    (self.rustup_exit, "rustup 1.28".to_string(), String::new())
                }
            } else {
                (0, String::new(), String::new())
            };
            Ok(ProcessOutput {
                exit_code: Some(exit),
                stdout,
                stderr,
                ..Default::default()
            })
        }
    }

    fn rust_host(root: &std::path::Path, tools: &[&str], runner: FakeRustRunner) -> Host {
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for tool in tools {
            write_tool(&bin, tool);
        }
        Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home: root.join("home"),
            env: BTreeMap::new(),
            path_dirs: vec![bin],
            runner: Arc::new(runner),
            image: None,
            kvm_device: std::path::PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        }
    }

    fn good_rust_runner() -> FakeRustRunner {
        FakeRustRunner {
            rustc_exit: 0,
            cargo_exit: 0,
            rustc_stdout: "rustc 1.94.0 (hash 2026-01-01)".into(),
            rustup_exit: 0,
            targets: "x86_64-pc-nto-qnx800\naarch64-unknown-nto-qnx800\n".into(),
            components: "clippy-x86_64\nrustfmt-x86_64\n".into(),
        }
    }

    const ALL_RUST_TOOLS: [&str; 3] = ["rustc", "cargo", "rustup"];

    #[tokio::test]
    async fn rust_checks_20_to_25_pass_on_good_machine() {
        let dir = tempfile::tempdir().unwrap();
        let host = rust_host(dir.path(), &ALL_RUST_TOOLS, good_rust_runner());
        let checks = super::checks::rust(&host).await;
        assert_eq!(checks.len(), 6);
        for id in 20..=25 {
            assert_eq!(
                by_id(&checks, id).status,
                Status::Pass,
                "#{id}: {}",
                by_id(&checks, id).message
            );
            assert_eq!(by_id(&checks, id).category, Category::Rust);
        }
        assert_eq!(by_id(&checks, 20).value.as_deref(), Some("1.94.0"));
        assert_eq!(by_id(&checks, 20).severity, Severity::Required);
        assert_eq!(by_id(&checks, 21).severity, Severity::Required);
        assert_eq!(by_id(&checks, 22).severity, Severity::Recommended);
        assert_eq!(by_id(&checks, 25).severity, Severity::Optional);
    }

    #[tokio::test]
    async fn rust_checks_20_and_21_fail_on_bad_exit_and_old_version() {
        // cargo --version exits 1: check 20 FAILs, names cargo.
        let dir = tempfile::tempdir().unwrap();
        let mut r = good_rust_runner();
        r.cargo_exit = 1;
        let host = rust_host(dir.path(), &ALL_RUST_TOOLS, r);
        let checks = super::checks::rust(&host).await;
        assert_eq!(by_id(&checks, 20).status, Status::Fail);
        assert!(by_id(&checks, 20).message.contains("cargo"));

        // rustc older than the minimum: check 21 FAILs with spec wording.
        let dir2 = tempfile::tempdir().unwrap();
        let mut r2 = good_rust_runner();
        r2.rustc_stdout = "rustc 1.70.0".into();
        let host2 = rust_host(dir2.path(), &ALL_RUST_TOOLS, r2);
        let checks2 = super::checks::rust(&host2).await;
        assert_eq!(by_id(&checks2, 20).status, Status::Pass);
        assert_eq!(by_id(&checks2, 21).status, Status::Fail);
        assert!(by_id(&checks2, 21).message.contains("older than"));
    }

    #[tokio::test]
    async fn rust_check_23_to_25_warn_paths() {
        // Target missing: checks 23/24 WARN with the rustup add fix.
        let dir = tempfile::tempdir().unwrap();
        let mut r = good_rust_runner();
        r.targets = "x86_64-unknown-linux-gnu\n".into();
        let host = rust_host(dir.path(), &ALL_RUST_TOOLS, r);
        let checks = super::checks::rust(&host).await;
        assert_eq!(by_id(&checks, 23).status, Status::Warn);
        assert_eq!(by_id(&checks, 24).status, Status::Warn);
        assert!(by_id(&checks, 23)
            .fix
            .as_deref()
            .unwrap_or("")
            .contains("rustup target add x86_64-pc-nto-qnx800"));

        // Components missing one tool: check 25 WARNs and names it.
        let dir2 = tempfile::tempdir().unwrap();
        let mut r2 = good_rust_runner();
        r2.components = "rustfmt-x86_64\n".into();
        let host2 = rust_host(dir2.path(), &ALL_RUST_TOOLS, r2);
        let checks2 = super::checks::rust(&host2).await;
        assert_eq!(by_id(&checks2, 25).status, Status::Warn);
        assert!(by_id(&checks2, 25).message.contains("clippy"));
    }

    struct FakeQemuRunner {
        x86_exit: i32,
        arm_exit: i32,
        x86_stdout: String,
        arm_stdout: String,
        sysctl_stdout: String,
    }

    #[async_trait::async_trait]
    impl Runner for FakeQemuRunner {
        async fn run(&self, spec: &CommandSpec) -> anyhow::Result<ProcessOutput> {
            let program = spec.program.to_string_lossy().to_lowercase();
            let (exit, stdout) = if program.contains("aarch64") {
                (self.arm_exit, self.arm_stdout.clone())
            } else if program.contains("x86_64") {
                (self.x86_exit, self.x86_stdout.clone())
            } else if program.contains("sysctl") {
                (0, self.sysctl_stdout.clone())
            } else {
                (0, String::new())
            };
            Ok(ProcessOutput {
                exit_code: Some(exit),
                stdout,
                stderr: String::new(),
                ..Default::default()
            })
        }
    }

    fn qemu_host(
        root: &std::path::Path,
        tools: &[&str],
        runner: FakeQemuRunner,
        os: Os,
        kvm_device: std::path::PathBuf,
    ) -> Host {
        let bin = root.join("bin");
        let home = root.join("home");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        for tool in tools {
            write_tool(&bin, tool);
        }
        Host {
            os,
            arch: "x86_64".into(),
            home,
            env: BTreeMap::new(),
            path_dirs: vec![bin],
            runner: Arc::new(runner),
            image: None,
            kvm_device,
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        }
    }

    fn good_qemu_runner() -> FakeQemuRunner {
        FakeQemuRunner {
            x86_exit: 0,
            arm_exit: 0,
            x86_stdout: "QEMU emulator version 8.2.0".into(),
            arm_stdout: "QEMU emulator version 8.2.0".into(),
            sysctl_stdout: "kern.hv_support: 1\n".into(),
        }
    }

    const ALL_QEMU_TOOLS: [&str; 2] = ["qemu-system-x86_64", "qemu-system-aarch64"];

    #[tokio::test]
    async fn qemu_checks_26_to_29_pass_on_good_machine() {
        let dir = tempfile::tempdir().unwrap();
        let kvm = dir.path().join("kvm");
        std::fs::write(&kvm, b"x").unwrap();
        let image = dir.path().join("home").join("qnx.img");
        std::fs::create_dir_all(image.parent().unwrap()).unwrap();
        // 11 MiB: above the 10 MiB minimum.
        std::fs::write(&image, vec![0u8; 11 * 1024 * 1024]).unwrap();
        let host = qemu_host(
            dir.path(),
            &ALL_QEMU_TOOLS,
            good_qemu_runner(),
            Os::Linux,
            kvm.clone(),
        );
        let checks = super::checks::qemu(&host, None).await;
        assert_eq!(checks.len(), 4);
        for id in 26..=29 {
            assert_eq!(
                by_id(&checks, id).status,
                Status::Pass,
                "#{id}: {}",
                by_id(&checks, id).message
            );
            assert_eq!(by_id(&checks, id).category, Category::Qemu);
        }
        assert_eq!(by_id(&checks, 26).value.as_deref(), Some("8.2.0"));
        assert_eq!(by_id(&checks, 27).value.as_deref(), Some("8.2.0"));
        assert!(by_id(&checks, 26).message.contains("8.2.0"));
        assert_eq!(by_id(&checks, 26).severity, Severity::Recommended);
        assert_eq!(by_id(&checks, 28).severity, Severity::Optional);
        assert_eq!(by_id(&checks, 29).severity, Severity::Optional);
    }

    #[tokio::test]
    async fn qemu_checks_26_and_27_fail_on_old_version_missing_and_bad_exit() {
        // Old version: both fail with the spec message.
        let dir = tempfile::tempdir().unwrap();
        let mut old = good_qemu_runner();
        old.x86_stdout = "QEMU emulator version 6.2.0".into();
        old.arm_stdout = "QEMU emulator version 6.2.0".into();
        let host = qemu_host(
            dir.path(),
            &ALL_QEMU_TOOLS,
            old,
            Os::Linux,
            dir.path().join("no-kvm-here"),
        );
        let checks = super::checks::qemu(&host, None).await;
        for id in [26, 27] {
            assert_eq!(by_id(&checks, id).status, Status::Fail, "#{id}");
            assert!(
                by_id(&checks, id).message.contains("6.2.0"),
                "#{id}: {}",
                by_id(&checks, id).message
            );
            assert!(
                by_id(&checks, id).message.contains("requires QEMU 7.0+"),
                "#{id}: {}",
                by_id(&checks, id).message
            );
        }

        // Missing binaries: fail message names the package to install.
        let dir2 = tempfile::tempdir().unwrap();
        let host2 = qemu_host(
            dir2.path(),
            &[],
            good_qemu_runner(),
            Os::Linux,
            dir2.path().join("no-kvm-here"),
        );
        let checks2 = super::checks::qemu(&host2, None).await;
        assert_eq!(by_id(&checks2, 26).status, Status::Fail);
        assert!(by_id(&checks2, 26)
            .message
            .contains("QEMU x86_64 not installed."));
        assert!(by_id(&checks2, 26).message.contains("qemu-system-x86"));
        assert!(by_id(&checks2, 26).message.contains("brew install qemu"));
        assert_eq!(by_id(&checks2, 27).status, Status::Fail);
        assert!(by_id(&checks2, 27)
            .message
            .contains("QEMU aarch64 not installed."));

        // Bad exit code from --version: fail, do not pass on the text.
        let dir3 = tempfile::tempdir().unwrap();
        let mut bad = good_qemu_runner();
        bad.x86_exit = 1;
        let host3 = qemu_host(
            dir3.path(),
            &ALL_QEMU_TOOLS,
            bad,
            Os::Linux,
            dir3.path().join("no-kvm-here"),
        );
        let checks3 = super::checks::qemu(&host3, None).await;
        assert_eq!(by_id(&checks3, 26).status, Status::Fail);
        assert!(by_id(&checks3, 26)
            .message
            .contains("--version did not exit 0"));
        assert_eq!(by_id(&checks3, 27).status, Status::Pass);
    }

    #[tokio::test]
    async fn qemu_check_28_states_and_check_29_small_missing_image() {
        // Linux, no /dev/kvm file: WARN with the slow-boot text.
        let dir = tempfile::tempdir().unwrap();
        let host = qemu_host(
            dir.path(),
            &ALL_QEMU_TOOLS,
            good_qemu_runner(),
            Os::Linux,
            dir.path().join("no-kvm-here"),
        );
        let checks = super::checks::qemu(&host, None).await;
        assert_eq!(by_id(&checks, 28).status, Status::Warn);
        assert!(by_id(&checks, 28)
            .message
            .contains("very slow (5+ minutes)"));

        // Linux, kvm file exists but cannot be opened rw: a directory
        // cannot be opened read+write, so this path is portable.
        let dir2 = tempfile::tempdir().unwrap();
        let locked = dir2.path().join("kvm-locked");
        std::fs::create_dir(&locked).unwrap();
        let host2 = qemu_host(
            dir2.path(),
            &ALL_QEMU_TOOLS,
            good_qemu_runner(),
            Os::Linux,
            locked,
        );
        let checks2 = super::checks::qemu(&host2, None).await;
        assert_eq!(by_id(&checks2, 28).status, Status::Warn);
        assert!(by_id(&checks2, 28)
            .message
            .contains("you don't have permission"));
        assert!(by_id(&checks2, 28)
            .message
            .contains("usermod -aG kvm $USER"));

        // macOS: INFO, never tries /dev/kvm.
        let dir3 = tempfile::tempdir().unwrap();
        let host3 = qemu_host(
            dir3.path(),
            &ALL_QEMU_TOOLS,
            good_qemu_runner(),
            Os::MacOs,
            dir3.path().join("no-kvm-here"),
        );
        let checks3 = super::checks::qemu(&host3, None).await;
        assert_eq!(by_id(&checks3, 28).status, Status::Info);

        // macOS with sysctl present (spec 16.4.3 HVF probe):
        // kern.hv_support = 1 → PASS; = 0 → WARN.
        assert_eq!(
            super::checks::qemu::parse_hv_support("kern.hv_support: 1\n"),
            Some(true)
        );
        assert_eq!(super::checks::qemu::parse_hv_support("kern.hv_support = 0"), Some(false));
        assert_eq!(super::checks::qemu::parse_hv_support("garbage"), None);
        let mut mac_tools: Vec<&str> = ALL_QEMU_TOOLS.to_vec();
        mac_tools.push("sysctl");
        let dir3b = tempfile::tempdir().unwrap();
        let host3b = qemu_host(
            dir3b.path(),
            &mac_tools,
            good_qemu_runner(),
            Os::MacOs,
            dir3b.path().join("no-kvm-here"),
        );
        let checks3b = super::checks::qemu(&host3b, None).await;
        assert_eq!(by_id(&checks3b, 28).status, Status::Pass);
        assert!(by_id(&checks3b, 28).message.contains("HVF"));

        let mut no_hvf = good_qemu_runner();
        no_hvf.sysctl_stdout = "kern.hv_support: 0\n".into();
        let dir3c = tempfile::tempdir().unwrap();
        let host3c = qemu_host(
            dir3c.path(),
            &mac_tools,
            no_hvf,
            Os::MacOs,
            dir3c.path().join("no-kvm-here"),
        );
        let checks3c = super::checks::qemu(&host3c, None).await;
        assert_eq!(by_id(&checks3c, 28).status, Status::Warn);
        assert!(by_id(&checks3c, 28).message.contains("kern.hv_support = 0"));

        // Windows (Other branch here): INFO too.
        let dir4 = tempfile::tempdir().unwrap();
        let host4 = qemu_host(
            dir4.path(),
            &ALL_QEMU_TOOLS,
            good_qemu_runner(),
            Os::Windows,
            dir4.path().join("no-kvm-here"),
        );
        let checks4 = super::checks::qemu(&host4, None).await;
        assert_eq!(by_id(&checks4, 28).status, Status::Info);

        // Small image: WARN. Missing image: INFO with the config hint.
        let dir5 = tempfile::tempdir().unwrap();
        let home5 = dir5.path().join("home");
        std::fs::create_dir_all(&home5).unwrap();
        std::fs::write(home5.join("qnx.img"), b"tiny").unwrap();
        let host5 = qemu_host(
            dir5.path(),
            &ALL_QEMU_TOOLS,
            good_qemu_runner(),
            Os::Linux,
            dir5.path().join("no-kvm-here"),
        );
        let checks5 = super::checks::qemu(&host5, None).await;
        assert_eq!(by_id(&checks5, 29).status, Status::Warn);

        let dir6 = tempfile::tempdir().unwrap();
        let host6 = qemu_host(
            dir6.path(),
            &ALL_QEMU_TOOLS,
            good_qemu_runner(),
            Os::Linux,
            dir6.path().join("no-kvm-here"),
        );
        let checks6 = super::checks::qemu(&host6, None).await;
        assert_eq!(by_id(&checks6, 29).status, Status::Info);
        assert!(by_id(&checks6, 29)
            .message
            .contains("No QNX disk image found."));
        assert!(
            by_id(&checks6, 29)
                .message
                .contains("foundry config set qemu.image_path <path>"),
            "{}",
            by_id(&checks6, 29).message
        );
    }

    struct FakeToolRunner {
        ssh_exit: i32,
        ssh_stdout: String,
        ssh_stderr: String,
        git_exit: i32,
        git_stdout: String,
        cmake_exit: i32,
        cmake_stdout: String,
        python_exit: i32,
        python_stdout: String,
    }

    #[async_trait::async_trait]
    impl Runner for FakeToolRunner {
        async fn run(&self, spec: &CommandSpec) -> anyhow::Result<ProcessOutput> {
            let program = spec.program.to_string_lossy().to_lowercase();
            let (exit, stdout, stderr) = if program.contains("ssh") {
                (
                    self.ssh_exit,
                    self.ssh_stdout.clone(),
                    self.ssh_stderr.clone(),
                )
            } else if program.contains("git") {
                (self.git_exit, self.git_stdout.clone(), String::new())
            } else if program.contains("cmake") {
                (self.cmake_exit, self.cmake_stdout.clone(), String::new())
            } else if program.contains("python3") {
                (self.python_exit, self.python_stdout.clone(), String::new())
            } else {
                (0, String::new(), String::new())
            };
            Ok(ProcessOutput {
                exit_code: Some(exit),
                stdout,
                stderr,
                ..Default::default()
            })
        }
    }

    fn tools_host(root: &std::path::Path, tools: &[&str], runner: FakeToolRunner) -> Host {
        let bin = root.join("bin");
        let home = root.join("home");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        for tool in tools {
            write_tool(&bin, tool);
        }
        Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home,
            env: BTreeMap::new(),
            path_dirs: vec![bin],
            runner: Arc::new(runner),
            image: None,
            kvm_device: std::path::PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        }
    }

    fn good_tool_runner() -> FakeToolRunner {
        FakeToolRunner {
            ssh_exit: 0,
            ssh_stdout: String::new(),
            ssh_stderr: "OpenSSH_for_Windows_9.5".into(),
            git_exit: 0,
            git_stdout: "git version 2.50.1".into(),
            cmake_exit: 0,
            cmake_stdout: "cmake version 3.28.0".into(),
            python_exit: 0,
            python_stdout: "Python 3.12.4".into(),
        }
    }

    const ALL_HOST_TOOLS: [&str; 6] = ["ssh", "scp", "git", "cmake", "make", "python3"];

    #[tokio::test]
    async fn host_tools_30_to_35_pass_on_good_machine() {
        let dir = tempfile::tempdir().unwrap();
        let host = tools_host(dir.path(), &ALL_HOST_TOOLS, good_tool_runner());
        let checks = super::checks::host_tools(&host).await;
        assert_eq!(checks.len(), 6);
        for id in 30..=35u32 {
            let c = by_id(&checks, id);
            assert_eq!(c.status, Status::Pass, "#{id} {}: {}", c.name, c.message);
            assert_eq!(c.category, Category::HostTools);
        }
        // SSH writes its version to stderr; check 30 must accept that.
        assert!(by_id(&checks, 30).message.contains("OpenSSH"));
        assert_eq!(by_id(&checks, 32).value.as_deref(), Some("2.50.1"));
        assert_eq!(by_id(&checks, 32).severity, Severity::Required);
        assert_eq!(by_id(&checks, 33).value.as_deref(), Some("3.28.0"));
        assert_eq!(by_id(&checks, 35).value.as_deref(), Some("3.12.4"));
        assert_eq!(by_id(&checks, 35).severity, Severity::Optional);
    }

    #[tokio::test]
    async fn host_tools_fail_paths_use_spec_messages() {
        let dir = tempfile::tempdir().unwrap();
        // No tools at all.
        let host = tools_host(dir.path(), &[], good_tool_runner());
        let checks = super::checks::host_tools(&host).await;
        assert_eq!(by_id(&checks, 30).status, Status::Fail);
        assert!(by_id(&checks, 30)
            .message
            .contains("SSH client not installed"));
        assert!(by_id(&checks, 30)
            .message
            .contains("sudo apt install openssh-client"));
        assert_eq!(by_id(&checks, 31).status, Status::Fail);
        assert_eq!(by_id(&checks, 32).status, Status::Fail);
        assert!(by_id(&checks, 32)
            .message
            .contains("Git not found or version too old"));
        assert!(by_id(&checks, 32).message.contains("Install git 2.40+"));
        assert_eq!(by_id(&checks, 33).status, Status::Fail);
        assert!(by_id(&checks, 33)
            .message
            .contains("CMake not found or version too old"));
        assert_eq!(by_id(&checks, 34).status, Status::Warn);
        assert_eq!(by_id(&checks, 35).status, Status::Info);

        // Old versions and bad exit codes.
        let dir2 = tempfile::tempdir().unwrap();
        let mut runner = good_tool_runner();
        runner.git_stdout = "git version 2.30.0".into();
        runner.cmake_stdout = "cmake version 3.10.0".into();
        runner.cmake_exit = 1;
        runner.python_stdout = "Python 3.9.0".into();
        let host2 = tools_host(dir2.path(), &ALL_HOST_TOOLS, runner);
        let checks2 = super::checks::host_tools(&host2).await;
        assert_eq!(by_id(&checks2, 32).status, Status::Fail);
        assert!(by_id(&checks2, 32).message.contains("version too old"));
        assert_eq!(by_id(&checks2, 33).status, Status::Fail);
        assert!(by_id(&checks2, 33).message.contains("did not exit 0"));
        assert_eq!(by_id(&checks2, 35).status, Status::Warn);

        // Bad ssh exit and missing scp/make only.
        let dir3 = tempfile::tempdir().unwrap();
        let mut runner3 = good_tool_runner();
        runner3.ssh_exit = 1;
        runner3.git_exit = 1;
        let host3 = tools_host(dir3.path(), &["ssh", "git", "cmake", "python3"], runner3);
        let checks3 = super::checks::host_tools(&host3).await;
        assert_eq!(by_id(&checks3, 30).status, Status::Fail);
        assert!(by_id(&checks3, 30)
            .message
            .contains("ssh -V did not exit 0"));
        assert_eq!(by_id(&checks3, 31).status, Status::Fail);
        assert_eq!(by_id(&checks3, 32).status, Status::Fail);
        assert!(by_id(&checks3, 32).message.contains("did not exit 0"));
        assert_eq!(by_id(&checks3, 34).status, Status::Warn);
    }

    fn resources_host(
        root: &std::path::Path,
        free_disk: Option<u64>,
        total_ram: Option<u64>,
    ) -> Host {
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home,
            env: BTreeMap::new(),
            path_dirs: Vec::new(),
            runner: Arc::new(crate::proc::SystemRunner),
            image: None,
            kvm_device: std::path::PathBuf::from("/dev/kvm"),
            free_disk,
            total_ram,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        }
    }

    #[tokio::test]
    async fn resources_check_36_disk_thresholds_and_spec_text() {
        const GIB: u64 = 1024 * 1024 * 1024;
        let dir = tempfile::tempdir().unwrap();
        // < 2 GB free: FAIL with the spec sentence (2.10.2).
        let host = resources_host(dir.path(), Some(GIB), Some(16 * GIB));
        let checks = super::checks::resources(&host).await;
        let c36 = by_id(&checks, 36);
        assert_eq!(c36.status, Status::Fail);
        assert_eq!(c36.severity, Severity::Recommended);
        assert!(
            c36.message.contains("Only 1.0GB of disk space is free"),
            "{}",
            c36.message
        );
        assert!(
            c36.message.contains("require at least 5GB"),
            "{}",
            c36.message
        );
        assert!(
            c36.message
                .contains("Free up disk space before proceeding."),
            "{}",
            c36.message
        );
        // 2 GB exactly: WARN (spec says 2-5 GB is a warning).
        let host = resources_host(dir.path(), Some(2 * GIB), None);
        let checks = super::checks::resources(&host).await;
        assert_eq!(by_id(&checks, 36).status, Status::Warn);
        // 5 GB exactly: still WARN; only above 5 GB passes.
        let host = resources_host(dir.path(), Some(5 * GIB), None);
        let checks = super::checks::resources(&host).await;
        assert_eq!(by_id(&checks, 36).status, Status::Warn);
        // Above 5 GB: PASS with the measured value recorded.
        let host = resources_host(dir.path(), Some(5 * GIB + 1), None);
        let checks = super::checks::resources(&host).await;
        let c36 = by_id(&checks, 36);
        assert_eq!(c36.status, Status::Pass);
        assert_eq!(c36.value.as_deref(), Some("5.0"));
        // Unknown free space: WARN, never a panic. A missing home path makes
        // `df` fail on the non-Windows branch, so the value stays unknown.
        let mut host = resources_host(dir.path(), None, None);
        host.os = Os::Other;
        host.home = dir.path().join("no-such-dir");
        let checks = super::checks::resources(&host).await;
        assert_eq!(by_id(&checks, 36).status, Status::Warn);
    }

    #[tokio::test]
    async fn resources_check_37_ram_is_info_only_never_fail_or_warn() {
        const GIB: u64 = 1024 * 1024 * 1024;
        let dir = tempfile::tempdir().unwrap();
        let host = resources_host(dir.path(), Some(8 * GIB), Some(16 * GIB));
        let checks = super::checks::resources(&host).await;
        let c37 = by_id(&checks, 37);
        assert_eq!(c37.status, Status::Info);
        assert_eq!(c37.category, Category::Resources);
        assert!(c37.message.contains("System RAM: 16GB"), "{}", c37.message);
        assert!(
            c37.message
                .contains("QEMU will be allocated 2GB (configurable)"),
            "{}",
            c37.message
        );
        assert_eq!(c37.value.as_deref(), Some("16"));
        // Tiny RAM is still only a note (spec 2.10.3: never FAIL or WARNING).
        let host = resources_host(dir.path(), Some(8 * GIB), Some(GIB / 2));
        let checks = super::checks::resources(&host).await;
        assert_eq!(by_id(&checks, 37).status, Status::Info);
        // Unknown RAM on an other OS: still INFO.
        let mut host = resources_host(dir.path(), Some(8 * GIB), None);
        host.os = Os::Other;
        let checks = super::checks::resources(&host).await;
        assert_eq!(by_id(&checks, 37).status, Status::Info);
    }

    #[tokio::test]
    async fn network_checks_38_39_pass_and_unreachable_texts() {
        let dir = tempfile::tempdir().unwrap();
        // Reachable: TCP 443 answers (spec 2.11.2/2.11.3 pass condition).
        let mut host = resources_host(dir.path(), Some(8 * 1024 * 1024 * 1024), None);
        host.network = true;
        host.qnx_license_reachable = Some(true);
        host.github_reachable = Some(true);
        let checks = super::checks::network(&host).await;
        let c38 = by_id(&checks, 38);
        assert_eq!(c38.status, Status::Pass);
        assert_eq!(c38.severity, Severity::Recommended);
        assert_eq!(c38.category, Category::Network);
        assert_eq!(by_id(&checks, 39).status, Status::Pass);
        assert_eq!(by_id(&checks, 39).severity, Severity::Optional);

        // Unreachable: exact spec texts (2.11.2 warning, 2.11.3 info).
        let mut host = resources_host(dir.path(), Some(8 * 1024 * 1024 * 1024), None);
        host.network = true;
        host.qnx_license_reachable = Some(false);
        host.github_reachable = Some(false);
        let checks = super::checks::network(&host).await;
        let c38 = by_id(&checks, 38);
        assert_eq!(c38.status, Status::Warn);
        assert_eq!(
            c38.message,
            "QNX license server is unreachable. This may cause qcc to fail when compiling. Check your network connection or firewall. If you are on a corporate network, verify that outbound connections to the QNX license server are allowed."
        );
        assert!(c38.detail.is_some() && c38.fix.is_some());
        let c39 = by_id(&checks, 39);
        assert_eq!(c39.status, Status::Info);
        assert_eq!(
            c39.message,
            "GitHub is not reachable. The foundry port command requires GitHub access to clone repositories. This may be expected in air-gapped environments."
        );
    }

    #[tokio::test]
    async fn network_checks_skip_when_offline() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = resources_host(dir.path(), Some(8 * 1024 * 1024 * 1024), None);
        host.network = false;
        // Even with reachable probe results set, no probe runs offline.
        host.qnx_license_reachable = Some(true);
        host.github_reachable = Some(true);
        let checks = super::checks::network(&host).await;
        assert_eq!(by_id(&checks, 38).status, Status::Skip);
        assert_eq!(by_id(&checks, 39).status, Status::Skip);
    }

    #[tokio::test]
    async fn empty_environment_is_not_ready_and_never_panics() {
        let dir = tempfile::tempdir().unwrap();
        let host = Host {
            os: Os::current(),
            arch: "x86_64".into(),
            home: dir.path().to_path_buf(),
            env: BTreeMap::new(),
            path_dirs: Vec::new(),
            runner: Arc::new(crate::proc::SystemRunner),
            image: None,
            kvm_device: std::path::PathBuf::from("/dev/kvm"),
            free_disk: None,
            total_ram: None,
            qnx_license_reachable: None,
            github_reachable: None,
            network: false,
        };
        let report = diagnose(&host, None).await;
        assert_eq!(report.verdict(), Verdict::NotReady);
        let host_check = report.checks.iter().find(|c| c.id == 1).unwrap();
        assert_eq!(host_check.status, Status::Fail);
        let qcc = report.checks.iter().find(|c| c.id == 11).unwrap();
        assert_eq!(qcc.status, Status::Skip, "qcc should skip without QNX_HOST");
        // Network checks are skipped in offline mode.
        assert!(report
            .checks
            .iter()
            .filter(|c| c.id >= 38)
            .all(|c| c.status == Status::Skip));
        assert_eq!(report.checks.len(), 39);
    }
}
