//! §12.4 in-process layer (runs everywhere, no C compiler needed):
//!
//! - IT-PORT-001 (matcher half): canned diagnostics derived from
//!   `tests/fixtures/fixture-manifest.md` are matched against a temp
//!   copy of `linux-fixture-project/`; every rule 1..=37 must fire.
//! - IT-PORT-002 (spot-check half): the patcher applies the plan and
//!   the patched files must show the manifest's landmark transforms.
//! - IT-PORT-010: the `#ifdef __linux__`-guarded include in
//!   `src/platform.c` is untouched — the matcher suppresses
//!   diagnostics inside `__linux__` branches
//!   (`plan.suppressed_by_guard`), while the rule-24 context fix
//!   adds the `__QNX__` branch to the same file as specified.
//! - Shim mode (§12.1.2): the partial-fix fixture matched under
//!   `FixStrategy::Shim` must yield shim-variant actions.
//!
//! The binary-level full-pipeline tests (real gcc/cmake builds) are
//! IT-PORT-001..010 in `crates/foundry-cli/tests/port.rs`, gated on
//! a host toolchain (NOT VERIFIED on hosts without gcc/cmake).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use foundry_port::detect::detect_build_systems;
use foundry_port::diagnostics::{DiagSeverity, PortDiagnostic};
use foundry_port::patch::{ApplyContext, FixEngine, PureRustFixEngine};
use foundry_port::rules::{match_diagnostics, FixAction};
use foundry_port::FixStrategy;

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn copy_fixture(rel: &str) -> tempfile::TempDir {
    fn copy_recursive(src: &Path, dst: &Path) {
        if src.is_dir() {
            std::fs::create_dir_all(dst).unwrap();
            for entry in std::fs::read_dir(src).unwrap() {
                let entry = entry.unwrap();
                copy_recursive(&entry.path(), &dst.join(entry.file_name()));
            }
        } else {
            if let Some(parent) = dst.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::copy(src, dst).unwrap();
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    copy_recursive(&fixtures_dir().join(rel), tmp.path());
    tmp
}

fn read(repo: &Path, rel: &str) -> String {
    std::fs::read_to_string(repo.join(rel)).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

fn line_of(repo: &Path, rel: &str, needle: &str) -> u32 {
    read(repo, rel)
        .lines()
        .position(|l| l.contains(needle))
        .map(|i| i as u32 + 1)
        .unwrap_or_else(|| panic!("{needle} not found in {rel}"))
}

fn diag(id: &mut u64, file: &str, line: u32, message: &str, symbol: Option<&str>) -> PortDiagnostic {
    *id += 1;
    PortDiagnostic {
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
        id: *id,
    }
}

/// One canned diagnostic per rule (manifest shapes) + context and
/// guarded-plant diagnostics.
fn fixture_diagnostics(repo: &Path) -> Vec<PortDiagnostic> {
    let (main, app, net, plat, cm) = ("src/main.c", "include/app.h", "src/net.c", "src/platform.c", "CMakeLists.txt");
    let mut id = 0u64;
    let mut v: Vec<PortDiagnostic> = Vec::new();
    let mut push = |file: &str, line: u32, msg: &str, sym: Option<&str>| {
        v.push(diag(&mut id, file, line, msg, sym));
    };
    let missing = |header: &str| -> String { format!("{header}: No such file or directory") };
    let not_declared = |sym: &str| format!("\u{2018}{sym}\u{2019} was not declared in this scope");

    // Linker rules (file "<linker>").
    push("<linker>", 0, "undefined reference to `socket'", Some("socket"));
    push("<linker>", 0, "library 'pthread' is unnecessary", None);
    push("<linker>", 0, "library 'rt' is unnecessary", None);
    push("<linker>", 0, "library 'dl' is unnecessary", None);
    // Rule 36 + 37 live in CMakeLists.txt.
    push(cm, line_of(repo, cm, "target_link_libraries"), "pkg-config flags: -lpthread -lrt", None);
    push(cm, 1, "CMAKE_SYSTEM_NAME not set", None);
    // Header rules in main.c (5,6,7,8,10,11,30) and app.h (12,25,26,27,28,29).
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
    for header in [
        "linux/futex.h",
        "linux/limits.h",
        "elf.h",
        "malloc.h",
        "features.h",
        "execinfo.h",
    ] {
        let msg = missing(header);
        push(app, line_of(repo, app, header), &msg, None);
    }
    // Not-declared API rules in main.c.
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
    // Sockopt rules in net.c.
    for sym in ["TCP_FASTOPEN", "TCP_INFO", "SO_REUSEPORT"] {
        let msg = not_declared(sym);
        push(net, line_of(repo, net, sym), &msg, None);
    }
    // Context rules: any diagnostic in the affected file triggers
    // the per-file scan (23 in app.h, 24 in platform.c).
    push(app, 1, "feature test macro handling", None);
    push(plat, 1, "platform init", None);
    // Guarded plant: epoll include inside #ifdef __linux__ in platform.c.
    let msg = missing("sys/epoll.h");
    push(plat, line_of(repo, plat, "sys/epoll.h"), &msg, None);
    v
}

fn applied_rule_ids(repo: &Path, diags: &[PortDiagnostic]) -> BTreeSet<u32> {
    let plan = match_diagnostics(diags, repo, FixStrategy::Patch);
    plan.items.iter().map(|i| i.rule_id).collect()
}

/// IT-PORT-001 (in-process): all 37 rules fire on the fixture.
#[test]
fn port_all_37_rules_fire() {
    let tmp = copy_fixture("linux-fixture-project");
    let repo = tmp.path();
    let diags = fixture_diagnostics(repo);
    let detection = detect_build_systems(repo);
    assert!(
        matches!(
            detection.primary.system,
            foundry_core::buildsys::BuildSystem::Cmake
        ),
        "fixture detection (IT-PORT-003 semantics): {:?}",
        detection.primary.system
    );
    let fired = applied_rule_ids(repo, &diags);
    let missing: Vec<u32> = (1..=37).filter(|r| !fired.contains(r)).collect();
    assert!(missing.is_empty(), "rules that did not fire: {missing:?}");
}

/// IT-PORT-002 + IT-PORT-010: patched landmarks + guard plant intact.
#[test]
fn port_patched_landmarks_and_guard() {
    let tmp = copy_fixture("linux-fixture-project");
    let repo = tmp.path();
    let diags = fixture_diagnostics(repo);
    let plan = match_diagnostics(&diags, repo, FixStrategy::Patch);
    let ctx = ApplyContext {
        strategy: FixStrategy::Patch,
        toolchain_config: None,
        detection: detect_build_systems(repo),
    };
    let report = PureRustFixEngine::new().apply(repo, &plan, &ctx);
    assert!(
        !report.applied.is_empty(),
        "patcher applied nothing; rejected: {:?}",
        report.rejected
    );

    let cmake = read(repo, "CMakeLists.txt");
    // Link-flag actions edit target_link_libraries lines (comments
    // mentioning the flags are not the patcher's business).
    let link_lines: Vec<&str> = cmake
        .lines()
        .filter(|l| l.contains("target_link_libraries"))
        .collect();
    assert!(!link_lines.is_empty(), "link line present:\n{cmake}");
    for line in &link_lines {
        for gone in ["-ldl", "-lpthread", "-lrt"] {
            assert!(!line.contains(gone), "link line must not keep {gone}: {line}");
        }
    }
    assert!(
        cmake.lines().any(|l| l.contains("target_link_libraries") && l.contains("socket")),
        "rule 1 added socket to the link line:\n{cmake}"
    );

    let main = read(repo, "src/main.c");
    for landmark in [
        "qnxcompat/epoll.h",
        "qnxcompat/eventfd.h",
        "qnxcompat/timerfd.h",
    ] {
        assert!(main.contains(landmark), "main.c must include {landmark}");
    }
    assert!(!main.contains("memfd_create("), "memfd replaced (rule 9)");
    assert!(main.contains("/dev/urandom"), "getrandom via /dev/urandom (rule 13)");
    assert!(!main.contains("accept4("), "accept4 replaced (rule 15)");
    assert!(!main.contains("pipe2("), "pipe2 replaced (rule 16)");

    let app = read(repo, "include/app.h");
    assert!(app.contains("_QNX_SOURCE"), "rule 23 defined _QNX_SOURCE");
    assert!(!app.contains("<malloc.h>"), "rule 27 replaced malloc.h");

    let plat = read(repo, "src/platform.c");
    // IT-PORT-010: the guarded include is untouched — diagnostics
    // inside __linux__ branches are suppressed by the matcher
    // (plan.suppressed_by_guard) rather than rewritten. The
    // rule-24 fix (add the __QNX__ branch) works as specified.
    assert!(
        plat.contains("#ifdef __linux__") && plat.contains("#include <sys/epoll.h>"),
        "guarded include retained verbatim:\n{plat}"
    );
    assert!(
        !plat.contains("qnxcompat/epoll.h"),
        "no header swap inside the guard:\n{plat}"
    );
    let guarded_ids: Vec<u64> = diags
        .iter()
        .filter(|d| d.file == "src/platform.c" && d.message.contains("sys/epoll.h"))
        .map(|d| d.id)
        .collect();
    assert_eq!(guarded_ids.len(), 1, "one guarded platform.c diagnostic");
    assert!(
        plan.suppressed_by_guard.contains(&guarded_ids[0]),
        "guarded diagnostic in suppressed_by_guard: {:?}",
        plan.suppressed_by_guard
    );
    assert!(plat.contains("__QNX__"), "rule 24 added the __QNX__ branch");

    let net = read(repo, "src/net.c");
    assert!(
        net.contains("TCP_FASTOPEN"),
        "sockopt call sites guarded, not deleted (rule 20)"
    );
}

/// Shim strategy (§12.1.2): partial-fix fixture yields shim actions.
#[test]
fn port_shim_strategy_on_partial_fixture() {
    let tmp = copy_fixture("partial-fix-fixture");
    let repo = tmp.path();
    let file = "src/shim-needed.c";
    let mut id = 0u64;
    let mut diags = Vec::new();
    for header in ["sys/epoll.h", "sys/eventfd.h", "sys/signalfd.h"] {
        diags.push(diag(
            &mut id,
            file,
            line_of(repo, file, header),
            &format!("{header}: No such file or directory"),
            None,
        ));
    }
    for sym in ["memfd_create", "getrandom", "accept4", "pipe2", "MSG_NOSIGNAL"] {
        diags.push(diag(
            &mut id,
            file,
            line_of(repo, file, sym),
            &format!("\u{2018}{sym}\u{2019} was not declared in this scope"),
            None,
        ));
    }
    let plan = match_diagnostics(&diags, repo, FixStrategy::Shim);
    let by_rule: std::collections::HashMap<u32, &FixAction> =
        plan.items.iter().map(|i| (i.rule_id, &i.action)).collect();
    for rule in [5, 6, 9, 13, 15, 16, 19] {
        assert!(
            matches!(by_rule.get(&rule), Some(FixAction::AddShimInclude { .. })),
            "rule {rule} must resolve to a shim include, got {:?}",
            by_rule.get(&rule)
        );
    }
    assert!(
        matches!(by_rule.get(&8), Some(FixAction::Manual { .. })),
        "rule 8 shim is manual guidance, got {:?}",
        by_rule.get(&8)
    );
}
