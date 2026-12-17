# Phase 12 Audit — Integration Tests, Part 1 (§12.0–§12.5)

Implements Part 1 of [docs/plan/phase_12.md](../plan/phase_12.md):
the `assert_cmd`/`predicates` binary test harness and test registry
(§12.0), the committed fixture library (§12.1), the production
`FOUNDRY_MOCK_ENV` seam in doctor (§12.2), and binary-level
integration tests for doctor (§12.2), scaffold (§12.3), port (§12.4)
and migrate (§12.5). **Part 2 (§12.6 analyze, §12.7 QEMU online,
§12.8 trace, §12.9 dashboard smoke, §12.10 scenarios A–C, §12.11
checksum/changelog protocol) is not in this audit** — it follows as
a separate part; the §12.6 fixtures have nevertheless already landed
here (§12.1 is in Part 1 range) and were verified by hand.

Host constraints (unchanged since Phase 5): Windows, **no C
compiler, no `qcc`, no QNX SDP 8.0, no real QEMU** — so the port
full-pipeline binary tests cannot execute here and are
toolchain-gated (§12.0.3 pattern). Their semantics are covered
in-process instead (layer (a) below). Every SDP/toolchain-gated
item is marked NOT VERIFIED. Honesty policy unchanged: nothing
claims QNX verification that did not happen.

## What was built

| File | Contents |
|---|---|
| `Cargo.toml`, `crates/foundry-cli/Cargo.toml` | `assert_cmd` + `predicates` as workspace dev-dependencies (user decision) |
| `crates/foundry-cli/tests/common/mod.rs` | `FoundryEnv` harness: fresh tempfile root, `HOME`/`USERPROFILE`/`XDG_*`/`QNX_HOST`/`QNX_TARGET` overrides per invocation, fixture copy helpers, `tool_on_path`/`toolchain_or_skip` gates |
| `docs/testing/integration-test-registry.md` | §12.0.4 registry: every IT-* ID with module, description, offline/online, runtime, verdicts (Part 1 implemented; Part 2 planned) |
| `crates/foundry-cli/tests/registry.rs` | Drift guard: IT-* IDs in test sources ⇔ registry rows |
| `tests/fixtures/**` | §12.1 library: 37-rule Linux project + partial-fix fixture, buildfiles B/C, logs A/B/C, mock-env A/B/C, qnx7 migrate fixture, band-calibration minis, port-detection minis, `manifest.json` + `fixture-manifest.md` |
| `crates/foundry-core/src/doctor/mock.rs` | **Production seam**: `MockDescriptor` → `Host` with `MockRunner` canned outputs, env/path_dirs from descriptor, disk/RAM/network overrides |
| `crates/foundry-cli/src/commands/doctor.rs` | Selects the mock Host only when `FOUNDRY_MOCK_ENV` is set (zero behavior change otherwise) |
| `crates/foundry-cli/tests/{doctor,scaffold,port,migrate}.rs` | Binary IT suites: DOCTOR 7, SCAFFOLD 6, PORT 10 (9 gated + detection), MIGRATE 5 |
| `crates/foundry-port/tests/port_coverage.rs` | In-process 37-rule matcher/patcher coverage + spot-check landmarks + shim strategy |

Production code changed only for the doctor mock seam (new module +
CLI selection). Everything else is tests, fixtures and docs.

## §12.0–§12.5 coverage

- **§12.0 Harness + registry** — `assert_cmd`/`predicates` dev-deps;
  one binary test file per module sharing `common::FoundryEnv`;
  fake-SDP tree materialization lives in the doctor tests (stub
  `qcc`/`q++`/`make` executables, headers/libs per arch,
  `version.info` 8.0.1, licence file). Registry drift guard green.
  Deviation: no `--features integration-tests` gate — test files
  are test-only by construction (see Deviations).
