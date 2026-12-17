//! §12.2 `foundry doctor` integration tests (IT-DOCTOR-001..007).
//!
//! Binary-level runs against `FOUNDRY_MOCK_ENV` descriptors (§12.1.5):
//! each test materializes the fake SDP tree / stub tools / licence /
//! disk image its descriptor expects, then invokes the real binary.
//! Deviations from spec wording, forced by the actual CLI/schema:
//! the JSON flag is the global `--json` (no `--format`), the JSON
//! document carries `summary` (not a top-level `categories` key —
//! categories are per-check), and check 37 is INFO by design while
//! check 19 is an advice note, so "all PASS" is asserted as
//! PASS-or-INFO with zero FAIL/WARN.

mod common;

use std::path::PathBuf;
use std::time::Instant;

use common::{fixture_path, FoundryEnv};
use predicates::prelude::*;

const HEADERS: [&str; 4] = ["sys/neutrino.h", "sys/slog2.h", "hw/inout.h", "sys/iomsg.h"];
const LIBS: [&str; 3] = ["libc.so", "libsocket.so", "libm.so"];

fn exe(tool: &str) -> String {
    if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_string()
    }
}

struct TreeOpts {
    binutils_objdump: bool,
    usemsg: bool,
    aarch64_target: bool,
    make: bool,
    qemu_aarch64: bool,
}

impl TreeOpts {
    fn full() -> Self {
        Self {
            binutils_objdump: true,
            usemsg: true,
            aarch64_target: true,
            make: true,
            qemu_aarch64: true,
        }
    }
    fn partial() -> Self {
        Self {
            binutils_objdump: false,
            usemsg: false,
            aarch64_target: false,
            make: false,
            qemu_aarch64: false,
        }
    }
}

/// Build mock/<descriptor>.json + fake-sdp/ + fake-tools/ + home/
/// inside the env; returns the descriptor path to hand the binary.
fn materialize(env: &FoundryEnv, descriptor: &str, opts: &TreeOpts) -> PathBuf {
    let base = "mock";
    env.subdir(base);
    // Descriptor copy: {DESCRIPTOR_DIR} == mock/ from here on.
    let src = fixture_path(&format!("mock-env/{descriptor}"));
    let json = std::fs::read_to_string(&src).expect("read descriptor fixture");
    env.write(&format!("{base}/mock.json"), &json);

    let bin = |tool: &str| format!("{base}/fake-sdp/host/usr/bin/{}", exe(tool));
    for tool in ["qcc", "q++", "mkifs"] {
        env.touch(&bin(tool));
    }
    env.touch(&bin("ntox86_64-ar"));
    if opts.binutils_objdump {
        env.touch(&bin("ntox86_64-objdump"));
    }
    env.touch(&bin("ntoaarch64le-ar"));
    env.touch(&bin("ntoaarch64le-objdump"));
    if opts.usemsg {
        env.touch(&bin("usemsg"));
    }
    env.write(&format!("{base}/fake-sdp/version.info"), "8.0.1\n");

    for header in HEADERS {
        env.touch(&format!("{base}/fake-sdp/target/usr/include/{header}"));
    }
    let archs: &[&str] = if opts.aarch64_target {
        &["x86_64", "aarch64le"]
    } else {
        &["x86_64"]
    };
    for arch in archs {
        for lib in LIBS {
            env.touch(&format!("{base}/fake-sdp/target/{arch}/lib/{lib}"));
        }
    }

    let tool = |name: &str| format!("{base}/fake-tools/{}", exe(name));
    for name in [
        "rustc",
        "cargo",
        "rustup",
        "ssh",
        "scp",
        "git",
        "cmake",
        "python3",
        "qemu-system-x86_64",
    ] {
        env.touch(&tool(name));
    }
    if opts.make {
        env.touch(&tool("make"));
    }
    if opts.qemu_aarch64 {
        env.touch(&tool("qemu-system-aarch64"));
    }
    env.touch(&format!("{base}/fake-tools/kvm-dev"));

    env.touch(&format!("{base}/home/.qnx/license/licenses/foundry.lic"));
    let img = env.write(&format!("{base}/home/qnx.img"), "");
    std::fs::File::create(&img)
        .unwrap()
        .set_len(11 * 1024 * 1024)
        .unwrap();

    env.path(&format!("{base}/mock.json"))
}

/// Minimal tree for Mock C: descriptor + empty home/tools only.
fn materialize_not_ready(env: &FoundryEnv) -> PathBuf {
    let src = fixture_path("mock-env/mock-c-not-ready.json");
    let json = std::fs::read_to_string(&src).expect("read descriptor fixture");
    env.write("mock/mock.json", &json);
    env.subdir("mock/fake-tools");
    env.subdir("mock/home");
    env.path("mock/mock.json")
}

fn doctor(env: &FoundryEnv, descriptor: &std::path::Path) -> assert_cmd::Command {
    let mut cmd = env.command();
    cmd.env("FOUNDRY_MOCK_ENV", descriptor);
    cmd
}

fn run_json(env: &FoundryEnv, descriptor: &std::path::Path) -> (i32, serde_json::Value) {
    let output = doctor(env, descriptor)
        .args(["--json", "doctor"])
        .output()
        .expect("run doctor");
    let code = output.status.code().unwrap_or(-1);
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("doctor JSON parses");
    (code, value)
}

fn check_status<'a>(report: &'a serde_json::Value, id: u64) -> &'a str {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"].as_u64() == Some(id))
        .unwrap_or_else(|| panic!("check {id} present"))
        ["status"]
        .as_str()
        .unwrap()
}

