//! §12.9 `foundry dashboard` smoke tests (IT-DASHBOARD-001..003).
//!
//! The binary harness has no TTY, so the spec's TTY-level
//! assertions (120x40 frame render, `q` keypress exit, cooked-mode
//! restore) cannot run here — those paths are covered in-process
//! by the Phase 10 dashboard crate tests. What the binary layer
//! pins instead, all probed against the real CLI:
//! - non-TTY launch fails gracefully (exit 1, actionable message,
//!   no hang, no panic);
//! - flag validation runs before the TTY check (exit 2);
//! - the hidden `--test-panic` probe is unreachable without a TTY
//!   (graceful exit 1 — panic-hook/terminal-restore is in-process
//!   territory, documented deviation from §12.9's intent).

mod common;

use common::FoundryEnv;
use predicates::prelude::*;

/// IT-DASHBOARD-001: smoke start/stop — without a TTY the
/// dashboard must refuse cleanly instead of hanging or panicking.
#[test]
fn dashboard_non_tty_refuses_gracefully() {
    let env = FoundryEnv::new();
    env.command()
        .arg("dashboard")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("requires an interactive terminal"));
}

/// IT-DASHBOARD-002: validation precedes the TTY check — bad
/// `--refresh-ms` / `--theme` exit 2 with the specific message.
/// (The spec's minimum-size guard needs a real terminal size;
/// on a pipe the TTY refusal above fires first — deviation.)
#[test]
fn dashboard_flag_validation() {
    let env = FoundryEnv::new();

    env.command()
        .args(["dashboard", "--refresh-ms", "50"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--refresh-ms must be between 100 and 5000"));

    env.command()
        .args(["dashboard", "--refresh-ms", "9000"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--refresh-ms must be between 100 and 5000"));

    env.command()
        .args(["dashboard", "--theme", "bogus"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("unknown theme 'bogus'"));
}

/// IT-DASHBOARD-003: panic recovery can't trigger without a TTY —
/// `--test-panic` must still fail gracefully (exit 1, TTY message),
/// never unwinding through the harness with a raw panic.
#[test]
fn dashboard_test_panic_non_tty_graceful() {
    let env = FoundryEnv::new();
    env.command()
        .args(["dashboard", "--test-panic"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("requires an interactive terminal"));
}
