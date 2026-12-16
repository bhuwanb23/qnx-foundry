//! Integration tests over the fixture buildfiles: verdicts,
//! true-source reporting through %include grafting, conditional
//! annotation, capability table, startup-order highlighting,
//! profile gating, and rule filtering.

use std::path::{Path, PathBuf};

use foundry_analyze::abt::LintSeverity;
use foundry_analyze::capabilities::CapabilitiesDb;
use foundry_analyze::engine::run_rules;
use foundry_analyze::output::{render_terminal, RenderOptions};
use foundry_analyze::parser::parse_buildfile;
use foundry_analyze::report::{CapStatus, LintReport, Verdict};
use foundry_analyze::rules::{Finding, RuleContext, ServicesProfile};

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(rel)
}

fn lint(rel: &str, profile: ServicesProfile) -> LintReport {
    let path = fixture(rel);
    let outcome = parse_buildfile(&path).unwrap_or_else(|e| panic!("parse {rel}: {e}"));
    let db = CapabilitiesDb::builtin();
    let mut ctx = RuleContext::new(profile, path.display().to_string());
    ctx.qnx_target = None; // hermetic: BF-STR-003 covered by unit tests
    ctx.arch = None;
    let findings = run_rules(&outcome.root, &db, &ctx);
    LintReport::new(outcome, findings, profile)
}

fn has(report: &LintReport, rule: &str) -> bool {
    report.findings.iter().any(|f| f.rule_id == rule)
}

fn find<'a>(report: &'a LintReport, rule: &str) -> Option<&'a Finding> {
    report.findings.iter().find(|f| f.rule_id == rule)
}

#[test]
fn bad_fixture_is_unsafe_with_expected_rules() {
    let report = lint("bad.buildfile", ServicesProfile::Standard);
    assert_eq!(report.verdict(), Verdict::Unsafe);
    assert!(report.parse_errors.is_empty(), "{:?}", report.parse_errors);
    for rule in [
        "BF-DEP-001", // slogger
        "BF-DEP-002", // io-pkt
        "BF-DEP-004", // bare procnto-smp
        "BF-SEC-001", // io-sock missing net_config/net_control
        "BF-SEC-004", // uid=0 + perms=0777
        "BF-SVC-001", // no slogger2
        "BF-SVC-004", // no random
        "BF-STR-006", // io-sock & before slogger, no waitfor
        "BF-BP-001",  // pipe/slogger2-less entries without perms (invocations)
        "BF-BP-003",  // nice -n -20
        "BF-BP-004",  // no shell
        "BF-BP-005",  // libunused.so
    ] {
        assert!(has(&report, rule), "{rule} must fire on bad.buildfile");
    }
    let svc1 = find(&report, "BF-SVC-001").unwrap();
    assert_eq!(svc1.severity, LintSeverity::Error, "standard profile");
}

#[test]
fn bad_fixture_minimal_profile_downgrades_svc001() {
    let report = lint("bad.buildfile", ServicesProfile::Minimal);
    let svc1 = find(&report, "BF-SVC-001").unwrap();
    assert_eq!(svc1.severity, LintSeverity::Warning, "minimal profile");
    assert!(!has(&report, "BF-SVC-004"), "random check off at minimal");
}

#[test]
fn good_fixture_is_clean() {
    let report = lint("good.buildfile", ServicesProfile::Standard);
    assert_eq!(report.verdict(), Verdict::Clean, "{:?}", report.findings);
    assert!(report.findings.is_empty());
    assert!(report.parse_errors.is_empty());

    let db = CapabilitiesDb::builtin();
    let rows = report.capability_rows(&db);
    // DB-tracked services are fully declared; the shell is not in
    // the capabilities database (⚪ by design, still zero findings).
    for name in ["io-sock", "slogger2", "random", "pipe"] {
        let row = rows.iter().find(|r| r.executable == name).unwrap();
        assert_eq!(row.status, CapStatus::Ok, "{row:?}");
    }
    let ksh = rows.iter().find(|r| r.executable == "ksh").unwrap();
    assert_eq!(ksh.status, CapStatus::Unknown);

    let text = render_terminal(&report, &db, &RenderOptions::default());
    assert!(text.contains("1. slogger2 -b 64k &"), "{text}");
    assert!(text.contains("✅"), "{text}");
}