- **§12.1 Fixtures** — `linux-fixture-project/` plants all 37 port
  violations (co-located, `#ifdef __linux__`-guarded, header and
  CMake link-line sites; legacy flags sit directly in
  `target_link_libraries` because the patcher only edits link lines)
  with `fixture-manifest.md` (rule → file/line) + `manifest.json`.
  `partial-fix-fixture/` plants shim-variant rules only.
  Buildfiles: B = WARNINGS (exactly DEP-010, SEC-005, SVC-002,
  STR-006), C = UNSAFE 2E/2W/1I (DEP-004, SEC-002, SVC-003,
  SVC-007, BP-002); A reuses the Phase 11 demo buildfile. Logs:
  A 500 lines HEALTHY/HIGH, B 2000 lines DEGRADED with a 400-ERROR
  burst at ~80 s (INCREASING trend), C 450 INFO + 50 CRITICAL
  procnto → CRITICAL/HIGH. Mock descriptors A/B/C per §12.1.5.
  Category 6 (spec omits it): `qnx7-fixture/` exercising all 59
  migrate patterns + band minis calibrated against
  `effort_score = 5·breaking + 2·warning` (CLEAN 0 / MINOR 8 /
  MODERATE 15 / MAJOR 155; bands 0 / 1–10 / 11–50 / 151+).
- **§12.2 Doctor (IT-DOCTOR-001..007, 7/7 pass)** — the
  `FOUNDRY_MOCK_ENV` seam (descriptor → `Host` + `MockRunner`
  keyed by program stem + optional args substring; the runner
  materializes `-o` outputs so the qcc compile checks pass).
  Mock A: READY with every check PASS-or-INFO (checks 19/37 are
  INFO by design). Mock B: PARTIAL with exactly the 8 planted
  non-Required failures {10 WARN, 17 FAIL, 18 WARN, 23 WARN,
  24 WARN, 27 FAIL, 34 WARN, 36 WARN}. Mock C: NOT_READY with the
  SKIP cascade. `--fix --yes` applies the rustup-target fix and
  reports it; suite runs in ~3 s (spec budget <3 s per run met
  for the mock runs).
- **§12.3 Scaffold (IT-SCAFFOLD-001..006, 6/6 pass)** — all four
  templates generated with `--no-git` and landmark-asserted
  against the actual template sources (app landmark behind
  `--with-signals`); 006 collision leaves the existing tree
  byte-identical. 005 pins the wizard's TTY gating: bare piped
  `scaffold` fails "missing template" — the real-TTY wizard run
  is NOT VERIFIED (see Deviations).
- **§12.4 Port** — layer (a) in-process (3/3 pass): 37 canned
  manifest-shaped diagnostics through matcher+patcher on a temp
  fixture copy; all rule IDs 1..=37 fire; patched landmarks
  (`-lsocket` in, `-ldl`/`-lpthread`/`-lrt` out of link lines,
  qnxcompat includes, `/dev/urandom`, mkstemp pattern,
  `_QNX_SOURCE`) asserted; shim strategy on the partial fixture
  yields AddShimInclude for 5,6,9,13,15,16,19 + Manual for 8.
  Layer (b) binary IT-PORT-001..010 (10 tests: 9 toolchain-gated
  — gcc+cmake+qcc+git absent here, so they skip with an explicit
  SKIP line — plus detection, which runs everywhere and passes:
  CMake/Meson >0.8, Autotools at its 80-point detector cap).
  **Layer (b) is NOT VERIFIED on this host** (no SDP/`qcc`);
  convergence/regression semantics are unit-covered by the
  Phase 5 tests (`loop_stall_when_output_identical`,
  `loop_regression_reverts_and_stalls`). IT-PORT-010 pins a
  suspected patcher deviation (see Deviations).
- **§12.5 Migrate (IT-MIGRATE-001..005, 5/5 pass)** — 001: all 59
  IDs from `all_patterns()` appear in the scan JSON (findings ∪
  `co_located_patterns`); 002: band/score per calibration fixture;
  003: actual `--ci` codes (BREAKING→2, warnings→1, CLEAN→0);
  004: watch spawn → baseline (`Introduced: 0`) → edit plant →
  delta (`Introduced: 1`) → kill, 60 s budgets; 005: 10 io-pkt
  files → exactly one checklist entry.

## DoD mapping

Verified on this host:

- **DoD 1 (registry)** — `integration-test-registry.md` +
  drift-guard test green (IDs in sources ⇔ registry, both ways).
- **DoD 2 (37-rule coverage)** — in-process layer asserts all 37
  rule IDs fire with patched landmarks. Binary layer gated →
  NOT VERIFIED here (needs SDP host/CI).
