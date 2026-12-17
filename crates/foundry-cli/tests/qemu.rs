//! §12.7 `foundry qemu` integration tests (IT-QEMU-001..004).
//!
//! Two layers like §12.4:
//! - offline (always run): dry-run command lines, argument
//!   validation, missing-instance errors, and stale-state recovery
//!   against a fabricated dead-PID state file (§12.7 IT-QEMU-004 is
//!   fully offline-capable — the spec classifies it online-only,
//!   but `status` only reads the state file and probes PID
//!   liveness, deviation noted);
//! - online (gated): real boot/deploy/test/stop lifecycle. Requires
//!   `FOUNDRY_QEMU_TEST=1`, `FOUNDRY_QEMU_IMAGE` (a QNX IFS/disk
//!   image), and `qemu-system-x86_64` on PATH; IT-QEMU-002 also
//!   needs `FOUNDRY_QEMU_HELLO_BIN`. Without those the online legs
//!   print SKIP and return (§12.0.3 pattern). NOT VERIFIED on hosts
//!   without an SDP image — see the SDP verification runbook.
//!
//! Deviations from spec wording: instance name is a positional
//! argument (`qemu boot <NAME>`), not `--name`; the lifecycle
//! status word is `READY`, not `running`; stale recovery reports
//! `STOPPED` (the enum has no DEAD), exit code stays 0.

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::{tool_on_path, FoundryEnv};
use predicates::prelude::*;

/// Image for the online legs, when the §12.7 gate is fully armed.
fn online_image(test: &str) -> Option<PathBuf> {
    let flag = std::env::var("FOUNDRY_QEMU_TEST").unwrap_or_default();
    let image = std::env::var_os("FOUNDRY_QEMU_IMAGE").map(PathBuf::from);
    let ready = flag == "1"
        && image.as_ref().is_some_and(|p| p.exists())
        && tool_on_path("qemu-system-x86_64").is_some();
    if ready {
        image
    } else {
        eprintln!(
            "SKIP {test} online leg: needs FOUNDRY_QEMU_TEST=1, \
             FOUNDRY_QEMU_IMAGE=<existing image>, and qemu-system-x86_64 \
             on PATH (online-only test, §12.7)"
        );
        None
    }
}

fn state_file(env: &FoundryEnv, name: &str) -> PathBuf {
    env.path(&format!("state/instances/{name}.json"))
}

fn read_state(env: &FoundryEnv, name: &str) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(state_file(env, name)).ok()?;
    serde_json::from_str(&text).ok()
}

