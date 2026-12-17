//! §12.8 `foundry trace` integration tests (IT-TRACE-001).
//!
//! Layers:
//! - offline error paths (always run): missing .kev exit codes
//!   (summary 2 / check 3) and, on hosts without a traceprinter,
//!   the not-found codes (summary 1 / check 3) — the harness
//!   points QNX_HOST at an empty temp dir, so resolution is
//!   deterministic there;
//! - offline stub (Unix): a fake `traceprinter` shell script
//!   emitting canned traceprinter lines, driven via
//!   `--traceprinter-path`, exercising the real summary/check
//!   aggregation end-to-end (the runner spawns the program
//!   directly, so a .bat stub cannot launch on Windows);
//! - online (gated, §12.7 pattern): capture → summary → check
//!   against a booted QEMU instance running the tracelogger
//!   workload. Requires FOUNDRY_QEMU_TEST=1, FOUNDRY_QEMU_IMAGE,
//!   FOUNDRY_QEMU_TRACE_BIN, qemu + host traceprinter. NOT VERIFIED
//!   without an SDP host — see the SDP verification runbook.
//!
//! Deviation from spec wording: the instance is a positional
//! argument (`trace capture <NAME>`), not `--instance`.

mod common;

use std::path::PathBuf;

use common::{tool_on_path, FoundryEnv};
use predicates::prelude::*;

/// IT-TRACE-001 (offline part): missing-file exit codes differ by
/// subcommand (summary 2 = usage/io, check 3 = parse-class).
#[test]
fn trace_missing_kev_exit_codes() {
    let env = FoundryEnv::new();
    let missing = env.path("nope.kev");

    env.command()
        .args(["trace", "summary"])
        .arg(&missing)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("kev file not found"));

    env.command()
        .args(["trace", "check"])
        .arg(&missing)
        .assert()
        .code(3)
        .stderr(predicate::str::contains("kev file not found"));
}

/// IT-TRACE-001 (offline part): with no traceprinter resolvable,
/// summary exits 1 and check exits 3 (parse-class), both naming
/// the missing tool. Skipped on hosts that have traceprinter.
#[test]
fn trace_traceprinter_absent_exit_codes() {
    if tool_on_path("traceprinter").is_some() {
        eprintln!("SKIP: host has a traceprinter on PATH; absent-path not exercisable");
        return;
    }
    let env = FoundryEnv::new();
    let kev = env.write("garbage.kev", "not a kev file\n");

    env.command()
        .args(["trace", "summary"])
        .arg(&kev)
        .assert()
        .code(1)
        .stderr(predicate::str::contains("traceprinter not found"));

    env.command()
        .args(["trace", "check"])
        .arg(&kev)
        .assert()
        .code(3)
        .stderr(predicate::str::contains("traceprinter not found"));
}

/// Canned traceprinter output: 1 s session, two CPUs, tame event
/// mix (no TC-* threshold should trip).
#[cfg(unix)]
const STUB_TRACE: &str = "\
# version: 8.0
# start: 0
# end: 1000000000
# cpus: 2
1000000 0 SCHED RUNNING
5000000 1 SCHED RUNNING
9000000 0 SCHED WAIT
12000000 1 INTR HANDLER_ENTER
20000000 1 INTR HANDLER_EXIT
30000000 0 KER ENTRY
35000000 0 KER EXIT
40000000 1 SCHED RUNNING
50000000 0 SCHED RUNNING
60000000 1 SCHED WAIT
70000000 0 PROC ENTRY
75000000 0 PROC EXIT
80000000 1 SCHED RUNNING
90000000 0 SCHED WAIT
100000000 1 INTR HANDLER_ENTER
110000000 1 INTR HANDLER_EXIT
";