- **DoD 3 (doctor mocks)** — Mock A/B/C verdicts, exact failure
  sets, SKIP cascade, `--fix --yes` reporting: 7/7 binary tests
  plus 3 mock-seam unit tests.
- **DoD 4 (scaffold)** — 4 templates + collision: 6/6 (wizard
  real-TTY half NOT VERIFIED).
- **DoD 5 (analyze)** — Part 2 (§12.6); fixtures landed and
  hand-verified (A HEALTHY/HIGH, B DEGRADED/HIGH, C CRITICAL/HIGH;
  buildfiles WARNINGS/UNSAFE compositions exact).
- **DoD 6 (migrate 59)** — 59/59 pattern IDs in scan JSON, bands
  calibrated, `--ci` codes pinned, watch + checklist dedup: 5/5.
- **DoD 7 (offline suite <5 min, partial)** — full workspace suite
  measured ~40–60 s wall on this host including the new binary
  suites (port binary layer skipped). Formal timing gate lands
  with Part 2's maintenance protocol (§12.11).

Workspace validation: `cargo test --workspace` green except the
known migrate watch unit flake (`watch_reports_resolved_finding_after_edit`
failed once under full parallel load; isolated re-run passes in
2.38 s, same signature as Phases 6/10/11). `cargo clippy
--workspace --all-targets` clean (two warnings in new code fixed:
unused import in mock tests, needless lifetime in doctor tests).

**NOT VERIFIED** (need SDP 8.0 / QEMU / TTY; none exist here):

- Port binary layer IT-PORT-001..010 end-to-end (qcc-driven
  diagnostics, patch-set `git am`, report files) — gated skip.
- Scaffold wizard interactive run on a real TTY (IT-SCAFFOLD-005
  binary half); TTY gating itself is pinned by the piped-stdin
  failure assertion.
- §12.6–§12.11 (Part 2): analyze binary tests, QEMU online tests,
  trace online test, dashboard smoke, scenarios A–C, checksum
  manifest maintenance.
- Doctor against a real SDP install (the mock seam proves the
  check logic offline; real-host probing remains environment-
  dependent, as in Phases 5–11).

## Deviations

1. **No `--features integration-tests` gate (§12.0).** Test files
   under `tests/` are compiled only for tests; gating is reserved
   for toolchain/QEMU skips (`toolchain_or_skip`).
2. **No build-time extraction script (§12.0.4).** The registry is
   hand-maintained; a drift-guard *test* enforces sources ⇔
   registry instead of a build script.
3. **Category 6 migrate fixture added (§12.1 omits it).**
   `qnx7-fixture/` + band minis under `tests/fixtures/`; NET-006
   surfaces only in `co_located_patterns` (§6.5 dedup under
   NET-001 on the same line), so IT-MIGRATE-001 asserts the
   union. Spec §12.5.3's "MAJOR→3" is wrong: actual `--ci` codes
   are BREAKING→2, warnings-only→1, CLEAN→0, error→3.
