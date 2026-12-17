//! Phase 11 demo-workload structural tests (spec 11.0-11.4).
//!
//! This host has no C compiler, qcc, mkifs, or QEMU, so the demo
//! C sources and Makefiles cannot be compiled or run here. These
//! tests pin the *contract* the spec defines — flag sets,
//! architecture selection, source structure/API usage, scaffold
//! alignment, and the buildfile's CLEAN lint verdict — so the
//! artifacts are verified as far as headless checking allows.
//! Runtime DoD items are recorded NOT VERIFIED in
//! docs/architecture/phase11-audit.md.

use std::path::PathBuf;

fn demo_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo")
}

fn read(rel: &str) -> String {
    let path = demo_dir().join(rel);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("reading {}: {err}", path.display()))
}

/// Asserts `haystack` contains `needle` with a useful message.
fn has(haystack: &str, needle: &str, ctx: &str) {
    assert!(
        haystack.contains(needle),
        "{ctx}: expected to find {needle:?}"
    );
}

/// Asserts `first` occurs before `second` in `haystack`.
fn ordered(haystack: &str, first: &str, second: &str, ctx: &str) {
    let a = haystack
        .find(first)
        .unwrap_or_else(|| panic!("{ctx}: {first:?} not found"));
    let b = haystack
        .find(second)
        .unwrap_or_else(|| panic!("{ctx}: {second:?} not found"));
    assert!(
        a < b,
        "{ctx}: {first:?} (at {a}) must precede {second:?} (at {b})"
    );
}

// ---------------------------------------------------------------------
// §11.0 shared build infrastructure
// ---------------------------------------------------------------------

#[test]
fn top_level_makefile_builds_all_workloads() {
    let top = read("Makefile");
    has(&top, "hello-qnx", "top-level Makefile workload list");
    has(&top, "resmgr", "top-level Makefile workload list");
    has(&top, "trace-wl", "top-level Makefile workload list");
    has(&top, "?= x86_64", "top-level Makefile ARCH default");
    has(&top, "demo build: all workloads OK", "combined verdict line");
    has(&top, "clean:", "top-level clean target");
    has(&top, "install:", "top-level install target");
    has(&top, "DESTDIR", "top-level install DESTDIR");
}

#[test]
fn per_workload_makefiles_share_the_qcc_contract() {
    for (dir, libs) in [
        ("hello-qnx", &["-lslog2"][..]),
        ("resmgr", &["-lresmgr", "-ldispatch", "-lio"][..]),
        ("trace-wl", &[][..]),
    ] {
        let mk = read(&format!("{dir}/Makefile"));
        let ctx = format!("{dir}/Makefile");
        has(&mk, "$(QNX_HOST)/usr/bin/qcc", &ctx);
        has(&mk, "?= x86_64", &ctx);
        has(&mk, "-Vgcc_ntox86_64", &ctx);
        has(&mk, "-Vgcc_ntoaarch64le", &ctx);
        has(&mk, "aarch64le", &ctx);
        has(&mk, "-Wall -Wextra", &ctx);
        has(&mk, "-g", &ctx);
        has(&mk, "-O0", &ctx);
        has(&mk, "-D_QNX_SOURCE", &ctx);
        has(&mk, "-I$(QNX_TARGET)/usr/include", &ctx);
        has(&mk, "-L$(QNX_TARGET)/$(LIBARCH)/lib", &ctx);
        has(&mk, "-L$(QNX_TARGET)/$(LIBARCH)/usr/lib", &ctx);
        has(&mk, "bin/$(ARCH)", &ctx);
        has(&mk, "clean:", &ctx);
        has(&mk, "install:", &ctx);
        has(&mk, "DESTDIR", &ctx);
        // QNX has no separate pthread/rt libraries (spec 11.0).
        // Comment lines may *mention* the flags to explain their
        // absence, so only non-comment lines are checked.
        let code: String = mk
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!code.contains("-lpthread"), "{ctx}: no -lpthread on QNX");
        assert!(!code.contains("-lrt"), "{ctx}: no -lrt on QNX");
        for lib in libs {
            has(&mk, lib, &ctx);
        }
    }
    // The tracelogger workload links nothing beyond libc.
    let trace_mk = read("trace-wl/Makefile");
    assert!(
        !trace_mk.contains("-lslog2") && !trace_mk.contains("-lresmgr"),
        "trace-wl must not link workload libraries"
    );
}