/// IT-TRACE-001 (offline stub part, Unix): summary and check run
/// the real aggregation over stub traceprinter output.
#[cfg(unix)]
#[test]
fn trace_summary_check_with_stub_traceprinter() {
    let env = FoundryEnv::new();
    let kev = env.write("session.kev", "stub kev bytes (traceprinter stub ignores content)\n");
    let stub_src = format!("#!/bin/sh\ncat <<'EOF'\n{STUB_TRACE}EOF\n");
    let stub = env.write("fake-traceprinter", &stub_src);
    env.touch("fake-traceprinter"); // chmod +x on Unix

    let out = env
        .command()
        .args(["trace", "summary", "--format", "json", "--traceprinter-path"])
        .arg(&stub)
        .arg(&kev)
        .output()
        .expect("run trace summary");
    assert!(
        out.status.success(),
        "summary succeeds with stub traceprinter: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("summary JSON");
    assert_eq!(report["total_events"], 16u64);
    assert_eq!(report["malformed_lines"], 0u64);
    assert_eq!(report["cpu_count"], 2u64);
    let classes: Vec<&str> = report["classes_seen"]
        .as_array()
        .expect("classes_seen")
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    for expected in ["SCHEDULER", "INTERRUPT", "PROCESS", "KERNEL"] {
        assert!(classes.contains(&expected), "classes_seen has {expected}: {classes:?}");
    }
    let top: Vec<u64> = report["top_event_types"]
        .as_array()
        .expect("top_event_types")
        .iter()
        .map(|t| t["count"].as_u64().unwrap())
        .collect();
    assert!(!top.is_empty() && top.iter().sum::<u64>() == 16, "top types sum to total: {top:?}");

    let out = env
        .command()
        .args(["trace", "check", "--ci", "--traceprinter-path"])
        .arg(&stub)
        .arg(&kev)
        .output()
        .expect("run trace check");
    assert_eq!(
        out.status.code(),
        Some(0),
        "tame synthetic trace must verdict NORMAL: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("check JSON");
    assert_eq!(report["verdict"], "NORMAL");
    assert_eq!(report["total_events"], 16u64);
    assert!(report["checks_run"].as_u64().unwrap() >= 6, "TC-001..006 all run");
}

/// IT-TRACE-001 (online leg): capture → summary → check on a live
/// QEMU instance running the tracelogger workload (spec §12.8).
/// Gated like §12.7; the guest-side workload start is part of the
/// SDP-host runbook procedure.
#[test]
#[serial_test::serial]
fn trace_capture_summary_check_online() {
    let env = FoundryEnv::new();
    let gated = std::env::var("FOUNDRY_QEMU_TEST").unwrap_or_default() == "1"
        && std::env::var_os("FOUNDRY_QEMU_IMAGE").is_some_and(|p| PathBuf::from(p).exists())
        && std::env::var_os("FOUNDRY_QEMU_TRACE_BIN").is_some_and(|p| PathBuf::from(p).exists())
        && tool_on_path("qemu-system-x86_64").is_some()
        && tool_on_path("traceprinter").is_some();
    if !gated {
        eprintln!(
            "SKIP IT-TRACE-001 online leg: needs FOUNDRY_QEMU_TEST=1, \
             FOUNDRY_QEMU_IMAGE, FOUNDRY_QEMU_TRACE_BIN, qemu-system-x86_64 \
             and host traceprinter (online-only test, §12.8)"
        );
        return;
    }
    let image = PathBuf::from(std::env::var_os("FOUNDRY_QEMU_IMAGE").unwrap());
    let workload = PathBuf::from(std::env::var_os("FOUNDRY_QEMU_TRACE_BIN").unwrap());
    let capture_dir = env.subdir("capture");

    env.command()
        .args(["qemu", "boot", "it-trace-01", "--image"])
        .arg(&image)
        .assert()
        .success();
    env.command()
        .args(["qemu", "deploy", "it-trace-01"])
        .arg(&workload)
        .assert()
        .success();

    let out = env
        .command()
        .args(["trace", "capture", "it-trace-01", "--duration", "20", "--output-dir"])
        .arg(&capture_dir)
        .output()
        .expect("run trace capture");
    assert!(
        out.status.success(),
        "capture succeeds: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let kev = std::fs::read_dir(&capture_dir)
        .expect("capture dir readable")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "kev"))
        .expect("a .kev file was retrieved");
    assert!(
        std::fs::metadata(&kev).unwrap().len() > 0,
        "retrieved .kev is non-empty: {}",
        kev.display()
    );

    let out = env
        .command()
        .args(["trace", "summary", "--format", "json"])
        .arg(&kev)
        .output()
        .expect("run trace summary");
    assert!(out.status.success(), "summary succeeds on captured trace");
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("summary JSON");
    assert!(
        report["total_events"].as_u64().unwrap_or(0) > 0,
        "captured trace has events: {report}"
    );

    let out = env
        .command()
        .args(["trace", "check", "--ci"])
        .arg(&kev)
        .output()
        .expect("run trace check");
    // Spec §12.8: TC-004 (context-switch rate) WARNING on the
    // workload; overall NORMAL or WARNING, never ANOMALY.
    assert!(
        matches!(out.status.code(), Some(0 | 1)),
        "check verdict must be NORMAL/WARNING, code {:?}: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("check JSON");
    assert!(
        matches!(report["verdict"].as_str(), Some("NORMAL" | "WARNING")),
        "verdict NORMAL or WARNING: {report}"
    );

    env.command()
        .args(["qemu", "stop", "it-trace-01"])
        .assert()
        .success();
}
