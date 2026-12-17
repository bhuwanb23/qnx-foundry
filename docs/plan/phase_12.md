# Phase 12 — Integration Testing

## Overview

Integration testing for QNX Foundry is not unit testing. It is end-to-end proof that every module, when invoked as a real binary against real or realistically mocked inputs, produces the exact outputs the system promises. This phase is what transforms a collection of well-architected modules into a *verified* platform. Because QNX Foundry's value proposition is reliability under hostile conditions — broken Linux projects, partial host setups, flaky QEMU boots — the test suite must itself be hostile, adversarial, and exhaustive.

The test suite runs in two regimes: **offline** (no QEMU, no network, no QNX SDP required) and **online** (full SDP + QEMU available). Every CI gate uses offline mode. Online mode is run manually or on a dedicated hardware runner. The offline/online split is not a compromise — it is a deliberate architectural decision that makes the suite runnable by any contributor on any host machine.

---

## Sub-Phase 12.0 — Test Infrastructure Design

### 12.0.1 — The Harness Model

The integration test harness is built on `assert_cmd` + `predicates` + `tempfile`, already in the workspace dependency set. Every test follows a strict three-part structure:

**Arrange:** A fresh temporary directory is created via `tempfile`. The necessary fixture files are copied or generated into it. Environment variables are set to override configuration discovery paths. A `FoundryEnv` test context struct holds all paths and injected overrides for the duration of the test.

**Act:** The binary under test is invoked via `assert_cmd::Command::cargo_bin()`, with carefully constructed arguments and environment. Standard output and standard error are captured in full. Exit code is captured.

**Assert:** Exit code, stdout content, stderr content, generated file structure, and downstream state files are all verified. Assertions use predicate combinators for structured checks rather than raw string matching where possible.

No test ever mutates the user's real home directory, real XDG state dir, or real QNX SDP installation. The `HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME`, and `QNX_HOST`/`QNX_TARGET` environment variables are overridden on every test invocation to point into the test's temp directory.

### 12.0.2 — Test Binary Compilation Strategy

All integration tests are compiled as a single test binary in the workspace. This avoids re-linking overhead across individual test modules. The binary is feature-gated: `--features integration-tests` enables fixtures and test helpers that are not compiled into the release binary. This keeps the release binary clean.

Each test module corresponds to exactly one Foundry module: doctor tests, scaffold tests, port tests, qemu tests, migrate tests, analyze tests, trace tests, dashboard tests (smoke only). Each module is independently runnable with `cargo test --test <module>`.

### 12.0.3 — Test Parallelism and Isolation

All offline tests are fully parallel-safe by virtue of temp directory isolation. Each test gets its own temp dir, its own state dir, its own job dir. No global mutable state is shared.

The one exception is QEMU lifecycle tests, which are marked `#[serial]` via the `serial_test` crate because they bind real host ports and manage real processes. QEMU tests are gated behind `--features qemu-tests` and skipped unless a `FOUNDRY_QEMU_TEST=1` environment variable is set.

### 12.0.4 — The Test Registry

A test registry document (Markdown, human-readable) enumerates every integration test by ID, module, description, offline/online classification, estimated runtime, and expected verdicts. This serves dual purpose: internal tracking and Devpost/codelab evidence of rigor. Test IDs follow the pattern `IT-<MODULE>-<NNN>` (e.g., `IT-DOCTOR-001`, `IT-PORT-023`).

The registry is generated semi-automatically: each test is annotated with a structured doc-comment containing its ID, description, and classification, and a build-time script extracts these into the registry document.

---

## Sub-Phase 12.1 — Fixture Library

The fixture library is a directory tree committed to the repository. It contains all static inputs needed by the integration suite. It is designed to be exhaustive, adversarial, and self-documenting.

### 12.1.1 — Fixture Category 1: Broken Linux Project (`linux-fixture-project`)

This is the centrepiece fixture. It is a synthetic but realistic C/C++ project that deliberately contains all 37 portability violations from the fix database. It is not a toy: it has a real `CMakeLists.txt`, a real directory structure with headers and source files, and it compiles cleanly on Linux with GCC.