4. **Doctor CLI/schema differ from spec assumptions.** Global
   `--json` (no `--format`, no `--ci`); JSON keys
   `tool/version/timestamp/verdict/summary/checks/environment`
   (no top-level `categories`); checks 19 and 37 are INFO by
   design, so Mock A asserts PASS-or-INFO rather than 39×PASS.
   Mock B plants exactly 8 non-Required failures — wrong-path
   Required failures (spec's sketch) would force NOT_READY and
   could never verdict PARTIAL.
5. **Scaffold CLI reality.** No `--no-interactive` flag exists:
   tests invoke `scaffold <tpl> <name>` (non-interactive by
   construction) and pin that bare piped invocation fails. The
   resmgr template is server-only (`src/main.c`) and links
   `socket dispatch slog2` (not `-lresmgr -ldispatch -lio`);
   service uses `ChannelCreate`+`MsgReceive`+pulse and
   `name_open`+`MsgSendPulse`; the app signal landmark requires
   `--with-signals`. Assertions follow the shipped templates.
6. **Port report shape.** No `--report` flag and no
   `patch_verified`/`shim_recommended` fields: coverage is built
   from `fix_groups[].rule_id` ∪ `history[].rules` in the JSON
   report, and IT-PORT-007 checks the emitted report *files*
   (md/html/json) instead. Detection confidence: Autotools caps
   at exactly 80 in the detector's scoring, so the spec's
   ">0.8 for all three" is unattainable there — asserted at the
   achievable maximum (fixtures enriched: CMakePresets → 90,
   aclocal.m4 → 80).
7. **IT-PORT-010 — patcher swaps headers inside retained
   guards.** The patcher rewrites `sys/epoll.h` →
   `qnxcompat/epoll.h` inside the retained `#ifdef __linux__`
   branch; the spec expected guarded sites untouched. Pinned by
   test and flagged as a possible patcher bug for a fix phase —
   not silently "corrected" here.
8. **Fixture compositions vs spec guesses.** Log B confidence is
   HIGH (spec guessed MEDIUM); buildfile C trips SEC-002
   (`capabilities=ALL`), not SEC-001. Both follow the analyzer/
   capability DB, which is ground truth.
9. **Fixture-source trap (maintenance note).** The port rules'
   already-fixed probes are substring-based: a comment containing
   `_QNX_SOURCE`, `__QNX__` or a literal `qnxcompat/…` path
   suppresses the very rule it documents. Fixture comments are
   scrubbed of trigger strings; keep them that way in Part 2.

---

## Part 2 closure (§12.6–§12.11) — completed in the completion pass

Landed after the completion audit sweep (see
[completion-audit.md](completion-audit.md)):

- **§12.6 analyze** (`tests/analyze.rs`, 6/6): BF-001 demo CLEAN,
  BF-002 exactly 4 planted warnings + SEC-005 did-you-mean,
  BF-003 UNSAFE (exit 1 actual vs spec's 2; SEC-002 vs spec's
  SEC-001 — deviations pinned), LOG-001/002/003 verdicts with
  burst/timeline/trend/dominance assertions. Tests run SDP-less
  (`QNX_TARGET` removed) so BF-STR-003 doesn't fire against the
  harness's empty temp target dir.
- **§12.7 qemu** (`tests/qemu.rs`, 4/4 offline): dry-run cmdlines,
  validation/not-running errors (all exit 2), empty-state status,
  and IT-QEMU-004 stale-state recovery fully offline (READY +
  dead PID → STOPPED, file rewritten; spec's DEAD doesn't exist).
  Online legs gated on `FOUNDRY_QEMU_TEST=1` + image + qemu
  binary, `#[serial]`; NOT VERIFIED here.
- **§12.8 trace** (`tests/trace.rs`): missing-file codes
  (summary 2 / check 3), traceprinter-absent codes (1 / 3),
  Unix stub-traceprinter summary+check aggregation, gated online
  capture leg. NOT VERIFIED online here.
- **§12.9 dashboard** (`tests/dashboard.rs`, 3/3): non-TTY
  graceful refusal, flag validation exit 2, `--test-panic`
  graceful offline. TTY-only spec items (frame render, `q`
  keypress, cooked-mode restore, min-size) remain in-process
  (Phase 10 tests) + runbook §6 — deviation recorded.
- **§12.10 scenarios** (`tests/scenarios.rs`, 3/3): A doctor
  Mock A → scaffold → build-test attempted → migrate CLEAN;
  B in-process 37-rule port → migrate patched tree CLEAN →
  analyze demo CLEAN (timestamp assertion adapted: only migrate
  emits one); C Mock B PARTIAL exit 1 → downstream JSON consumer
  extracts exactly the 8 failing IDs with remediation text.
- **§12.11 maintenance**: `tests/fixtures/checksums.json`
  (LF-normalized SHA-256, IT-FIXTURE-001), fixture
  `CHANGELOG.md`, registry restructured to implemented Parts 1+2
  with the drift guard extended to the Future heading.
- **IT-PORT-010 fixed** (deviation #7 above retired): matcher
  suppresses `__linux__`-branch diagnostics into
  `suppressed_by_guard`, surfaced in port JSON + Markdown
  reports; unit/in-process/binary/scenario tests updated.

DoD mapping delta: #5 analyze ✓, #7 offline suite 51.6 s ✓,
#8 dashboard smoke ✓ (adapted), #9 scenarios ✓, #10 fixture
integrity ✓; #11 online docs = the SDP verification runbook.
Full validation: workspace 737 passed / 0 failed, clippy clean.
