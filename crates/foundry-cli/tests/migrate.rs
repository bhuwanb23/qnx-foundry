//! §12.5 binary-level integration tests for `foundry migrate`
//! (IT-MIGRATE-001..005), driving the real binary through the §12.0
//! harness against the committed fixture library (§12.1, Category 6).
//!
//! Deviations from the spec text, pinned here against the actual CLI:
//! IT-MIGRATE-003 — spec §12.5.3 assumed `--ci` codes MAJOR→3; the
//! implemented semantics (§6.8) are BREAKING→2, warnings-only→1,
//! CLEAN→0, scanner error→3. IT-MIGRATE-001 — the scan JSON keys are
//! `findings[].id` (not `pattern_id`), and NET-006 surfaces only in
//! `co_located_patterns` because §6.5 dedup collapses it under NET-001
//! on the same line.

mod common;

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use common::FoundryEnv;

/// Run `migrate <dir> --format json` and parse stdout as JSON.
fn scan_json(env: &FoundryEnv, dir: &Path) -> serde_json::Value {
    let output = env
        .command()
        .arg("migrate")
        .arg(dir)
        .args(["--format", "json"])
        .assert()
        .success()
        .get_output()
        .clone();
    let text = String::from_utf8(output.stdout).expect("scan stdout is UTF-8");
    serde_json::from_str(&text).expect("scan stdout is valid JSON")
}

/// Distinct pattern IDs in a scan report: finding IDs plus every
/// deduped loser recorded in `co_located_patterns`.
fn report_pattern_ids(report: &serde_json::Value) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for finding in report["findings"].as_array().expect("findings array") {
        ids.insert(
            finding["id"].as_str().expect("finding id").to_string(),
        );
        for co in finding["co_located_patterns"]
            .as_array()
            .expect("co_located_patterns array")
        {
            ids.insert(co.as_str().expect("co-located id").to_string());
        }
    }
    ids
}

/// IT-MIGRATE-001: all 59 pattern IDs fire against `qnx7-fixture`
/// (union of finding ids and `co_located_patterns`).
#[test]
fn migrate_all_59_patterns_fire() {
    let env = FoundryEnv::new();
    let proj = env.copy_fixture("qnx7-fixture", "proj");
    let report = scan_json(&env, &proj);

    let expected: BTreeSet<String> = foundry_migrate::patterns::all_patterns()
        .iter()
        .map(|p| p.id.to_string())
        .collect();
    assert_eq!(expected.len(), 59, "pattern catalogue must hold 59 patterns");

    let observed = report_pattern_ids(&report);
    let missing: Vec<&String> = expected.difference(&observed).collect();
    assert!(
        missing.is_empty(),
        "qnx7-fixture does not exercise pattern(s): {missing:?}"
    );
    assert_eq!(
        report["effort_band"].as_str(),
        Some("MAJOR"),
        "full 59-pattern fixture must land in the MAJOR band"
    );
}

/// IT-MIGRATE-002: effort score/band per calibration fixture.
/// Scores are `5*breaking + 2*warning` (verified against the scanner:
/// clean=0, minor=8, moderate=15, major=155).
#[test]
fn migrate_effort_bands() {
    let cases = [
        ("band-clean", "CLEAN", 0u64),
        ("band-minor", "MINOR", 8u64),
        ("band-moderate", "MODERATE", 15u64),
        ("band-major", "MAJOR", 155u64),
    ];
    for (fixture, band, score) in cases {
        let env = FoundryEnv::new();
        let proj = env.copy_fixture(fixture, "proj");
        let report = scan_json(&env, &proj);
        assert_eq!(
            report["effort_band"].as_str(),
            Some(band),
            "{fixture} band"
        );
        assert_eq!(
            report["effort_score"].as_u64(),
            Some(score),
            "{fixture} score"
        );
    }
}

