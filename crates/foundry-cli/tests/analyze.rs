//! §12.6 binary-level integration tests for `foundry analyze`
//! (IT-ANALYZE-BF-001..003, IT-ANALYZE-LOG-001..003) against the
//! Part 1 fixture library: buildfiles A (Phase 11 demo, CLEAN),
//! B (WARNINGS), C (UNSAFE) and logs A/B/C. Analyze is read-only,
//! so fixtures run in place — copying a buildfile alone would
//! break its relative-path existence checks (§7.1 BF-STR-002).
//!
//! Deviations from spec wording, forced by the shipped CLI:
//! `analyze buildfile --ci` exits 0 = no ERROR findings, 1 = ERROR
//! findings present, 2 = parser failure (so BF-003's UNSAFE fixture
//! exits 1, not the spec's 2); fixture C trips BF-SEC-002 (the
//! blanket `capabilities=ALL`), not BF-SEC-001.

mod common;

use std::path::Path;

use common::{fixture_path, FoundryEnv};

/// Run `analyze <sub> <path> --ci`, return (exit code, parsed JSON).
///
/// `QNX_HOST`/`QNX_TARGET` are removed for these runs: the harness
/// points them at an empty temp dir, which makes BF-STR-003 warn on
/// every buildfile binary (target filesystem "checked", nothing
/// found) and turns the CLEAN demo buildfile into WARNINGS. The
/// spec verdicts (BF-001..003) are the SDP-less CI condition —
/// QNX_TARGET unset, STR-003 inapplicable (its SDP-present path is
/// covered by foundry-analyze unit tests).
fn analyze_ci(env: &FoundryEnv, sub: &str, path: &Path) -> (i32, serde_json::Value) {
    let output = env
        .command()
        .env_remove("QNX_TARGET")
        .env_remove("QNX_HOST")
        .arg("analyze")
        .arg(sub)
        .arg(path)
        .arg("--ci")
        .output()
        .expect("run analyze");
    let code = output.status.code().expect("exit code");
    let text = String::from_utf8(output.stdout).expect("analyze stdout is UTF-8");
    let value: serde_json::Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("analyze JSON parses: {e}: {text}"));
    (code, value)
}

fn finding_ids(report: &serde_json::Value) -> Vec<(&str, &str)> {
    report["findings"]
        .as_array()
        .expect("findings array")
        .iter()
        .map(|f| {
            (
                f["rule_id"].as_str().expect("rule_id"),
                f["severity"].as_str().expect("severity"),
            )
        })
        .collect()
}

/// IT-ANALYZE-BF-001: Buildfile A (Phase 11 demo) is CLEAN.
#[test]
fn analyze_buildfile_a_clean() {
    let env = FoundryEnv::new();
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo/foundry-demo.buildfile");
    let (code, report) = analyze_ci(&env, "buildfile", &demo);
    assert_eq!(code, 0, "--ci: no ERROR findings in the demo buildfile");
    assert_eq!(report["verdict"], "CLEAN");
    assert_eq!(
        report["findings"].as_array().unwrap().len(),
        0,
        "CLEAN buildfile has zero findings: {}",
        report["findings"]
    );
}

/// IT-ANALYZE-BF-002: Buildfile B is WARNINGS with exactly the 4
/// planted findings; the SEC-005 typo carries a did-you-mean.
#[test]
fn analyze_buildfile_b_warnings() {
    let env = FoundryEnv::new();
    let (code, report) = analyze_ci(
        &env,
        "buildfile",
        &fixture_path("buildfiles/B-warnings.buildfile"),
    );
    assert_eq!(code, 0, "--ci: warnings only, no ERROR findings");
    assert_eq!(report["verdict"], "WARNINGS");

    let findings = finding_ids(&report);
    assert_eq!(findings.len(), 4, "exactly 4 planted findings: {findings:?}");
    for (id, severity) in &findings {
        assert_eq!(*severity, "WARNING", "{id} must be WARNING-severity");
    }
    let mut ids: Vec<&str> = findings.iter().map(|(id, _)| *id).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        vec!["BF-DEP-010", "BF-SEC-005", "BF-STR-006", "BF-SVC-002"]
    );

    let sec = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["rule_id"] == "BF-SEC-005")
        .expect("SEC-005 finding present");
    let suggestion = sec["suggestion"].as_str().expect("SEC-005 suggestion");
    assert!(
        suggestion.contains("slog2_write"),
        "did-you-mean must name slog2_write: {suggestion}"
    );
}