**Design constraints for the fixture:**
- Every one of the 37 rules must trigger at least once.
- Some rules must trigger multiple times in different files to verify deduplication and per-file application.
- Some violations are co-located (same file, adjacent lines) to verify that the patcher handles overlapping edits without corruption.
- Some violations are inside `#ifdef __linux__` guards that must *not* be touched (verifying the guard-awareness of the patcher).
- Some violations are in header files, some in source files, some in `CMakeLists.txt` itself — verifying that the build-system-level rules (Rule 35, 36, 37: `-ldl -lpthread -lrt` strip, pkg-config strip, `CMAKE_SYSTEM_NAME` injection) are exercised.
- The project has a `CMakeLists.txt` that uses `find_package(Threads REQUIRED)`, `pkg_check_modules(OPENSSL openssl)`, and direct `-ldl` injection so the CMake rules fire.

**Rule coverage mapping:** A companion fixture-manifest document maps each of the 37 rule IDs to the specific file and approximate location where the violation is planted. This manifest is used by the test assertions to verify that each rule fired, not just that the build eventually succeeded.

**Fixture versioning:** The fixture is versioned alongside the rule database. When a new rule is added in a future phase, the fixture is updated to include a corresponding violation. The fixture version is encoded in a manifest at the root of the fixture directory.

### 12.1.2 — Fixture Category 2: Partial-Fix Project (`partial-fix-fixture`)

A second synthetic project where only a subset of violations exist — specifically, violations that the current rule set cannot fix automatically (the ones that produce `shim` strategy entries rather than `patch` entries). This fixture tests that the porter correctly identifies unfixable issues, generates the correct libqnxcompat linking advice, and reports them in the patch output without crashing or producing an incomplete report.

### 12.1.3 — Fixture Category 3: Sample QNX Buildfiles

Three buildfiles of increasing complexity:

**Buildfile A (CLEAN):** The demo buildfile from Phase 11, guaranteed to produce a CLEAN verdict from `foundry analyze buildfile`. Used to verify that the analyzer does not produce false positives.

**Buildfile B (WARNINGS):** A buildfile with four planted issues: a deprecated component reference (triggering a DEP rule), a missing `waitfor` before a service that depends on a socket (triggering SVC), a capability name with a typo (`slog2_writ` instead of `slog2_write`, triggering SEC with Levenshtein did-you-mean), and a structural issue (a binary referenced before its `[+script]` block is closed, triggering STR).

**Buildfile C (UNSAFE):** A buildfile that escalates to UNSAFE verdict: a binary with `[+capabilities=ALL]` (triggering SEC-001), a service started before `procnto-smp-instr` is enumerated (triggering SVC ordering failure), and a missing `waitfor /dev/socket` before a network-dependent service (triggering SVC-002).

### 12.1.4 — Fixture Category 4: Sample slog2 Logs

Three log fixture files produced by `slog2info` text export:

**Log A (HEALTHY):** 500 lines, all INFO/NOTICE, three components (`io-sock`, `sshd`, `app`), uniform distribution, no bursts. Expected verdict: HEALTHY HIGH.

**Log B (DEGRADED):** 2000 lines. Contains a burst of 400 ERROR messages from one component within a 3-second window (triggering burst detection). Rate trend shows exponential growth (triggering trend analysis WARNING). Expected verdict: DEGRADED MEDIUM.

**Log C (CRITICAL):** 500 lines ending with 50 consecutive CRITICAL messages from `procnto`. Rate starts low, spikes at the end. Expected verdict: CRITICAL HIGH.

### 12.1.5 — Fixture Category 5: Mock Environment Descriptors

JSON documents that describe mocked host environments for `foundry doctor` testing. Each descriptor encodes which environment variables exist, which binaries exist in `PATH`, which paths exist on disk, and which network addresses respond. The doctor's check execution engine reads these descriptors when `FOUNDRY_MOCK_ENV=<path>` is set, substituting real system calls with mock lookups. This allows the full 39-check suite to run deterministically in CI without any actual QNX SDP installation.

**Mock A (ALL PASS):** All 39 checks pass. QNX SDP 8.0 at a mock path, all binaries present, all env vars set, disk space above threshold, all QEMU architectures present, Rust targets installed, mock compile test succeeds.

**Mock B (PARTIAL — 8 failures):** `QNX_HOST`/`QNX_TARGET` set but pointing to wrong paths (triggering SDK path checks). Rust QNX targets absent (triggering two target checks). `qemu-system-aarch64` absent (triggering one QEMU check). Disk space at 3.8 GB (triggering low-disk warning). Expected verdict: PARTIAL, exit code 1.