fn bad_ids(report: &serde_json::Value) -> Vec<u64> {
    report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| matches!(c["status"].as_str(), Some("FAIL" | "WARN")))
        .map(|c| c["id"].as_u64().unwrap())
        .collect()
}

/// IT-DOCTOR-001: Mock A → exit 0, READY, 39 checks, 9 categories.
#[test]
fn doctor_mock_a_ready() {
    let env = FoundryEnv::new();
    let descriptor = materialize(&env, "mock-a-all-pass.json", &TreeOpts::full());
    let (code, report) = run_json(&env, &descriptor);
    assert_eq!(code, 0);
    assert_eq!(report["verdict"], "READY");
    let checks = report["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 39);
    let ids: Vec<u64> = checks.iter().map(|c| c["id"].as_u64().unwrap()).collect();
    assert_eq!(ids, (1..=39).collect::<Vec<_>>());
    let categories: std::collections::BTreeSet<&str> = checks
        .iter()
        .map(|c| c["category"].as_str().unwrap())
        .collect();
    assert_eq!(categories.len(), 9, "all 9 categories: {categories:?}");
    assert!(bad_ids(&report).is_empty(), "Mock A has no FAIL/WARN");
    assert_eq!(check_status(&report, 37), "INFO", "RAM check is INFO by design");
    assert_eq!(report["summary"]["failed"], 0);
    assert_eq!(report["summary"]["warned"], 0);

    let output = doctor(&env, &descriptor)
        .arg("doctor")
        .assert()
        .success();
    output.stdout(predicate::str::contains("READY"));
}

/// IT-DOCTOR-002: Mock B → exit 1, PARTIAL, exactly the 8 planted IDs.
#[test]
fn doctor_mock_b_partial() {
    let env = FoundryEnv::new();
    let descriptor = materialize(&env, "mock-b-partial.json", &TreeOpts::partial());
    let (code, report) = run_json(&env, &descriptor);
    assert_eq!(code, 1);
    assert_eq!(report["verdict"], "PARTIAL");
    assert_eq!(bad_ids(&report), vec![10, 17, 18, 23, 24, 27, 34, 36]);
}

/// IT-DOCTOR-003: Mock C → exit 2, NOT READY, SKIP cascade.
#[test]
fn doctor_mock_c_not_ready_cascade() {
    let env = FoundryEnv::new();
    let descriptor = materialize_not_ready(&env);
    let (code, report) = run_json(&env, &descriptor);
    assert_eq!(code, 2);
    assert_eq!(report["verdict"], "NOT_READY");
    assert_eq!(check_status(&report, 1), "FAIL");
    assert_eq!(check_status(&report, 2), "FAIL");
    for id in [3, 4, 5, 7, 8, 9, 10] {
        assert_eq!(
            check_status(&report, id),
            "SKIP",
            "check {id} must SKIP when its Layer-1 prerequisite failed"
        );
    }
}

/// IT-DOCTOR-004: JSON schema shape (actual keys; spec's
/// "no extra keys" is not asserted — the document carries
/// tool/version/summary/environment by design, §2.13.2).
#[test]
fn doctor_json_schema() {
    let env = FoundryEnv::new();
    let descriptor = materialize(&env, "mock-a-all-pass.json", &TreeOpts::full());
    let (_code, report) = run_json(&env, &descriptor);
    for key in ["verdict", "checks", "timestamp", "summary"] {
        assert!(report.get(key).is_some(), "top-level key {key}");
    }
    assert_eq!(report["summary"]["total"], 39);
    for check in report["checks"].as_array().unwrap() {
        for key in ["id", "status", "message", "category"] {
            assert!(check.get(key).is_some(), "check key {key}: {check}");
        }
    }
}

/// IT-DOCTOR-005: terminal render carries ✅/❌ icons + verdict.
#[test]
fn doctor_terminal_icons() {
    let env = FoundryEnv::new();
    let descriptor = materialize(&env, "mock-b-partial.json", &TreeOpts::partial());
    let output = doctor(&env, &descriptor).arg("doctor").output().expect("run");
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains('✅'), "pass icon in terminal render");
    assert!(text.contains('❌'), "fail icon in terminal render");
    assert!(text.contains("PARTIAL"), "verdict banner");
}

/// IT-DOCTOR-006: --fix --yes applies the automatable rustup-target
/// fixes via the mock runner; exit stays 1 (PARTIAL).
#[test]
fn doctor_fix_applies_rustup_targets() {
    let env = FoundryEnv::new();
    let descriptor = materialize(&env, "mock-b-partial.json", &TreeOpts::partial());
    let output = doctor(&env, &descriptor)
        .args(["doctor", "--fix", "--yes"])
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(1), "still PARTIAL after fixes");
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("Automatic fixes available"), "fix plan printed");
    assert!(
        text.contains("installed Rust target x86_64-pc-nto-qnx800"),
        "rustup target fix applied via mock runner: {text}"
    );
}

/// IT-DOCTOR-007: Mock A completes in under 3 s (parallel groups +
/// instant mock runner; serial execution of real probes would not).
#[test]
fn doctor_mock_a_timing() {
    let env = FoundryEnv::new();
    let descriptor = materialize(&env, "mock-a-all-pass.json", &TreeOpts::full());
    let started = Instant::now();
    let output = doctor(&env, &descriptor)
        .args(["--json", "doctor"])
        .output()
        .expect("run doctor");
    let elapsed = started.elapsed();
    assert!(output.status.success());
    assert!(
        elapsed.as_secs() < 3,
        "doctor under mocks must finish < 3s, took {elapsed:?}"
    );
}
