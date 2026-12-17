# Changelog

All notable changes to QNX Foundry are documented here.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- `foundry doctor` (Phase 2): 39 checks in 9 groups, three verdicts with
  exit codes 0/1/2, `--json` output for CI, `--offline`, and `--fix` for
  the repairs that can be automated (PATH line, rustup targets and
  components) with a backup before any profile edit. Check details name
  what is wrong and the exact command to fix it.
- Doctor skips dependants instead of repeating failures: a machine with no
  QNX shows 4 failures and 17 skips, not 21 errors.
- CI job `doctor` runs the command on Linux, asserts exit code 2, and
  validates the JSON shape.

#### Phases 3–12 (feature completion + integration tests)

- `foundry scaffold` (Phase 3): `app`, `resmgr`, `service`, `port`
  templates × CMake/Make; TTY-gated wizard; `--with-signals`,
  `--no-git`, honest `--build-test` reporting.
- `libqnxcompat` (Phase 4): C11 headers for epoll/eventfd/timerfd/
  memfd plus api/sched/misc shims (`libqnxcompat/include/qnxcompat/`).
  Compilation is SDP-gated (see runbook).
- `foundry port` (Phase 5): build-system detection, `qcc` build
  loop, 37-rule fix database (linker/header/API/sockopt/define/
  build-system), AST-token patcher, patch/shim strategies,
  convergence+regression handling, markdown/html/json reports,
  `[qnx-port]` git patch sets and PR descriptions.
- `foundry migrate` (Phase 6): 59 QNX 7.x→8.0 patterns, effort
  score/bands, `--ci` (0/1/2/3), `--watch` session deltas,
  `--checklist` dedup, terminal/markdown/html/json reports.
- `foundry analyze` (Phase 7): buildfile linter
  (CLEAN/WARNINGS/UNSAFE; capability audit, startup order) and
  slog2 log analyzer (HEALTHY/DEGRADED/CRITICAL; bursts, trends,
  per-component histograms).
- `foundry qemu` (Phase 8): boot/deploy/test/shell/status/stop
  lifecycle, per-instance state files, port allocation, SSH/SCP
  execution restricted to localhost guests.
- `foundry trace` (Phase 9): capture from a guest, `traceprinter`
  decoding, statistical summary, TC-001..006 anomaly checks.
- `foundry dashboard` (Phase 10): ratatui TUI — doctor, QEMU,
  port-job and build panels, themes, keyboard action bar,
  panic-safe terminal restore.
- Demo workloads (Phase 11): hello-qnx (slogger2), resmgr
  server+client, tracelogger workload, and a QNX 8 buildfile that
  lints CLEAN; the flawed QNX 7 sample stays pinned UNSAFE.
- Integration tests (Phase 12): `assert_cmd`/`predicates` binary
  harness (`crates/foundry-cli/tests/common`), committed fixture
  library with SHA-256 integrity manifest
  (`tests/fixtures/checksums.json`, IT-FIXTURE-001), production
  `FOUNDRY_MOCK_ENV` doctor seam, and IT suites for doctor,
  scaffold, port, migrate, analyze, qemu, trace, dashboard plus
  end-to-end scenarios (registry:
  `docs/testing/integration-test-registry.md`).
- Guard-aware porting fix (IT-PORT-010): diagnostics inside
  `__linux__`-only branches are suppressed by the matcher and
  recorded in the report (`suppressed_by_guard`) instead of
  being rewritten; feature guards still patch normally.
- Hermetic state override: `FOUNDRY_STATE_DIR` keeps qemu/trace
  state inside test temp dirs; migrate watch test synchronized
  deterministically (retires the parallel-load flake).

#### Phase 13 documentation

- README rewritten for the nine real commands (verified quick
  start); `docs/RULES.md` (all 37 rules + how to add
  one); `docs/CODELAB.md` (port spdlog to QNX 8.0, SDP steps
  marked); `docs/testing/sdp-verification-runbook.md`;
  `docs/architecture/completion-audit.md` (phase-by-phase status).
- Professional-docs pass: spec-shaped README (hero, problem
  statement, feature matrix, generated command reference, Mermaid
  architecture, honest tech-stack rationale), new
  `docs/ARCHITECTURE.md`, expanded `docs/RULES.md` (37 before/after
  fixes) and full 7-step `docs/CODELAB.md`.
- Living documentation: `scripts/generate-docs.py` generates the
  README command reference, rules summary + coverage matrix, and
  config key table from `--help`/`rules.rs`/registry; `docs_drift`
  tests and a CI `living-docs` job fail on staleness.
- Hero demo GIF `assets/gif/demo.gif` rendered from real CLI output
  (`scripts/make-demo-gif.py`); tag-triggered release workflow
  (`.github/workflows/release.yml`) publishing checksummed Linux
  binaries; CONTRIBUTING rewritten (Code of Conduct linked).

#### Phase 16 post-submission hardening

- Triage + regression contract (`docs/validation/triage.md`):
  visibility×severity ordering of known gaps; every misfire fix
  ships with a Tier 0 test; suite grew 739 → 779 tests.