**Mock C (NOT READY — 20+ failures):** `QNX_HOST` and `QNX_TARGET` unset (triggering cascading failures across all SDP-dependent checks). No QEMU binaries. No Rust targets. Compile test skipped due to missing qcc. Expected verdict: NOT READY, exit code 2.

---

## Sub-Phase 12.2 — `foundry doctor` Integration Tests

### 12.2.1 — Test Group: Verdict Correctness

**IT-DOCTOR-001:** Invoke with Mock A. Assert exit code 0. Assert stdout contains "READY". Assert JSON output (via `--format json`) has `verdict: "READY"` and all 39 checks with `status: "PASS"`. Assert the 9 category groups all appear in output.

**IT-DOCTOR-002:** Invoke with Mock B. Assert exit code 1. Assert stdout contains "PARTIAL". Assert JSON output has `verdict: "PARTIAL"`. Assert exactly 8 checks have `status: "FAIL"` or `status: "WARN"`. Assert the specific check IDs for the 8 known failures are present.

**IT-DOCTOR-003:** Invoke with Mock C. Assert exit code 2. Assert stdout contains "NOT READY". Assert the cascade: when Layer 1 env var checks fail, Layer 2 SDK checks are skipped and reported as SKIP (not FAIL), confirming the sequential-then-parallel execution model.

### 12.2.2 — Test Group: Output Format Correctness

**IT-DOCTOR-004:** Invoke Mock A with `--format json`. Parse the JSON. Assert schema validity: top-level keys `verdict`, `checks`, `categories`, `timestamp`. Assert each check has keys `id`, `status`, `message`, `category`. Assert no extra keys.

**IT-DOCTOR-005:** Invoke Mock B with `--format terminal`. Assert colored output contains ✅ symbols for passing checks and ❌ symbols for failing checks. Assert the summary line appears at the bottom.

**IT-DOCTOR-006:** Invoke Mock B with `--fix`. Assert that for each check that has an automatable fix, the fix action is reported in stdout. Assert that checks without automatable fixes are reported as "manual intervention required." Assert exit code is still 1 (partial) since not all failures are auto-fixable in Mock B.

### 12.2.3 — Test Group: Parallelism and Timing

**IT-DOCTOR-007:** Invoke Mock A with `--format json` and capture execution time. Assert total wall time is under 3 seconds. This verifies the parallel execution model (Layer 2 parallel groups) is actually firing rather than serializing. With all 39 checks parallelized across groups, the bottleneck should be the slowest group, not the sum of all checks.

---

## Sub-Phase 12.3 — `foundry scaffold` Integration Tests

### 12.3.1 — Test Group: Template Output Structure

For each of the 4 templates, the tests verify structural correctness, not code correctness (compilation tests are Phase 11 workload verification). Structure tests assert that all required output artifacts are present, have non-zero size, and contain specific landmark strings that prove the correct template was applied.

**IT-SCAFFOLD-001 (`app` template):** Invoke `foundry scaffold app test-app --no-interactive` in a temp dir. Assert the output directory exists. Assert a `CMakeLists.txt` is present and contains the string `qcc` or `QNX` to confirm it is not a vanilla Linux CMakeLists. Assert a main source file is present. Assert it contains a `slog2_register` call (landmark for slogger2 integration). Assert it contains a signal handler setup block. Assert a `README.md` is present and contains the project name `test-app`.

**IT-SCAFFOLD-002 (`resmgr` template):** Invoke `foundry scaffold resmgr test-resmgr --no-interactive`. Assert output contains server source, client source, and CMakeLists. Assert server source contains all five init sequence landmarks in order: `dispatch_create`, `iofunc_attr_init`, `resmgr_attach`, `dispatch_context_alloc`, and an event loop marker. Assert client source contains the 7 test operation markers. Assert CMakeLists links `-lresmgr -ldispatch -lio`.

**IT-SCAFFOLD-003 (`service` template):** Invoke `foundry scaffold service test-service --no-interactive`. Assert server source contains `ChannelCreate`, `MsgReceivePulse`, and a pulse dispatch block. Assert client source contains `ConnectAttach` and `MsgSendPulse`. Assert both binaries are declared in CMakeLists.

**IT-SCAFFOLD-004 (`port` template):** Invoke `foundry scaffold port test-port --no-interactive`. Assert output contains a dynamic CMake toolchain file (not a static template — verify by checking it contains the `QNX_HOST` variable expansion logic). Assert a porting notes document is generated listing the 10 most common Linux-isms to watch for. Assert a `libqnxcompat` integration section is present in the porting notes.

