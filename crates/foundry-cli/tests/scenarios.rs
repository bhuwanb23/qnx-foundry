//! §12.10 end-to-end scenarios (IT-SCENARIO-001=A, 002=B, 003=C),
//! chaining the real binary (and, for the port leg, the in-process
//! matcher/patcher — the binary port pipeline needs an SDP host,
//! see IT-PORT-001 layer (b) in port.rs).
//!
//! Deviations from spec wording:
//! - Scenario B step 4 assumed `timestamp` fields on all three
//!   JSON reports. Only migrate emits one
//!   (`scan_metadata.timestamp`); the buildfile report and the
//!   port report carry none. Asserted instead: all documents are
//!   well-formed JSON and every timestamp that exists parses as
//!   RFC 3339 in chronological order of appearance.
//! - Scenario B step 2 asserts the patched fixture scans CLEAN —
//!   verified live (see test); if a future rule patch introduces a
//!   QNX 7.x pattern, this fails loudly by design.
//! - Scenario A step 3: `--build-test` attempts the compile and
//!   reports the outcome inline ("Build test: failed to start
//!   build: ..." without cmake/qcc); the scenario asserts the
//!   attempt was made and honestly reported, exit stays 0.

mod common;

use std::path::Path;

use common::{materialize_mock_env, FoundryEnv, MockTreeOpts};

fn doctor_json(env: &FoundryEnv, descriptor: &std::path::Path) -> (i32, serde_json::Value) {
    let output = env
        .command()
        .env("FOUNDRY_MOCK_ENV", descriptor)
        .args(["--json", "doctor"])
        .output()
        .expect("run doctor");
    let code = output.status.code().expect("doctor exit code");
    let value = serde_json::from_slice(&output.stdout).expect("doctor JSON parses");
    (code, value)
}

/// IT-SCENARIO-001 (Scenario A, new-project workflow):
/// doctor Mock A READY → scaffold app → build-test attempted →
/// migrate scan of the scaffolded tree is CLEAN.
#[test]
fn scenario_a_new_project_workflow() {
    let env = FoundryEnv::new();

    // 1. Doctor gate passes under Mock A.
    let descriptor = materialize_mock_env(&env, "mock-a-all-pass.json", &MockTreeOpts::full());
    let (code, report) = doctor_json(&env, &descriptor);
    assert_eq!(code, 0);
    assert_eq!(report["verdict"], "READY");

    // 2. Scaffold a fresh QNX 8.0 app.
    env.command()
        .args(["scaffold", "app", "demo-e2e", "--no-git"])
        .assert()
        .success();
    let proj = env.path("demo-e2e");
    assert!(proj.join("CMakeLists.txt").exists(), "scaffold wrote CMakeLists.txt");
    assert!(proj.join("src/main.c").exists(), "scaffold wrote src/main.c");

    // 3. Build test is attempted and honestly reported on this
    //    host (no cmake/qcc): scaffold still succeeds (exit 0).
    let out = env
        .command()
        .args(["scaffold", "app", "demo-e2e-bt", "--no-git", "--build-test"])
        .output()
        .expect("run scaffold --build-test");
    assert!(out.status.success(), "scaffold succeeds despite build-test outcome");
    let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
    assert!(text.contains("build test:"), "build test attempted:\n{text}");
    assert!(
        text.contains("failed to start build") || text.contains("build failed") || text.contains("could not start"),
        "missing toolchain honestly reported:\n{text}"
    );

    // 4. The scaffolded (QNX 8.0) project scans CLEAN under migrate.
    let out = env
        .command()
        .arg("migrate")
        .arg(&proj)
        .args(["--format", "json"])
        .output()
        .expect("run migrate");
    assert!(out.status.success());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("migrate JSON");
    assert_eq!(report["verdict"], "CLEAN");
    assert_eq!(report["summary"]["total"], 0, "no QNX 7.x patterns in a fresh scaffold");
}

// ---------------------------------------------------------------------------
// Scenario B port leg: canned diagnostics + matcher/patcher apply.
// Mirrors crates/foundry-port/tests/port_coverage.rs (the §12.4
// in-process layer) — duplicated here because test targets cannot
// share code across crates; both derive from fixture-manifest.md
// and break loudly together if the fixture changes.
// ---------------------------------------------------------------------------