// ---------------------------------------------------------------------
// §11.1 Workload 1 - hello-qnx (slogger2 demo)
// ---------------------------------------------------------------------

#[test]
fn hello_qnx_registers_and_logs_per_spec() {
    let src = read("hello-qnx/hello-qnx.c");
    let ctx = "hello-qnx.c";
    // Registration config: named set, 2 buffers x 1 page (spec 11.1).
    has(&src, "\"hello-qnx\"", ctx);
    has(&src, "num_buffers", ctx);
    assert_eq!(src.matches("num_pages").count(), 2, "{ctx}: two buffer entries");
    has(&src, "num_pages   = 1", ctx);
    has(&src, "slog2_register(&buffer_config, &buffer_set, 0)", ctx);
    // Handle extraction by array indexing (spec 11.1).
    has(&src, "buffer_set.buffer_handles[0]", ctx);
    has(&src, "buffer_set.buffer_handles[1]", ctx);
    // Spec sequence: register -> handles -> severities -> sysinfo -> reset.
    ordered(&src, "slog2_register(", "buffer_handles[0]", ctx);
    ordered(&src, "SLOG2_NOTICE", "SLOG2_WARNING", ctx);
    ordered(&src, "SLOG2_DEBUG1", "_SC_NPROCESSORS_ONLN", ctx);
    // Final cleanup slog2_reset() comes after the sysinfo calls
    // (earlier occurrences are failure-path cleanups).
    let qtime = src.find("SYSPAGE_ENTRY(qtime)->cycles_per_sec").unwrap();
    let last_reset = src.rfind("slog2_reset()").unwrap();
    assert!(qtime < last_reset, "{ctx}: final slog2_reset must follow sysinfo");
    // Verbatim spec messages.
    has(&src, "Hello from QNX 8.0 — slogger2 registration successful", ctx);
    has(&src, "example warning message", ctx);
    has(&src, "example error message", ctx);
    has(&src, "only visible when slog2info verbosity", ctx);
    has(&src, "procnto-smp-instr", ctx);
    has(&src, "pidin info", ctx);
    // Exit-code contract + ENOMEM diagnostics (spec 11.1).
    has(&src, "ENOMEM", ctx);
    has(&src, "is slogger2 running?", ctx);
    has(&src, "Check your buildfile.", ctx);
    has(&src, "return 1;", ctx);
    has(&src, "return 0;", ctx);
}

#[test]
fn hello_qnx_histogram_accounting_matches_spec() {
    // `foundry analyze logs` on this program's output must show
    // NOTICE 1 / INFO 4 / WARNING 1 / ERROR 1 / DEBUG1 1 (spec
    // 11.1): count the slog2f severity literals in the source.
    // (SLOG2_DEBUG1 also appears once as the set verbosity level.)
    let src = read("hello-qnx/hello-qnx.c");
    assert_eq!(src.matches("SLOG2_NOTICE").count(), 1, "NOTICE count");
    assert_eq!(src.matches("SLOG2_INFO").count(), 4, "INFO count");
    assert_eq!(src.matches("SLOG2_WARNING").count(), 1, "WARNING count");
    assert_eq!(src.matches("SLOG2_ERROR").count(), 1, "ERROR count");
    assert_eq!(
        src.matches("SLOG2_DEBUG1").count(),
        2,
        "DEBUG1 count (1 config + 1 message)"
    );
    assert_eq!(src.matches("slog2f(").count(), 8, "total slog2f messages");
}

// ---------------------------------------------------------------------
// §11.2 Workload 2 - resource manager (server + client)
// ---------------------------------------------------------------------

/// Positions of `markers` in `src`, asserting presence + order.
/// Uses the *last* occurrence: both files mention several
/// markers in comments (and in early error paths) before the
/// main-line call site whose order is being aligned.
fn marker_positions(src: &str, markers: &[&str], ctx: &str) -> Vec<usize> {
    let mut positions = Vec::with_capacity(markers.len());
    for marker in markers {
        positions.push(
            src.rfind(marker)
                .unwrap_or_else(|| panic!("{ctx}: marker {marker:?} not found")),
        );
    }
    for pair in positions.windows(2) {
        assert!(
            pair[0] < pair[1],
            "{ctx}: markers out of order: {positions:?}"
        );
    }
    positions
}