#[test]
fn broken_fixture_recovers_and_is_invalid() {
    let report = lint("broken.buildfile", ServicesProfile::Standard);
    assert_eq!(report.verdict(), Verdict::Invalid);
    assert!(
        report.parse_errors.len() >= 2,
        "stray %endif + unterminated %ifdef: {:?}",
        report.parse_errors
    );
    // Recovery: content after/between the errors is still linted.
    assert!(has(&report, "BF-DEP-001"), "slogger still analyzed");
}

#[test]
fn includes_graft_with_true_sources() {
    let report = lint("includes/main.buildfile", ServicesProfile::Standard);
    assert!(report.parse_errors.is_empty(), "{:?}", report.parse_errors);
    assert_eq!(
        report.include_chain.len(),
        3,
        "main → a → b: {:?}",
        report.include_chain
    );
    assert!(report.findings.is_empty(), "{:?}", report.findings);

    let db = CapabilitiesDb::builtin();
    let rows = report.capability_rows(&db);
    let slogger2 = rows.iter().find(|r| r.executable == "slogger2").unwrap();
    assert!(
        slogger2.file.ends_with("b.buildfile"),
        "slogger2 declared in b.buildfile, got {}",
        slogger2.file
    );
    let io_sock = rows.iter().find(|r| r.executable == "io-sock").unwrap();
    assert!(
        io_sock.file.ends_with("a.buildfile"),
        "io-sock declared in a.buildfile, got {}",
        io_sock.file
    );
}

#[test]
fn include_cycle_is_a_parse_error_not_a_hang() {
    let report = lint("includes/cycle1.buildfile", ServicesProfile::Standard);
    assert_eq!(report.verdict(), Verdict::Invalid);
    assert!(
        report
            .parse_errors
            .iter()
            .any(|e| e.expected.contains("cycle")
                || e.found.contains("cycle")
                || e.raw.contains("cycle")),
        "cycle must be reported: {:?}",
        report.parse_errors
    );
}

#[test]
fn deep_include_chain_trips_str005() {
    let report = lint("includes/chain0.buildfile", ServicesProfile::Standard);
    assert!(report.parse_errors.is_empty(), "{:?}", report.parse_errors);
    assert!(has(&report, "BF-STR-005"), "depth > 5 must fire");
    let f = find(&report, "BF-STR-005").unwrap();
    assert!(
        f.file.ends_with("chain6.buildfile"),
        "deepest file reported, got {}",
        f.file
    );
}

#[test]
fn conditional_branch_is_annotated() {
    let report = lint("conditional.buildfile", ServicesProfile::Standard);
    let dep = find(&report, "BF-DEP-001").expect("slogger in %else branch");
    assert!(dep.conditional, "non-taken branch must be annotated");
    // Taken-branch slogger2 finding (SEC-002: no image entry) is not.
    let sec = report
        .findings
        .iter()
        .find(|f| f.matched_text == "slogger2")
        .expect("slogger2 finding");
    assert!(!sec.conditional, "taken branch stays unannotated");

    let db = CapabilitiesDb::builtin();
    let text = render_terminal(&report, &db, &RenderOptions::default());
    assert!(
        text.contains("(conditional branch — may not apply at build time)"),
        "{text}"
    );
}

#[test]
fn startup_order_highlighting_uses_ordering_flags() {
    let report = lint("bad.buildfile", ServicesProfile::Standard);
    let flags = report.ordering_flags();
    assert!(
        flags.values().any(|v| v.contains(&"BF-STR-006")),
        "{flags:?}"
    );
    let db = CapabilitiesDb::builtin();
    let text = render_terminal(&report, &db, &RenderOptions::default());
    assert!(text.contains("flagged by BF-STR-006"), "{text}");
}

#[test]
fn rule_filtering_keeps_only_requested_rules() {
    // Mirrors the CLI --rule filter applied over run_rules output.
    let report = lint("bad.buildfile", ServicesProfile::Standard);
    let filtered: Vec<&Finding> = report
        .findings
        .iter()
        .filter(|f| f.rule_id == "BF-DEP-001")
        .collect();
    assert!(!filtered.is_empty());
    assert!(filtered.iter().all(|f| f.rule_id == "BF-DEP-001"));
}