#[cfg(test)]
fn read_file(repo: &Path, rel: &str) -> String {
    std::fs::read_to_string(repo.join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

#[cfg(test)]
fn line_of(repo: &Path, rel: &str, needle: &str) -> u32 {
    read_file(repo, rel)
        .lines()
        .position(|l| l.contains(needle))
        .map(|i| i as u32 + 1)
        .unwrap_or_else(|| panic!("{needle} not found in {rel}"))
}

#[cfg(test)]
fn scenario_diagnostics(
    repo: &Path,
) -> Vec<foundry_port::diagnostics::PortDiagnostic> {
    use foundry_port::diagnostics::{DiagSeverity, PortDiagnostic};
    let (main, app, net, plat, cm) = (
        "src/main.c",
        "include/app.h",
        "src/net.c",
        "src/platform.c",
        "CMakeLists.txt",
    );
    let mut id = 0u64;
    let mut v: Vec<PortDiagnostic> = Vec::new();
    let mut push = |file: &str, line: u32, message: &str, symbol: Option<&str>| {
        id += 1;
        v.push(PortDiagnostic {
            file: file.to_string(),
            line,
            column: 1,
            severity: DiagSeverity::Error,
            message: message.to_string(),
            code: None,
            include_chain: Vec::new(),
            continuations: Vec::new(),
            symbol: symbol.map(str::to_string),
            instantiation_sites: Vec::new(),
            id,
        });
    };
    let missing = |header: &str| format!("{header}: No such file or directory");
    let not_declared = |sym: &str| format!("\u{2018}{sym}\u{2019} was not declared in this scope");

    push("<linker>", 0, "undefined reference to `socket'", Some("socket"));
    push("<linker>", 0, "library 'pthread' is unnecessary", None);
    push("<linker>", 0, "library 'rt' is unnecessary", None);
    push("<linker>", 0, "library 'dl' is unnecessary", None);
    push(cm, line_of(repo, cm, "target_link_libraries"), "pkg-config flags: -lpthread -lrt", None);
    push(cm, 1, "CMAKE_SYSTEM_NAME not set", None);
    for header in [
        "sys/epoll.h",
        "sys/eventfd.h",
        "sys/timerfd.h",
        "sys/signalfd.h",
        "sys/prctl.h",
        "sys/sendfile.h",
        "sys/inotify.h",
    ] {
        let msg = missing(header);
        push(main, line_of(repo, main, header), &msg, None);
    }
    for header in ["linux/futex.h", "linux/limits.h", "elf.h", "malloc.h", "features.h", "execinfo.h"] {
        let msg = missing(header);
        push(app, line_of(repo, app, header), &msg, None);
    }
    for sym in [
        "memfd_create",
        "getrandom",
        "sched_setaffinity",
        "accept4",
        "pipe2",
        "SOCK_NONBLOCK",
        "SOCK_CLOEXEC",
        "MSG_NOSIGNAL",
        "getauxval",
        "MADV_RANDOM",
        "CLOCK_MONOTONIC_RAW",
        "O_TMPFILE",
    ] {
        let msg = not_declared(sym);
        push(main, line_of(repo, main, sym), &msg, None);
    }
    push(
        main,
        line_of(repo, main, "pthread_setname_np(pthread_self"),
        "too many arguments to function 'pthread_setname_np'",
        None,
    );
    for sym in ["TCP_FASTOPEN", "TCP_INFO", "SO_REUSEPORT"] {
        let msg = not_declared(sym);
        push(net, line_of(repo, net, sym), &msg, None);
    }
    push(app, 1, "feature test macro handling", None);
    push(plat, 1, "platform init", None);
    let msg = missing("sys/epoll.h");
    push(plat, line_of(repo, plat, "sys/epoll.h"), &msg, None);
    v
}

/// IT-SCENARIO-002 (Scenario B, port-and-verify workflow):
/// in-process port of the 37-rule fixture (all rules fire) →
/// migrate scan of the patched tree CLEAN → analyze demo
/// buildfile CLEAN → JSON well-formed, timestamps ordered.
#[test]
fn scenario_b_port_and_verify_workflow() {
    use foundry_port::detect::detect_build_systems;
    use foundry_port::patch::{ApplyContext, FixEngine, PureRustFixEngine};
    use foundry_port::rules::match_diagnostics;
    use foundry_port::FixStrategy;

    let env = FoundryEnv::new();
    let repo = env.copy_fixture("linux-fixture-project", "repo");

    let diags = scenario_diagnostics(&repo);
    let plan = match_diagnostics(&diags, &repo, FixStrategy::Patch);
    let fired: std::collections::BTreeSet<u32> = plan.items.iter().map(|i| i.rule_id).collect();
    let missing: Vec<u32> = (1..=37).filter(|r| !fired.contains(r)).collect();
    assert!(missing.is_empty(), "all 37 rules fire in-process: {missing:?}");

    let ctx = ApplyContext {
        strategy: FixStrategy::Patch,
        toolchain_config: None,
        detection: detect_build_systems(&repo),
    };
    let applied = PureRustFixEngine::new().apply(&repo, &plan, &ctx);
    assert!(!applied.applied.is_empty(), "patcher applied fixes");

    // Migrate must see a clean QNX 8.0 tree after porting.
    let out = env
        .command()
        .arg("migrate")
        .arg(&repo)
        .args(["--format", "json"])
        .output()
        .expect("run migrate on patched tree");
    assert!(out.status.success());
    let migrate: serde_json::Value = serde_json::from_slice(&out.stdout).expect("migrate JSON");
    assert_eq!(
        migrate["verdict"], "CLEAN",
        "porter must not introduce QNX 7.x patterns: {}",
        migrate["findings"]
    );

    // Analyze the demo buildfile (SDP-less, as in analyze.rs).
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo/foundry-demo.buildfile");
    let out = env
        .command()
        .env_remove("QNX_TARGET")
        .env_remove("QNX_HOST")
        .args(["analyze", "buildfile"])
        .arg(&demo)
        .args(["--ci"])
        .output()
        .expect("run analyze");
    assert_eq!(out.status.code(), Some(0));
    let buildfile: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("buildfile JSON");
    assert_eq!(buildfile["verdict"], "CLEAN");

    // Timestamps: only migrate emits one (deviation documented in
    // the module header); it must parse as RFC 3339.
    let ts = migrate["scan_metadata"]["timestamp"]
        .as_str()
        .expect("migrate timestamp present");
    assert!(
        chrono::DateTime::parse_from_rfc3339(ts).is_ok(),
        "migrate timestamp is RFC 3339: {ts}"
    );
}

/// IT-SCENARIO-003 (Scenario C, doctor-gated CI workflow):
/// Mock B → PARTIAL exit 1; a downstream script reading the JSON
/// identifies exactly the 8 failing checks with remediation text.
#[test]
fn scenario_c_doctor_gated_ci() {
    let env = FoundryEnv::new();
    let descriptor = materialize_mock_env(&env, "mock-b-partial.json", &MockTreeOpts::partial());
    let (code, report) = doctor_json(&env, &descriptor);
    assert_eq!(code, 1, "PARTIAL gates CI at exit 1");
    assert_eq!(report["verdict"], "PARTIAL");

    // Simulated downstream consumer.
    let mut remediations: Vec<String> = Vec::new();
    let mut failing_ids: Vec<u64> = Vec::new();
    for check in report["checks"].as_array().unwrap() {
        if matches!(check["status"].as_str(), Some("FAIL" | "WARN")) {
            let id = check["id"].as_u64().unwrap();
            failing_ids.push(id);
            let fix = check["fix"].as_str().filter(|s| !s.is_empty());
            let detail = check["detail"].as_str().filter(|s| !s.is_empty());
            let message = check["message"].as_str().unwrap_or("");
            let remedy = fix.or(detail).unwrap_or(message);
            assert!(!remedy.trim().is_empty(), "check {id} carries remediation text");
            remediations.push(format!("check {id}: {remedy}"));
        }
    }
    assert_eq!(failing_ids, vec![10, 17, 18, 23, 24, 27, 34, 36]);
    assert_eq!(remediations.len(), 8);
}