#[test]
fn resmgr_server_aligns_with_scaffold_template() {
    // The demo server must follow the scaffold resmgr template's
    // layer ordering (spec 11.2 DoD): compare the marker sequence
    // in the template source and the demo server.
    let markers = [
        "dispatch_create(",
        "iofunc_func_init(_RESMGR_CONNECT_NFUNCS",
        "iofunc_attr_init(",
        "resmgr_attach(dpp",
        "dispatch_context_alloc(",
        "dispatch_block(",
        "dispatch_handler(",
        "resmgr_detach(dpp",
        "dispatch_destroy(",
    ];
    let template_path = demo_dir().join("../templates/resmgr/src-main.c");
    let template = std::fs::read_to_string(&template_path)
        .unwrap_or_else(|err| panic!("reading {}: {err}", template_path.display()));
    let server = read("resmgr/server.c");
    let t_pos = marker_positions(&template, &markers, "templates/resmgr/src-main.c");
    let s_pos = marker_positions(&server, &markers, "resmgr/server.c");
    assert_eq!(t_pos.len(), s_pos.len());
    // Layer 1: slog2 registration precedes dispatch_create in the demo.
    ordered(
        &server,
        "slog2_register(&buffer_config",
        "dispatch_create(DISPATCH_CONTEXT_ALLOC)",
        "server.c",
    );
    // Device contract.
    has(&server, "\"/dev/foundry-demo\"", "server.c device path");
    has(&server, "S_IFCHR | 0666", "server.c device mode");
    has(&server, "status=OK, reads=%lu, writes=%lu", "server.c read format");
    has(&server, "\"RESET\"", "server.c RESET command");
    has(&server, "buffer_handles[0]", "server.c slog2 handle");
    // Clean shutdown pieces.
    has(&server, "sigaction(SIGTERM", "server.c SIGTERM handler");
    has(&server, "slog2_reset()", "server.c slog2 cleanup");
    // --daemonize: double-fork + setsid after attach.
    has(&server, "\"--daemonize\"", "server.c daemonize flag");
    has(&server, "setsid()", "server.c daemonize setsid");
    assert!(server.matches("fork()").count() >= 2, "server.c double fork");
}

#[test]
fn resmgr_client_runs_the_seven_spec_tests() {
    let client = read("resmgr/client.c");
    let ctx = "resmgr/client.c";
    // All seven tests, in order.
    ordered(&client, "report(1,", "report(2,", ctx);
    ordered(&client, "report(2,", "report(3,", ctx);
    ordered(&client, "report(3,", "report(4,", ctx);
    ordered(&client, "report(4,", "report(5,", ctx);
    ordered(&client, "report(5,", "report(6,", ctx);
    ordered(&client, "report(6,", "report(7,", ctx);
    // Counter expectations (spec 11.2 client sequence).
    assert!(
        client.matches("reads=1, writes=0,").count() >= 2,
        "{ctx}: initial-read and post-RESET expectations"
    );
    has(&client, "reads=2, writes=1,", ctx);
    has(&client, "RESET\\n", ctx);
    has(&client, "hello from client\\n", ctx);
    // Best-effort devctl with ENOTTY tolerance.
    has(&client, "DCMD_CHR_GETOFLAGS", ctx);
    has(&client, "ENOTTY", ctx);
    // Summary + exit contract.
    has(&client, "%d/7 tests passed", ctx);
    has(&client, "EXIT_SUCCESS", ctx);
    has(&client, "/dev/foundry-demo", ctx);
}

// ---------------------------------------------------------------------
// §11.3 Workload 3 - tracelogger workload
// ---------------------------------------------------------------------