### 12.3.2 — Test Group: Interactive Mode (stdin injection)

**IT-SCAFFOLD-005:** Invoke `foundry scaffold` with no subcommand, injecting synthetic stdin responses that select `resmgr` → project name `wizard-test` → default options. Assert that the resulting output matches what `foundry scaffold resmgr wizard-test --no-interactive` would produce. This verifies the interactive wizard and the non-interactive path share the same code path after argument resolution.

### 12.3.3 — Test Group: Idempotency and Collision Handling

**IT-SCAFFOLD-006:** Run `foundry scaffold app collision-test` twice in the same temp dir. Assert the second invocation either (a) exits with a non-zero code and a clear error message about the directory already existing, or (b) succeeds only if `--force` was passed. Assert that without `--force`, no partial overwrite occurs (directory is either fully overwritten or untouched).

---

## Sub-Phase 12.4 — `foundry port` Pipeline Integration Tests

This is the most complex and highest-value test group. The 37-rule fixture must be run through the full 12-stage pipeline and every rule must be verified to have fired and been correctly applied.

### 12.4.1 — Test Group: Rule Coverage Verification

**The Coverage Matrix Algorithm:**

After a port run completes, the pipeline emits a machine-readable report (JSON format). The coverage test reads this report and constructs a coverage matrix: a mapping from each of the 37 rule IDs to whether it was (a) detected, (b) a fix was attempted, and (c) the fix was verified (post-patch rebuild succeeded with that specific error absent).

**IT-PORT-001 (Full Coverage):** Run `foundry port` against the fixture project (local path, no git clone). Assert pipeline exits with status `PORTED` or `PARTIAL`. Parse the JSON report. Assert that all 37 rule IDs appear in the `rules_applied` array. Assert that for each rule, `detected: true` and `fix_attempted: true`. Assert that rules with `patch` strategy have `patch_verified: true`. Assert that rules with `shim` strategy have `shim_recommended: true` and an entry in `libqnxcompat_modules`.

This is a strict assertion: a single missing rule ID fails the test. This guarantees the fix database has not regressed.

**IT-PORT-002 (Per-Rule Spot Checks):** For each of the 37 rules, a dedicated micro-assertion verifies the specific fix was applied correctly. Because the fixture manifest maps each rule to a specific location, the test reads the patched output file at that location and asserts the patch content is semantically correct. For example:

- Rule 1 (add `-lsocket`): Assert that the patched CMakeLists contains `target_link_libraries(... socket ...)`.
- Rule 5 (epoll.h guard): Assert that the patched source wraps the `#include <sys/epoll.h>` in `#ifndef __QNX__` ... `#else` ... `#include <sys/poll.h>` ... `#endif`.
- Rule 20 (remove `-ldl` from CMake): Assert that no `target_link_libraries` call in the patched CMakeLists contains a bare `-ldl`.
- Rule 37 (CMAKE_SYSTEM_NAME injection): Assert that the toolchain file contains a `CMAKE_SYSTEM_NAME` set to `QNX`.

Spot checks are parameterized: a table of `(rule_id, file_index, landmark_before, landmark_after)` drives 37 individual assertions.

### 12.4.2 — Test Group: Pipeline Stage Correctness

**IT-PORT-003 (Build System Detection):** Run the porter against three mini-fixtures: one CMake-only project, one Meson project, one Autotools project. Assert each produces a `build_system: "cmake"` / `"meson"` / `"autotools"` entry in the report. Assert the confidence score is above 0.8 for each unambiguous case.

**IT-PORT-004 (Convergence Detection):** Run the porter against a fixture designed to stall: a project where Rule 1 fires, is applied, but the same error immediately reappears on the next build due to a transitive dependency re-injecting `-ldl`. Assert the porter detects the stall condition (identical fingerprints across two iterations), does not loop infinitely, exits with status `STALLED`, and reports the stall in the JSON output.

**IT-PORT-005 (Regression Detection):** Run the porter against a fixture where applying fix for Rule 3 (remove `-lpthread` from linker flags) causes a new undefined-reference error because the project genuinely needs `-lpthread` for one translation unit. Assert the porter detects the regression (new error fingerprints not in previous set), counts new errors vs. fixed errors, determines `new > 2× fixed`, reverts the offending patch, and reports the regression in the JSON output.

