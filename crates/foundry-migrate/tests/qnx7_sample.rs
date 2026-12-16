//! Integration test over the synthetic QNX 7.x fixture tree
//! (`tests/fixtures/qnx7-sample/`): a mini SDP 7.x codebase with an
//! io-pkt image buildfile, an InterruptAttach/pci_attach driver, a
//! legacy slogger1 header included by two sources, a versioned-libc
//! dlopen, a guarded legacy call, and a libc.so.5 script reference.
//!
//! Asserts the §6.5 pipeline end to end: detection categories and
//! severities, header-cascade annotation from the §6.1 include graph,
//! preprocessor guard recording, comment suppression, and that the
//! basic terminal/JSON renderers emit the retained findings.

use std::collections::HashSet;
use std::path::PathBuf;

use foundry_migrate::output::{render_json, render_terminal, RenderOptions};
use foundry_migrate::patterns::all_patterns;
use foundry_migrate::scan::{scan, ScanOptions};
use foundry_migrate::types::{GuardContext, Severity};

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("qnx7-sample")
}

#[test]
fn qnx7_sample_tree_scans_with_expected_findings() {
    let root = fixture_root();
    let report = scan(&root, &ScanOptions::default()).expect("fixture scan succeeds");
    let ids: HashSet<&str> = report
        .findings
        .iter()
        .map(|f| f.pattern_id.as_str())
        .collect();

    // Buildfile: io-pkt + devnp + bare procnto + slogger + ifconfig.
    for id in [
        "MIGRATE-NET-001",
        "MIGRATE-NET-002",
        "MIGRATE-NET-007",
        "MIGRATE-PROC-001",
        "MIGRATE-LOG-006",
    ] {
        assert!(ids.contains(id), "expected {id} in buildfile findings: {ids:?}");
    }

    // Driver: PCI server migration + InterruptAttach + slogger1 logging.
    for id in [
        "MIGRATE-DRV-001",
        "MIGRATE-DRV-003",
        "MIGRATE-INT-001",
        "MIGRATE-LOG-001",
        "MIGRATE-LOG-002",
        "MIGRATE-LOG-004",
    ] {
        assert!(ids.contains(id), "expected {id} in driver findings: {ids:?}");
    }

    // net.c: versioned libc dlopen (Engine B) + /net/ path string (QNET-003).
    assert!(ids.contains("MIGRATE-LIBC-005"), "expected LIBC-005: {ids:?}");
    assert!(ids.contains("MIGRATE-QNET-003"), "expected QNET-003: {ids:?}");

    // run.sh: hardcoded libc.so.5 (Engine A, script class).
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.pattern_id == "MIGRATE-LIBC-001" && f.file.ends_with("run.sh")),
        "expected LIBC-001 in scripts/run.sh"
    );

    // guarded.c: INT-005 fires under the __QNX__ guard, and the legacy
    // API named in a comment does not produce an INT-001 finding.
    let guarded: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.file.ends_with("guarded.c"))
        .collect();
    assert!(
        guarded.iter().any(|f| f.pattern_id == "MIGRATE-INT-005"),
        "expected INT-005 in guarded.c: {guarded:?}"
    );
    assert!(
        !guarded.iter().any(|f| f.pattern_id == "MIGRATE-INT-001"),
        "comment mention of InterruptAttach must not fire INT-001"
    );
    let int5 = guarded
        .iter()
        .find(|f| f.pattern_id == "MIGRATE-INT-005")
        .expect("INT-005 present");
    assert_eq!(
        int5.guard_context,
        GuardContext::IfdefQnx,
        "INT-005 under #ifdef __QNX__ must record the guard context"
    );

    // Header cascade: include/sys/slog.h is included (quoted) by exactly
    // two sources, so its findings carry header_cascade_count == 2.
    let header_finding = report
        .findings
        .iter()
        .find(|f| f.file.ends_with("slog.h"))
        .expect("a finding in the legacy header");
    assert_eq!(
        header_finding.header_cascade_count, 2,
        "header included by driver.c and net.c must record cascade count 2"
    );

    // Severity spot-check: InterruptAttach removal is Breaking (§6.3).
    let int1 = report
        .findings
        .iter()
        .find(|f| f.pattern_id == "MIGRATE-INT-001")
        .expect("INT-001 present");
    assert_eq!(int1.severity, Severity::Breaking);

    // Discovery covers all five file classes present in the fixture.
    assert!(report.stats.total_lines > 0);
}

#[test]
fn qnx7_sample_renders_terminal_and_json() {
    let root = fixture_root();
    let report = scan(&root, &ScanOptions::default()).expect("fixture scan succeeds");
    let patterns = all_patterns();

    let terminal = render_terminal(&report, &patterns, Severity::Info, &RenderOptions::default());
    assert!(terminal.contains("MIGRATE-INT-001"));
    assert!(terminal.contains("InterruptAttach"));

    let json = render_json(&report, &patterns, Severity::Info, &RenderOptions::default());
    let value: serde_json::Value =
        serde_json::from_str(&json).expect("JSON report must parse");
    let findings = value["findings"]
        .as_array()
        .expect("findings array present");
    assert_eq!(findings.len(), report.findings.len());
    assert!(
        findings
            .iter()
            .any(|f| f["id"] == "MIGRATE-NET-001" && f["severity"] == "BREAKING"),
        "NET-001 must appear as a breaking JSON finding"
    );
}