#[test]
fn trace_workload_has_four_spec_workers() {
    let src = read("trace-wl/trace-wl.c");
    let ctx = "trace-wl.c";
    // Identity + lifetime.
    has(&src, "\"foundry-trace-wl\"", ctx);
    has(&src, "DEFAULT_DURATION_S 15", ctx);
    has(&src, "should_stop", ctx);
    // Thread 1: yielding spinner.
    has(&src, "yield_spinner", ctx);
    has(&src, "sched_yield()", ctx);
    has(&src, "SLOG2_DEBUG1", ctx);
    // Thread 2: allocator pattern (128 blocks of 1024 bytes).
    has(&src, "allocator", ctx);
    assert!(src.matches("malloc(1024)").count() >= 1, "{ctx}: 1024-byte blocks");
    has(&src, "for (i = 0; i < 128; i++)", ctx);
    // Thread 3: pulse pair with the deliberate 2 s pause at 5 s.
    has(&src, "ChannelCreate(0)", ctx);
    has(&src, "MsgSendPulse(", ctx);
    has(&src, "MsgReceivePulse(", ctx);
    has(&src, "PULSE_PAUSE_AT_S    5", ctx);
    has(&src, "PULSE_PAUSE_LEN_S   2", ctx);
    has(&src, "nanosleep(&pause_ts, NULL)", ctx);
    // Thread 4: SIGEV_PULSE timer 1000 Hz -> 100 Hz at 10 s.
    has(&src, "timer_create(CLOCK_MONOTONIC", ctx);
    has(&src, "SIGEV_PULSE", ctx);
    has(&src, "1000000L", ctx);
    has(&src, "10000000L", ctx);
    has(&src, "TIMER_SLOW_AT_S     10", ctx);
    has(&src, "sum_squares_1_to_100", ctx);
    // Cleanup order: timer_delete before ChannelDestroy (thread 4).
    let timer_delete = src.rfind("timer_delete(tid)").unwrap();
    let last_destroy = src.rfind("ChannelDestroy(chid)").unwrap();
    assert!(
        timer_delete < last_destroy,
        "{ctx}: timer_delete must precede the final ChannelDestroy"
    );
    assert!(src.matches("timer_delete").count() >= 2, "{ctx}: settime-fail path and cleanup both delete");
    // Controller: per-second summaries, joins, inter-workload wait.
    has(&src, "pthread_create(&threads[i]", ctx);
    has(&src, "pthread_join(threads[i], NULL)", ctx);
    has(&src, "foundry-demo resmgr", ctx);
    has(&src, "buffer_handles[0]", ctx);
    has(&src, "slog2_reset()", ctx);
}

// ---------------------------------------------------------------------
// §11.4 demo buildfile - must lint CLEAN
// ---------------------------------------------------------------------

#[test]
fn demo_buildfile_lints_clean() {
    use foundry_analyze::capabilities::CapabilitiesDb;
    use foundry_analyze::engine::run_rules;
    use foundry_analyze::parser::parse_buildfile;
    use foundry_analyze::rules::{RuleContext, ServicesProfile};

    let path = demo_dir().join("foundry-demo.buildfile");
    let outcome = parse_buildfile(&path).unwrap();
    assert!(
        outcome.errors.is_empty(),
        "parse errors: {:?}",
        outcome.errors
    );
    let db = CapabilitiesDb::builtin();
    let ctx = RuleContext::new(
        ServicesProfile::Standard,
        path.display().to_string(),
    );
    let findings = run_rules(&outcome.root, &db, &ctx);
    assert!(
        findings.is_empty(),
        "demo buildfile must be CLEAN (0 errors/warnings/infos), got: {:?}",
        findings
            .iter()
            .map(|f| (f.rule_id, f.severity))
            .collect::<Vec<_>>()
    );

    // Spec contents (11.4): instrumented procnto, explicit
    // slogger2 sizing, tracelogger present but not auto-started.
    let text = read("foundry-demo.buildfile");
    has(&text, "procnto-smp-instr", "buildfile procnto");
    has(&text, "slogger2 -b 2048", "buildfile slogger2 sizing");
    has(&text, "usr/bin/tracelogger", "buildfile tracelogger entry");
    has(&text, "abilities=slog2_write", "buildfile slogger2 ability");
    has(&text, "waitfor /dev/socket", "buildfile socket wait");
}

#[test]
fn flawed_qnx7_sample_still_lints_dirty() {
    // Regression guard: the intentionally flawed QNX 7 sample is
    // untouched by Phase 11 and still reports errors (incl. the
    // BF-DEP-004 non-instrumented procnto our demo file avoids).
    use foundry_analyze::abt::LintSeverity;
    use foundry_analyze::capabilities::CapabilitiesDb;
    use foundry_analyze::engine::run_rules;
    use foundry_analyze::parser::parse_buildfile;
    use foundry_analyze::rules::{RuleContext, ServicesProfile};

    let path = demo_dir().join("demo.buildfile");
    let outcome = parse_buildfile(&path).unwrap();
    let db = CapabilitiesDb::builtin();
    let ctx = RuleContext::new(
        ServicesProfile::Standard,
        path.display().to_string(),
    );
    let findings = run_rules(&outcome.root, &db, &ctx);
    assert!(
        findings.iter().any(|f| f.severity == LintSeverity::Error),
        "flawed sample must keep ERROR findings"
    );
    assert!(
        findings.iter().any(|f| f.rule_id == "BF-DEP-004"),
        "flawed sample must keep BF-DEP-004"
    );
}