**IT-PORT-006 (Patch Generation):** After a successful port run, assert that a git patch set is generated. Assert the patch set applies cleanly to a fresh clone of the fixture via `git am`. Assert the patch commit messages follow the `[qnx-port]` prefix convention. Assert one commit per pipeline iteration.

**IT-PORT-007 (Report Formats):** Run the porter with `--report terminal`, `--report markdown`, `--report html`, `--report json` sequentially. Assert terminal output is non-empty and contains the verdict. Assert Markdown report contains all required sections: Summary, Rules Applied, Remaining Issues, libqnxcompat Guidance, Upstream PR Description. Assert HTML report is valid (no unclosed tags — checked via a simple bracket-balance scan). Assert JSON report parses without error and matches the schema.

### 12.4.3 — Test Group: Edge Cases

**IT-PORT-008 (Empty Project):** Run the porter against a project with a valid CMakeLists.txt but no source files. Assert the porter detects no violations, produces a CLEAN report, and exits cleanly.

**IT-PORT-009 (Already-Ported Project):** Run the porter against a project that has already been ported (no Linux-isms present). Assert the porter detects zero rule matches, produces a CLEAN verdict, and does not modify any files.

**IT-PORT-010 (Guard-Aware Patching):** A specific fixture file contains a violation inside `#ifdef __linux__` ... `#endif`. Assert the porter does NOT touch this violation (the patcher's guard-context modifier should suppress the fix). Assert the JSON report notes this violation as `suppressed_by_guard: true`.

---

## Sub-Phase 12.5 — `foundry migrate` Integration Tests

**IT-MIGRATE-001 (Full Pattern Coverage):** Run `foundry migrate scan` against a synthetic QNX 7.x codebase fixture containing at least one instance of each of the 59 patterns across the 10 categories. Parse the JSON report. Assert all 59 pattern IDs appear in the `findings` array.

**IT-MIGRATE-002 (Effort Score Bands):** Run against three fixtures calibrated to produce MINOR, MODERATE, and MAJOR bands respectively. Assert the effort score and band label are correct in each case.

**IT-MIGRATE-003 (CI Mode Exit Codes):** Run against a MAJOR fixture with `--ci`. Assert exit code 3. Run against a CLEAN fixture with `--ci`. Assert exit code 0.

**IT-MIGRATE-004 (Watch Mode Baseline):** Start watch mode against a fixture, assert the initial baseline is established. Modify one file to add a new migration issue. Assert the watch mode detects the change and reports a delta (new issue count vs. baseline). Assert the session-baseline progress indicator shows movement.

**IT-MIGRATE-005 (Checklist Deduplication):** A fixture with the same `io-pkt` pattern in 10 different files. Run with `--checklist`. Assert the checklist output contains exactly one entry for that migration action, not 10 — verifying deduplication.

---

## Sub-Phase 12.6 — `foundry analyze` Integration Tests

### 12.6.1 — Buildfile Analyzer

**IT-ANALYZE-BF-001:** Run against Buildfile A (CLEAN fixture). Assert verdict CLEAN, exit code 0, zero findings.

**IT-ANALYZE-BF-002:** Run against Buildfile B (WARNINGS fixture). Assert verdict WARNINGS. Assert exactly 4 findings. Assert finding IDs match the planted issues: DEP rule, SVC rule, SEC capability typo with did-you-mean suggestion containing `slog2_write`, STR structural rule.

**IT-ANALYZE-BF-003:** Run against Buildfile C (UNSAFE fixture). Assert verdict UNSAFE, exit code 2. Assert `[+capabilities=ALL]` triggers SEC-001 specifically. Assert the Capability Summary Table in the report lists the offending binary.

### 12.6.2 — Log Analyzer

**IT-ANALYZE-LOG-001:** Run against Log A (HEALTHY fixture). Assert verdict HEALTHY HIGH, exit code 0.

**IT-ANALYZE-LOG-002:** Run against Log B (DEGRADED fixture). Assert verdict DEGRADED. Assert burst detection fires and identifies the correct component. Assert the 20-bucket timeline sparkline is non-empty in the report. Assert rate trend shows upward slope.

**IT-ANALYZE-LOG-003:** Run against Log C (CRITICAL fixture). Assert verdict CRITICAL HIGH, exit code 2. Assert per-component analysis lists `procnto` as the dominant critical source.

---

## Sub-Phase 12.7 — `foundry qemu` Integration Tests (Online Only)

These tests are gated behind `FOUNDRY_QEMU_TEST=1` and require a real QNX SDP and IFS image. They are explicitly marked as online-only and skipped in CI.

### 12.7.1 — Full Lifecycle Test

**IT-QEMU-001 (Boot → Status → Stop):**
1. Invoke `foundry qemu boot --name it-test-01 --image <fixture-image> --arch x86_64`.
2. Assert the state file is created with `status: "starting"` immediately.
3. Poll until `foundry qemu status it-test-01` reports `status: "running"` or timeout at 90 seconds.
4. Assert SSH port is in range 10022–10122. Assert QMP port is in range 10222–10322.
5. Invoke `foundry qemu stop it-test-01`.
6. Assert the QMP `system_powerdown` path is taken (verify via log output containing "graceful shutdown").
7. Assert state file is removed or updated to `status: "stopped"` within 20 seconds.

**IT-QEMU-002 (Deploy → Test):**
1. Boot an instance as above.
2. Compile the Hello QNX 8.0 workload binary for x86_64 QNX.
3. Invoke `foundry qemu deploy it-test-01 <binary>`.
4. Assert SCP transfer succeeds, file appears on target.
5. Invoke `foundry qemu test it-test-01 <binary>`.
6. Assert verdict PASS and exit code 0.

**IT-QEMU-003 (Port Conflict Handling):**
1. Boot two instances simultaneously.
2. Assert their SSH ports are different (port allocation algorithm's test-bind-then-release mechanism fired correctly).
3. Stop both.

**IT-QEMU-004 (Stale State Recovery):**
1. Manually create a state file with a non-existent PID.
2. Invoke `foundry qemu status <name>`.
3. Assert the status reports `DEAD` (PID liveness check failed).
4. Assert the state file is updated to reflect the dead status.

---

## Sub-Phase 12.8 — `foundry trace` Integration Tests (Online Only)

**IT-TRACE-001 (Capture → Summary → Check with Tracelogger Workload):**
1. Boot QEMU instance.
2. Deploy the Tracelogger Workload binary (Phase 11, Workload 3).
3. Invoke `foundry trace capture --instance it-trace-01 --duration 20`.
4. Assert `.kev` file is retrieved and magic bytes are valid.
5. Invoke `foundry trace summary` on the retrieved file. Assert sparkline is populated and event counts are non-zero.
6. Invoke `foundry trace check`. Assert TC-004 (high context switch rate) fires as WARNING. Assert all other checks are NORMAL. Assert overall verdict NORMAL or WARNING (not ANOMALY).

---

## Sub-Phase 12.9 — `foundry dashboard` Integration Tests (Smoke Only)

The dashboard is a full-screen TUI and cannot be meaningfully tested end-to-end in a headless CI environment. The integration test for the dashboard is a **smoke test**: launch the dashboard, assert it starts without panicking, assert it renders at least one frame, then send a `q` keypress and assert it exits cleanly with code 0.

**IT-DASHBOARD-001 (Smoke Start/Stop):** Set terminal size to 120×40 via `COLUMNS`/`LINES` env vars. Inject synthetic state files for all four panels (doctor JSON, one QEMU instance state, one port job state, one build result). Launch dashboard. Assert it starts within 2 seconds (no crash). Inject `q` keypress via stdin. Assert exit code 0. Assert terminal is in cooked mode after exit (no raw mode leak).

**IT-DASHBOARD-002 (Minimum Size Guard):** Launch dashboard with `COLUMNS=79 LINES=23` (below 80×24 minimum). Assert the dashboard does NOT start the render loop, prints an error message about minimum terminal size, and exits with a non-zero code.

**IT-DASHBOARD-003 (Panic Recovery):** A synthetic test that forces a panic inside the render loop via a deliberately malformed state file. Assert the panic hook fires, `LeaveAlternateScreen` is called (terminal is restored), and the error message is printed to stderr. Assert terminal is not left in raw mode.

---

## Sub-Phase 12.10 — End-to-End Integration Scenario Tests

These are the crown jewels: full workflow tests that chain multiple modules together and verify that their interactions produce coherent results.

### 12.10.1 — Scenario A: "New Project Workflow"

1. `foundry doctor` with Mock A → verify READY.
2. `foundry scaffold app demo-e2e` → verify structure.
3. The scaffold's post-generation build test fires (in mock mode, compile is skipped but the build test invocation is verified to have been attempted).
4. Assert the scaffolded project's `CMakeLists.txt` is valid input to `foundry migrate scan` → assert CLEAN verdict (no QNX 7.x patterns in a freshly scaffolded QNX 8.0 project).

### 12.10.2 — Scenario B: "Port and Verify Workflow"

1. `foundry port` against the full 37-rule fixture → assert 37 rules fired.
2. Run `foundry migrate scan` on the *patched* output → assert CLEAN verdict (the porter should not have introduced any QNX 7.x patterns).
3. Run `foundry analyze buildfile` on the demo buildfile fixture → assert CLEAN verdict.
4. Assert the JSON reports from steps 1–3 are all well-formed and their `timestamp` fields are chronologically ordered.

### 12.10.3 — Scenario C: "Doctor-Gated CI Workflow"

1. Run `foundry doctor --format json --ci` with Mock B (PARTIAL).
2. Assert exit code 1.
3. Assert the JSON report's `verdict` field is `PARTIAL`.
4. Assert that a downstream script reading this JSON (simulated in the test) correctly identifies the 8 failing checks by ID and prints actionable remediation messages.
5. This validates that `foundry doctor` is usable as a CI gate with machine-readable output.

---

## Sub-Phase 12.11 — Fixture Library Maintenance Protocol

The fixture library is a living artifact. It must not drift out of sync with the rule database, pattern database, or capability database.

**Maintenance Rules:**

1. When a new rule is added to the fix database, the fixture project must be updated within the same commit to include a corresponding violation. The CI suite will catch this: if the rule coverage test `IT-PORT-001` does not see all current rule IDs in the report, CI fails.

2. When a new migration pattern is added to the migrate module, Log and Buildfile fixtures must be updated or a new fixture added. Same CI enforcement.

3. Fixtures are not generated at test time (except for the small inline fixtures in IT-SCAFFOLD tests). They are committed to the repository. This makes test failures reproducible without network access.

4. Fixture integrity is verified by a checksum manifest at the fixture library root. The build process computes checksums of all fixture files and compares them to the manifest. A mismatch signals an accidental mutation.

5. The fixture library root contains a human-readable changelog documenting what was added/changed and why, keyed by fixture version.

---

## Definition of Done

Phase 12 is complete when all of the following are true:

1. **Registry complete:** The test registry document exists and enumerates all integration tests with IDs, descriptions, and classifications. Every test described in this phase has a corresponding registry entry.

2. **37-rule coverage verified:** Test `IT-PORT-001` passes, confirming all 37 rule IDs appear in the porter's output for the fixture project. No rule is undetected or unapplied.

3. **Doctor mock coverage verified:** Tests `IT-DOCTOR-001`, `IT-DOCTOR-002`, `IT-DOCTOR-003` all pass, confirming all three verdict states (READY/PARTIAL/NOT READY) are reachable with correct exit codes.

4. **Scaffold structural verification passes:** Tests `IT-SCAFFOLD-001` through `IT-SCAFFOLD-004` all pass for all 4 templates.

5. **Analyze verdicts verified:** All 6 analyze tests (3 buildfile + 3 log) pass with correct verdicts and finding counts.

6. **Migrate pattern coverage verified:** `IT-MIGRATE-001` passes, confirming all 59 migration pattern IDs appear in the report for the migrate fixture.

7. **Offline suite is fully CI-safe:** The entire offline test suite (all tests not gated behind `FOUNDRY_QEMU_TEST=1`) runs in under 5 minutes on a modern developer machine with no QNX SDP installed.

8. **Dashboard smoke passes:** `IT-DASHBOARD-001`, `IT-DASHBOARD-002`, `IT-DASHBOARD-003` all pass, confirming no terminal state leaks.

9. **End-to-end scenarios pass:** Scenarios A, B, and C all pass.

10. **Fixture integrity:** The fixture library's checksum manifest is current and passes verification. The fixture-to-rule coverage mapping document is complete and accurate.

11. **Online test documentation:** The online-only tests (`FOUNDRY_QEMU_TEST=1`, `foundry trace`) are documented in the contributing guide with setup instructions for running them manually against a real QNX SDP and IFS image.

12. **Zero test flakiness:** Every offline test passes on 10 consecutive runs without failure. Flaky tests are either fixed or explicitly marked `#[ignore]` with a tracking comment explaining the flakiness condition.