/// IT-ANALYZE-BF-003: Buildfile C is UNSAFE; the blanket
/// `capabilities=ALL` trips SEC-002 and the capability summary
/// lists the offending binary.
#[test]
fn analyze_buildfile_c_unsafe() {
    let env = FoundryEnv::new();
    let (code, report) = analyze_ci(
        &env,
        "buildfile",
        &fixture_path("buildfiles/C-unsafe.buildfile"),
    );
    // Actual --ci semantics: 1 = ERROR findings present (2 = parse
    // failure). Spec §12.6.1 expected exit 2 here; deviation pinned.
    assert_eq!(code, 1, "--ci: ERROR findings present");
    assert_eq!(report["verdict"], "UNSAFE");

    let findings = finding_ids(&report);
    assert!(
        findings.contains(&("BF-DEP-004", "ERROR")),
        "DEP-004 ERROR planted: {findings:?}"
    );
    assert!(
        findings.contains(&("BF-SEC-002", "ERROR")),
        "SEC-002 (capabilities=ALL) ERROR planted: {findings:?}"
    );

    let caps = report["capabilities"].as_array().expect("capabilities array");
    assert!(
        caps.iter().any(|c| c["executable"] == "sshd"),
        "capability summary must list sshd: {caps:?}"
    );
}

/// IT-ANALYZE-LOG-001: Log A is HEALTHY with high confidence.
#[test]
fn analyze_log_a_healthy() {
    let env = FoundryEnv::new();
    let (code, report) = analyze_ci(&env, "logs", &fixture_path("logs/A-healthy.log"));
    assert_eq!(code, 0, "--ci: HEALTHY exits 0");
    assert_eq!(report["verdict"]["level"], "HEALTHY");
    assert_eq!(report["verdict"]["confidence"], "HIGH CONFIDENCE");
    assert_eq!(report["summary"]["entries"], 500);
    assert_eq!(report["summary"]["parse_warnings"], 0);
}

/// IT-ANALYZE-LOG-002: Log B is DEGRADED; the error burst fires
/// with the planted dominant pattern, `app` dominates errors, the
/// 20-bucket timeline is populated, and the trend rises.
#[test]
fn analyze_log_b_degraded_burst() {
    let env = FoundryEnv::new();
    let (code, report) = analyze_ci(&env, "logs", &fixture_path("logs/B-degraded.log"));
    assert_eq!(code, 1, "--ci: DEGRADED exits 1");
    assert_eq!(report["verdict"]["level"], "DEGRADED");
    assert_eq!(report["verdict"]["confidence"], "HIGH CONFIDENCE");
    assert_eq!(report["summary"]["entries"], 2000);

    let bursts = report["bursts"].as_array().expect("bursts array");
    assert!(!bursts.is_empty(), "burst detection must fire");
    assert!(
        bursts.iter().any(|b| {
            b["dominant_pattern"] == "request handler failed upstream timeout"
                && b["dominant_count"] == 400
        }),
        "planted 400-message burst is dominant: {bursts:?}"
    );

    let buckets = report["timeline"]["buckets"].as_array().expect("buckets");
    assert_eq!(buckets.len(), 20, "20-bucket timeline");
    assert!(
        buckets.iter().all(|b| b["total"].as_u64().unwrap_or(0) > 0),
        "every timeline bucket is non-empty"
    );

    assert_eq!(report["trend"]["direction"], "INCREASING");
    assert!(
        report["trend"]["slope"].as_f64().unwrap() > 0.0,
        "trend slope upward: {}",
        report["trend"]
    );

    let per_component = &report["per_component_histogram"];
    assert_eq!(per_component["app"]["ERROR"], 410);
    for (name, hist) in per_component.as_object().unwrap() {
        if name != "app" {
            assert!(
                hist["ERROR"].as_u64().unwrap() < 410,
                "app must dominate errors; {name} has {}",
                hist["ERROR"]
            );
        }
    }
}

/// IT-ANALYZE-LOG-003: Log C is CRITICAL; `procnto` is the dominant
/// critical source.
#[test]
fn analyze_log_c_critical() {
    let env = FoundryEnv::new();
    let (code, report) = analyze_ci(&env, "logs", &fixture_path("logs/C-critical.log"));
    assert_eq!(code, 2, "--ci: CRITICAL exits 2");
    assert_eq!(report["verdict"]["level"], "CRITICAL");
    assert_eq!(report["verdict"]["confidence"], "HIGH CONFIDENCE");
    assert_eq!(report["summary"]["entries"], 500);

    let per_component = &report["per_component_histogram"];
    assert_eq!(per_component["procnto"]["CRITICAL"], 50);
    for (name, hist) in per_component.as_object().unwrap() {
        if name != "procnto" {
            assert_eq!(
                hist["CRITICAL"], 0,
                "{name} must have no CRITICAL messages"
            );
        }
    }
}