/// IT-QEMU-001: boot → status → stop. Offline: dry-run shape and
/// empty-state status. Online: real lifecycle with port ranges.
#[test]
#[serial_test::serial]
fn qemu_boot_status_stop_lifecycle() {
    let env = FoundryEnv::new();

    // No image anywhere -> exit 2 with an actionable message.
    env.command()
        .args(["qemu", "boot", "--dry-run"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("no image given"));

    // Dry run prints the would-be command line, ports at spec bases.
    let dry = env
        .command()
        .args(["qemu", "boot", "--dry-run", "--image", "dummy.img"])
        .assert()
        .success();
    let stdout = String::from_utf8_lossy(&dry.get_output().stdout).to_string();
    for needle in [
        "qemu-system-x86_64",
        "file=dummy.img",
        "hostfwd=tcp:127.0.0.1:10022-:22",
        "127.0.0.1:10222",
    ] {
        assert!(stdout.contains(needle), "dry-run cmdline lacks {needle:?}: {stdout}");
    }

    // Empty state dir -> friendly exit 0.
    env.command()
        .args(["qemu", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No instances recorded"));

    let Some(image) = online_image("IT-QEMU-001") else {
        return;
    };
    env.command()
        .args(["qemu", "boot", "it-test-01", "--image"])
        .arg(&image)
        .assert()
        .success();
    let deadline = Instant::now() + Duration::from_secs(90);
    let mut state = None;
    while Instant::now() < deadline {
        if let Some(s) = read_state(&env, "it-test-01") {
            if s["status"] == "READY" {
                state = Some(s);
                break;
            }
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let state = state.expect("instance reaches READY within 90s");
    let ssh_port = state["ssh_port"].as_u64().expect("ssh_port");
    let qmp_port = state["qmp_port"].as_u64().expect("qmp_port");
    assert!((10022..=10122).contains(&ssh_port), "ssh port {ssh_port} in spec range");
    assert!((10222..=10322).contains(&qmp_port), "qmp port {qmp_port} in spec range");

    env.command()
        .args(["qemu", "stop", "it-test-01"])
        .assert()
        .success();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match read_state(&env, "it-test-01") {
            None => break, // state removed
            Some(s) if s["status"] == "STOPPED" => break,
            _ if Instant::now() >= deadline => {
                panic!("instance not stopped/removed within 20s of stop")
            }
            _ => std::thread::sleep(Duration::from_millis(250)),
        }
    }
}

/// IT-QEMU-002: deploy → test. Offline: usage and not-running
/// errors. Online: real transfer + remote execution verdict.
#[test]
#[serial_test::serial]
fn qemu_deploy_and_test() {
    let env = FoundryEnv::new();

    env.command()
        .args(["qemu", "test"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("usage:"));

    for args in [
        vec!["qemu", "deploy", "ghost1", "some.bin"],
        vec!["qemu", "test", "ghost1", "some.bin"],
    ] {
        env.command()
            .args(&args)
            .assert()
            .code(2)
            .stderr(predicate::str::contains("is not running"));
    }

    let Some(image) = online_image("IT-QEMU-002") else {
        return;
    };
    let Some(hello) = std::env::var_os("FOUNDRY_QEMU_HELLO_BIN").map(PathBuf::from) else {
        eprintln!("SKIP IT-QEMU-002 online leg: FOUNDRY_QEMU_HELLO_BIN unset");
        return;
    };
    assert!(hello.exists(), "hello binary exists: {}", hello.display());

    env.command()
        .args(["qemu", "boot", "it-test-02", "--image"])
        .arg(&image)
        .assert()
        .success();
    env.command()
        .args(["qemu", "deploy", "it-test-02"])
        .arg(&hello)
        .assert()
        .success();
    env.command()
        .args(["qemu", "test", "it-test-02"])
        .arg(&hello)
        .assert()
        .success()
        .stdout(predicate::str::contains("PASS"));
    env.command()
        .args(["qemu", "stop", "it-test-02"])
        .assert()
        .success();
}

/// IT-QEMU-003: port conflicts. Offline: named dry-run shape and
/// boot-flag validation. Online: two simultaneous instances must
/// receive different SSH/QMP ports.
#[test]
#[serial_test::serial]
fn qemu_port_conflicts() {
    let env = FoundryEnv::new();

    let dry = env
        .command()
        .args(["qemu", "boot", "it-probe-1", "--dry-run", "--image", "dummy.img"])
        .assert()
        .success();
    let stdout = String::from_utf8_lossy(&dry.get_output().stdout).to_string();
    assert!(
        stdout.contains("-name foundry-it-probe-1"),
        "named dry-run carries the instance name: {stdout}"
    );

    env.command()
        .args(["qemu", "boot", "--dry-run", "--image", "dummy.img", "--memory", "100"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--memory must be at least 256"));

    env.command()
        .args(["qemu", "boot", "bad name!", "--dry-run", "--image", "dummy.img"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("is invalid"));

    let Some(image) = online_image("IT-QEMU-003") else {
        return;
    };
    for name in ["it-test-03a", "it-test-03b"] {
        env.command()
            .args(["qemu", "boot", name, "--image"])
            .arg(&image)
            .assert()
            .success();
    }
    let a = read_state(&env, "it-test-03a").expect("instance a state");
    let b = read_state(&env, "it-test-03b").expect("instance b state");
    assert_ne!(a["ssh_port"], b["ssh_port"], "SSH ports must differ");
    assert_ne!(a["qmp_port"], b["qmp_port"], "QMP ports must differ");
    for name in ["it-test-03a", "it-test-03b"] {
        env.command()
            .args(["qemu", "stop", name])
            .assert()
            .success();
    }
}

/// IT-QEMU-004: stale state recovery (offline — see module docs).
/// A READY state file whose PID is dead is reported STOPPED and
/// rewritten with `pid: null`.
#[test]
fn qemu_stale_state_recovery() {
    let env = FoundryEnv::new();
    let file = state_file(&env, "stale1");
    std::fs::create_dir_all(file.parent().unwrap()).expect("instances dir");
    let json = serde_json::json!({
        "name": "stale1",
        "status": "READY",
        "pid": 999999,
        "ssh_port": 10022,
        "qmp_port": 10222,
        "arch": "x86_64",
        "image_path": "dummy.img",
        "boot_time_utc": "2026-12-17T00:00:00Z",
        "last_active_utc": "2026-12-17T00:00:00Z",
        "kvm_enabled": false,
        "memory_mb": 512,
        "extra_flags": [],
        "foundry_version": "0.1.0"
    });
    std::fs::write(&file, serde_json::to_string_pretty(&json).unwrap()).expect("write state");

    let out = env
        .command()
        .args(["qemu", "status", "stale1"])
        .assert()
        .success();
    let stdout = String::from_utf8_lossy(&out.get_output().stdout).to_string();
    assert!(
        stdout.contains("STOPPED"),
        "dead-PID instance must report STOPPED (spec said DEAD): {stdout}"
    );

    let after: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(after["status"], "STOPPED", "state file rewritten: {after}");
    assert_eq!(after["pid"], serde_json::Value::Null);

    // Unknown instance name is a clean exit 2.
    env.command()
        .args(["qemu", "status", "ghost1"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("No instance named 'ghost1'"));
}