- Porter trials (§16.1): offline in-process harness
  (`crates/foundry-port/examples/validate_library.rs`) run over
  spdlog, libuv, nlohmann/json, Abseil, Mosquitto with committed
  reports + patch inspection (`docs/validation/`). Eight misfire
  repairs (header-only detection in subdir CMake trees, rule 14
  mask argument, link-flag dedup, Unicode-quote diagnostics,
  declaration-site guard, `#elif` insertion point, guarded-include
  probe, symbol-on-directive suppression). Rule DB stays at 37;
  qcc/QEMU stages are runbook §8 (SKIP-labeled, never faked).
- libqnxcompat runtime suite (§16.2): `libqnxcompat/tests-runtime/`
  — 6 programs, 78 assertion sites, PASS/FAIL/SKIP protocol;
  authored + inspection-checked, execution SDP-gated (runbook §9).
- Dashboard (§16.3): poller-lifecycle freshness (no false STALE),
  interval/4 start staggering, same-tick resize + minimum-size
  message, modal Tab-to-buttons with inline per-keystroke
  validation and Enter-on-Cancel dismiss, resize-preserved modal
  state, poller-precomputed render strings, `--perf` frame stats.
- Edge hardening (§16.4): `port --build-system` + `--local`,
  `#ifndef __QNX__` exemption, clean-verdict messaging, clone
  2s/4s/8s backoff with transient/permanent split, corrupt state
  files read as DEAD (QEMU store + dashboard job panel), SCP
  post-transfer size verification with bounded retries (auth
  failures never retried), migrate binary heuristic +
  `follow_links(false)` default with `--follow-links`, macOS
  doctor HVF probe (`kern.hv_support`), macOS CI job and
  ad-hoc-codesigned release builds.
- Performance (§16.5): baselines in `docs/PERFORMANCE.md` (doctor
  0.48 s, migrate 50k lines 0.22 s, logs 50k 0.11 s — debug
  profile, targets met 10–45×); streaming slog2 parser,
  10,000-event burst dominant-pattern cap, Engine B pattern
  pre-filter. Rayon assessed and not adopted (already parallel;
  no measured need).
- Docs (§16.6): README PARTIAL-doctor expected-output block
  (captured from the Mock B harness), known-limitations
  collapsible, libuv trial callout, copy-safety sweep; live
  migration-watch GIF (`assets/gif/watch.gif`,
  `scripts/make-watch-gif.py`); libuv/dashboard GIF shot-lists
  gated to SDP/TTY hosts (`docs/validation/gif-shotlists.md`).

#### Phase 1 core services

- Phase 1 core services in `foundry-core`:
  - configuration with four layers (defaults, TOML file, `FOUNDRY_*`
    environment variables, command line flags), `~`/`$VAR` path expansion,
    and validation with actionable messages;
  - `qcc` wrapper: target flag per architecture, removal of redundant
    QNX libs, diagnostics parsing, build results, stalled-loop detection;
  - QEMU manager: state files per named instance, free-port choice,
    boot wait with backoff, graceful then forced shutdown;
  - SSH/SCP executor restricted to localhost guests, with retry rules
    (connection failures retried, command failures not);
  - git service: clone, branch, stage, commit, patch set, PR description;
  - report renderer: one data model, four outputs (terminal, Markdown,
    HTML, JSON) with severity grouping and a single verdict;
  - build-system detection and QNX build plans (CMake, Meson, Autotools,
    Make, direct `qcc`).
- `foundry config init|show|validate`, plus global `--json`, `--quiet`,
  `--config`, `-v`, and `--arch` flags.
- 141 unit tests (139 in `foundry-core`) that need no QNX environment:
  fake process runner, fake VM backend, temporary git repositories.
- Phase 1 audit fixes after reading `docs/plan/phase_1.md` again:
  - `Runner::run_streaming` and `Toolchain::build_streaming` send output
    lines to a sink while the compiler runs (spec 1.2.3 step 3);
  - `Toolchain::from_config` checks `qnx.host_dir`, `qnx.target_dir` and
    `host_dir/usr/bin/qcc` with a message that names the expected path;
  - QEMU stop asks the guest to shut down first (`GuestControl`,
    `QemuManager::with_guest`) and waits 5s after the forced kill;
  - git clone checks the URL, builds a `workspaces/<repo>-<stamp>` path,
    and detects the default branch instead of assuming `main`;
  - `Report::render_human_verbose` expands every location on `--verbose`.
- `docs/architecture/phase1-audit.md`: every 1.1–1.8 item with its proof,
  the three blocked lines, and the six deviations with reasons.

#### Phase 0 bootstrap

- Phase 0 bootstrap: Rust workspace skeleton (6 crates: `foundry-cli`,
  `foundry-core`, `foundry-port`, `foundry-analyze`, `foundry-migrate`,
  `foundry-dashboard`), Apache-2.0 licence, C11 `libqnxcompat` skeleton,
  workload/template/test-fixture placeholders, GitHub Actions CI
  (format, clippy, debug/release build, test, docs, audit), contributor
  files (README, CONTRIBUTING, CODE_OF_CONDUCT, SECURITY, CHANGELOG),
  and `docs/dev-environment.md`.
- No features yet. Every subcommand is a stub that reports its phase.