/// IT-MIGRATE-003: `--ci` exit codes follow the implemented §6.8
/// semantics — BREAKING→2, warnings-only→1, CLEAN→0 (the spec's
/// "MAJOR→3" wording does not match the shipped CLI).
#[test]
fn migrate_ci_exit_codes() {
    let cases = [("band-major", 2), ("band-minor", 1), ("band-clean", 0)];
    for (fixture, expected) in cases {
        let env = FoundryEnv::new();
        let proj = env.copy_fixture(fixture, "proj");
        let output = env
            .command()
            .arg("migrate")
            .arg(&proj)
            .arg("--ci")
            .assert()
            .get_output()
            .clone();
        assert_eq!(
            output.status.code(),
            Some(expected),
            "{fixture} --ci exit code (stdout: {})",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

/// IT-MIGRATE-004: watch mode — spawn, baseline print, edit the tree,
/// delta print, kill. Timeouts are generous: the watcher polls, and
/// this protocol mirrors the known flake-prone in-process watch test.
#[test]
fn migrate_watch_baseline_then_delta() {
    let env = FoundryEnv::new();
    let proj = env.copy_fixture("band-clean", "proj");
    let net_sh = env.write("proj/net.sh", "# network startup\n");
    env.write("proj/main.c", "int main(void) { return 0; }\n");

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_foundry"));
    cmd.current_dir(env.root())
        .arg("migrate")
        .arg(&proj)
        .arg("--watch")
        .env("HOME", env.path("home"))
        .env("USERPROFILE", env.path("home"))
        .env("XDG_DATA_HOME", env.path("xdg-data"))
        .env("XDG_CONFIG_HOME", env.path("xdg-config"))
        .env("QNX_HOST", env.path("qnx-host"))
        .env("QNX_TARGET", env.path("qnx-target"))
        .env_remove("FOUNDRY_MOCK_ENV")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().expect("spawn foundry migrate --watch");
    let stdout = child.stdout.take().expect("watch stdout piped");

    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            match line {
                Ok(line) => {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    let wait_for = |needle: &str, timeout: Duration| -> String {
        let deadline = Instant::now() + timeout;
        let mut seen = String::new();
        loop {
            let now = Instant::now();
            assert!(
                now < deadline,
                "timed out waiting for watch output {needle:?}; seen so far:\n{seen}"
            );
            match rx.recv_timeout(deadline - now) {
                Ok(line) => {
                    seen.push_str(&line);
                    seen.push('\n');
                    if line.contains(needle) {
                        return seen;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    panic!("timed out waiting for watch output {needle:?}; seen:\n{seen}")
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    panic!("watch stdout closed before {needle:?}; seen:\n{seen}")
                }
            }
        }
    };

    // Baseline: a clean tree reports zero progress deltas.
    wait_for("Introduced: 0", Duration::from_secs(60));

    // Edit: plant a breaking NET-001 finding.
    std::fs::write(&net_sh, "# network startup\nio-pkt -ptcpip &\n")
        .expect("edit net.sh during watch");

    // Delta: the next cycle must report the introduced finding.
    wait_for("Introduced: 1", Duration::from_secs(60));

    child.kill().expect("kill watch child");
    let _ = child.wait();
}

/// IT-MIGRATE-005: `--checklist` dedups — ten files tripping NET-001
/// produce exactly one checklist entry for the io-pkt item (§6.7).
#[test]
fn migrate_checklist_dedups_io_pkt() {
    let env = FoundryEnv::new();
    let proj = env.subdir("proj");
    for i in 0..10 {
        env.write(
            &format!("proj/net{i}.sh"),
            "io-pkt -ptcpip &\n",
        );
    }

    let output = env
        .command()
        .arg("migrate")
        .arg(&proj)
        .arg("--checklist")
        .assert()
        .success()
        .get_output()
        .clone();
    let text = String::from_utf8_lossy(&output.stdout).to_string();

    assert!(
        text.contains("Migration Checklist"),
        "checklist header missing:\n{text}"
    );
    let io_pkt_entries = text
        .lines()
        .filter(|line| line.contains("- [ ]") && line.contains("io-pkt"))
        .count();
    assert_eq!(
        io_pkt_entries, 1,
        "expected exactly one deduped io-pkt checklist entry:\n{text}"
    );
}
