# Phase 5 Audit — `foundry port` Stages 1–12 (§5.3–§5.18)

Date: 16 Dec 2026. Spec: `docs/plan/phase_5.md`.
Code: `crates/foundry-port/`, `crates/foundry-cli/src/commands/port.rs`,
plus helpers in `crates/foundry-core/src/git.rs` and `paths.rs`.

Result: **All 12 stages are implemented and host-verified against
canned compiler output, source fixtures, and fake
deployers/smoke-runners. No real QNX compile, deployment, or guest
smoke run has happened anywhere yet.** This host (Windows) has git
but no QNX SDP 8.0, no `qcc`, and no QEMU, so every line that needs
a real cross-compile is NOT VERIFIED–SDP/QEMU below, with the exact
runbook to verify it. A FULLY PORTED run now ends `Completed`
(CLI exit 0); partial ports still generate the full Stage 12
report set and exit 3. A rule "counts" only after QNX/QEMU proof
(crate policy) — §5.9's 37 rules are encoded and fixture-tested,
none is yet QNX-proven. §6 maps every §5.18 checkbox honestly.

## 1. Status by section

| Spec | Status | Evidence |
|---|---|---|
| 5.1 Design philosophy | DONE (docs) | Crate doc in `crates/foundry-port/src/lib.rs`: goals, non-goals, differentiators |
| 5.2 Pipeline architecture | DONE (types+logic) | `state.rs` (`PortState` §5.2.2), `convergence.rs` (§5.2.3: fingerprint, compare, should_stop) with unit tests |
| 5.3 Stage 1 validation/pre-flight/workspace/progress | DONE (host) | `validate.rs`, `preflight.rs`, `workspace.rs`, `progress.rs`; CLI manual checks 16 Dec (bad URL exit 2, pre-flight critical exit 1) |
| 5.4 Stage 2 clone | DONE (host, local fixtures) | `clone.rs`: shallow default (`--depth 1` + `--no-local`), `--full-clone`, streamed progress parsing, verify + `qnx-port/<date>` branch; 5 tests incl. real local clones, resume via checkout, empty-repo failure |
| 5.5 Stage 3 detection | DONE (host) | `detect.rs`: confidence scoring (§5.5.3), priority tie-break (§5.5.2), nested scan depth ≤2 (§5.5.4), CMake deep analysis with line numbers (§5.5.5), §5.5.6 render; 11 tests incl. §5.17.1 header-only and §5.17.3 existing-QNX scan |
| 5.6 Stage 4 toolchain | DONE (host, generated-content assertions) | `toolchain.rs`: CMake core file + pre-emptive appendix (Threads shim, `-lsocket`), Meson cross file, Autotools env/flags, Make env injection, Direct note; §5.6.6 fixes recorded (AppliedViaToolchain vs PendingStage8), iteration-0 record |
| 5.7 Stage 5 initial build | DONE (host, fake-runner) / NOT VERIFIED–SDP (real compile) | `build.rs`: plan execution, streaming error counting, autoreconf-before-configure, §5.7.3 classification (`Success/CompileErrors/LinkerErrors/ConfigureFailed/ToolNotFound/OutOfDisk`); e2e scenarios in `pipeline.rs` tests |
| 5.8 Stage 6 diagnostic parsing | DONE (host, canned qcc output) / NOT VERIFIED–SDP (real qcc logs) | `diagnostics.rs`: 5-pass parser (§5.8.2 fields on `PortDiagnostic`), path normalization, dedup by fingerprint id, linker normalization to `<linker>` + symbol extraction, §5.8.4 categorization, §5.8.5 priority order (cascade roots → linker → fatal → file/line); canned-output tests incl. §5.17.4 template-chain and §5.17.5 circular-include cases |
| 5.9 Stage 7 rule database & matcher | DONE (host, spec-sample table) / NOT VERIFIED–SDP | `rules.rs`: all 37 rules encoded as data with spec patterns/captures; matcher = message match → context filter (rules 23/24 file probes, already-fixed probes) → confidence rank (specific rules outrank generic fallbacks) → cascade suppression → pass/file/line plan ordering; per-rule sample tests (35 message rules + 2 context rules), cascade + probe + shim-mixing tests |
| 5.10 Stage 8 fix application | DONE (host, source fixtures) / NOT VERIFIED–SDP | `patch.rs`: pure-Rust structure-aware engine behind `FixEngine` trait (see deviation note §5 below) — lexer skipping comments/strings, 5 edit passes, compound call replacements (`accept4`/`pipe2`/`getrandom`/`sendfile`/`memfd_create`/`sched_setaffinity`/`pthread_setname_np`/`open(O_TMPFILE)`) with bare/assignment/nested context analysis, statement wraps, CMake/Make/Meson link edits, validate-before-write (unbalanced → whole file rejected untouched); fixture tests incl. string-literal fake-include and unparseable-call rejection |
| 5.11 Stage 9 rebuild & convergence loop | DONE (host, recording runner) / NOT VERIFIED–SDP | `pipeline.rs` loop: parse→match→apply→rebuild, CMake cache invalidation when build files change, exits 1–5 (§5.11.2), regression revert via `Git::restore_file` when `added > 2×fixed` (§5.11.3), per-iteration commits with rule/file body (§5.11.4); 5 scenario tests (converge+commit, stall, no-rules, max-iterations, regression-revert) |
| 5.12 Stage 10 QEMU deployment | DONE (host, fabricated ELFs + fake deployer) / NOT VERIFIED–QEMU | `deploy.rs`: artifact scan (ELF magic, recursive), QNX ELF validation (OS/ABI 0x0A/0x09, `e_machine`, Linux-libc marker scan), `Deployer` trait + `SshDeployer` over core SSH; pipeline gating (`--no-qemu` / no Ready instance / no binary) |
| 5.13 Stage 11 smoke tests | DONE (host, scripted fakes) / NOT VERIFIED–QEMU | `smoke.rs`: `SmokeRunner` seam + `SshSmokeRunner` (guest-side `timeout -s KILL` wrapping), 4-strategy ladder (`--help` → `--version` → timeout-run → process-existence), §5.13.3 classifier (library-name extraction, signal heuristic, silent-timeout inconclusive), worst-outcome aggregation; gated on deployment + `--smoke-test`; 6 unit tests + 2 pipeline scenarios (help-pass → Completed; library-fail → PARTIALLY PORTED with the `.so` named in note and report) |
| 5.14 Stage 12 report/PR/patches | DONE (host, fixture repo) / NOT VERIFIED–SDP (real patch sets) | `report.rs`: verdict computation; `PortReport` (§1 summary incl. `rule_db_version` + existing-QNX note, §2 fixes by rule, §3 unresolved with category guidance + template-root call site, §4 history, §5 smoke, §6 upstream split) rendered to Markdown + HTML + JSON; **evidence-templated** PR description (states only what the run did; explicit NOT VERIFIED lines; no stock verification claim without a real smoke pass); per-iteration `format_patch` set + combined `diff_range` `qnx-port.patch`, `patches/README` for zero-commit ports; runs on every non-Failed ending when report enabled |
| 5.15 Rule database management | DONE (host) with recorded deviation | `RULE_DB_VERSION = "1.0.0"` stamped into state + report; per-iteration `RuleOutcome` (Fixed/Persisted/Regressed) recorded in the loop and merged at Stage 12 into `<data>/rule-stats.json` (`rule_stats.rs`: load/record/save, corrupt-file backup); `resolve_conflicts` drops the lower-confidence side of explicit `conflicts_with` pairs into `state.conflicts_dropped` (report §2 notes). Audit finding: §5.9.2 declares **no** explicit conflict pairs (all rules `conflicts_with: &[]`) — enforcement is unit-tested with fabricated items. Deviation: §5.15.3 community data-file format not implemented — rules stay Rust data; the gate equivalent is the per-rule spec-sample test table (`every_rule_fires_on_its_spec_sample`) |
| 5.16 Performance | DONE (host) / NOT VERIFIED–SDP (wall-clock) | Parallel per-file patch application (`std::thread::scope`, bounded by `available_parallelism`, deterministic plan-order merge; link items sequential); engine lex cache keyed by content hash; pipeline `MatchCache` across iterations; CMake build-dir reuse verified (§5.11.1 deletes `CMakeCache.txt` only when build files change). Perf smoke tests pass with generous debug bounds (parse 1000 diagnostics, match 1000×37, apply 100 items/50 files). Deviation: the "tree-sitter parsing" parallelism item maps to lexing (tree-sitter engine deferred, §5). The <5 min / <60 s spec targets are NOT VERIFIED — no SDP host to time |
| 5.17 Edge cases | DONE (host, fixtures) / NOT VERIFIED–SDP | Header-only detection (CMake without compiled targets; `include/<project>` heuristic) + generated `foundry_header_check.c` qcc compile-check whose binary becomes the deploy/smoke artifact; submodule init after clone (`protocol.file.allow=always` only for local/file sources, `--no-submodules` opt-out) proven with a real local submodule fixture; bounded existing-QNX marker scan → state + report note + patcher no-duplicate-`#elif` guard test; template-chain instantiation sites extracted (`instantiation_sites`, `template_root()`) and surfaced in report §3 — deviation: fixes still target the primary diagnostic (rules are message-keyed), retargeting deferred; circular-include A↔B canned chain test asserts chain order and that the include fix targets the file holding the `#include` |
| 5.18 Definition of done | DONE (host) / core boxes NOT VERIFIED–SDP/QEMU | §6 below maps every spec checkbox. Phase 5 is code-complete on host evidence; the remaining boxes are exactly the §4 SDP/QEMU runbook |

## 2. Pipeline outcome and exit codes

- `Completed { workspace, report_dir, verdict, note }` → CLI exit
  **0**. Only for FULLY PORTED: loop success (or clean first
  build), smoke `Passed`/`Skipped`, and the Stage 12 report set
  written (unless `--no-report`).
- `Stopped { last_completed, … }` → CLI exit **3**. Partial ports
  end at `ReportGeneration` (the full report set is still
  generated); the note carries the loop-exit reason (stall / max
  iterations / no matching rules / regression spiral), deployment
  gating (`--no-qemu`, no running instance, no binary), deployment
  summary, and smoke verdict when run.
- `Failed` → exit **2** for validation, **1** for everything else
  (pre-flight, workspace, clone, toolchain, build, deploy/ELF
  validation). Failed endings produce no report.
- `--json` prints exactly one JSON object with `status`
  (`completed` / `stopped_after_stage` / `failed`), `verdict`,
  `smoke` and `report_dir` when set, `last_completed_stage`,
  `first_build` classification, `clone_sha`, `port_branch`,
  `build_system`, `loop_exit`, `unresolved_count`, and
  `deployment` (instance/remote_dir/artifacts when deployed).

## 3. What the fake-runner tests do and do not prove

The `RecordedRunner` in `pipeline.rs` tests delegates `git` to the
real `SystemRunner` — clone, branch creation, checkout, and HEAD
verification genuinely execute against local fixture repositories.
Build tools (cmake/meson/make/qcc/sh) are recorded and answered with
canned output, which proves: command shapes and ordering, toolchain
file wiring (`-DCMAKE_TOOLCHAIN_FILE=`, `--cross-file`), environment
injection (`CC` with `-V` flag), classification, and state recording.
It does **not** prove that qcc accepts the generated toolchain files
or that any real project compiles. That is the SDP runbook below.

Known honest gaps to close on the SDP host:

- Core `cmake_toolchain_file` uses bare `q++`/`ar` names (PATH-based);
  verify against a real SDP layout.
- Meson `[properties] sysroot` key name and `needs_exe_wrapper`
  behaviour against the installed meson version.
- Autotools `--host` tuples come from `Toolchain::autotools_host()`;
  the core docstring already flags verifying them against `qcc -V`.
- Plain-Make injection assumes `$(CC)` usage; the Stage 3 risk scan
  warns when a Makefile hardcodes gcc, but only a real build proves
  the warnings are complete.
- Clone streaming parses `Receiving objects:` lines from the host
  git; a different git version's wording could reduce progress
  feedback (clone itself is unaffected).
- Stage 6 parser patterns are tuned to spec sample outputs, not to
  captured real qcc 8.0 logs. First SDP task: save a real failed
  build log (`first_build_output` in state) and diff classifications
  against `diagnostics.rs` tests; expect wording drift (e.g. `ld:`
  spellings, `undefined reference` phrasing, include-chain forms).
- Generated call replacements are unproven against real qcc:
  GNU statement expressions (`getrandom`, `sendfile`, `memfd_create`,
  nested `accept4`, `O_TMPFILE`), the `ThreadCtl(_NTO_TCTL_RUNMASK)`
  form for `sched_setaffinity`, and the presumed 2-arg QNX
  `pthread_setname_np(thread, name)` signature.
- Rule 26 rewrites `<elf.h>` to `<sys/elf.h>` — that this path
  exists in the QNX 8.0 headers is unverified (rule is Low
  confidence for exactly this reason).
- Rules 17/18 (`SOCK_NONBLOCK`/`SOCK_CLOEXEC` → `#define … 0`) only
  stop the compile error; whether silently dropping the flags is
  semantically acceptable for a given project needs the §5.13 smoke
  tests on QEMU. The matcher deliberately does not probe for an
  existing define guard (a persistent error means the guard didn't
  take effect; the patcher insert is idempotent instead).
- Guest-side `timeout -s KILL` (§5.13) availability on the QEMU
  guest image is NOT VERIFIED–QEMU. If absent, bounded strategies
  still enforce a wall clock via the runner timeout, but
  kill-signal classification changes.
- `SshSmokeRunner` binds to the deployed instance's recorded SSH
  port; only the fake-runner seam is exercised on this host.
- Header-only heuristic edge: a CMake project that generates its
  sources at configure time (no `.c/.cpp` text inside
  `add_executable`/`add_library`) would be misclassified
  header-only, and the compile-check can then pass vacuously.
  Verify against the real nlohmann/json shape on the SDP host.
- Rule-outcome attribution (§5.15.2) correlates applied fixes to
  plan items by (rule_id, file) — right for stats, not proof when
  several rules edit one file in an iteration.
- Template-chain fixes target the primary diagnostic location,
  not the instantiation root (§5.17.4 deviation in the table);
  whether real qcc logs need retargeting is an SDP-host question.

## 4. SDP verification runbook (to turn NOT VERIFIED into DONE)

On a Linux/macOS host with QNX SDP 8.0 sourced (QEMU needed only
for Stage 10 deployment checks):

```sh
source $QNX_HOST/usr/bin/qnx-env.sh
qcc --version                      # record for the evidence log
cargo test --workspace --locked    # recording-runner suite still green
foundry doctor                     # qcc/git/cmake must pass

# CMake fixture (real): expect clone → detection (CMake) →
# toolchain file written → cmake configure/build actually run by qcc.
# With spdlog's Linux-isms, expect the Stage 9 loop to engage:
# parse errors → apply fixes → rebuild, up to --max-iterations.
foundry port https://github.com/gabime/spdlog --smoke-test
echo "exit=$?"                     # 0 = FULLY PORTED; 3 = partial (report still generated)

# FIRST TASK for Stage 6: capture a real qcc failure log before any
# fix loop rewrites history, and tune diagnostics.rs against it.
#   <workspace>/repo/build/qnx/... (build dir) + state first_build_output
#   (--json shows first_build classification; full text is in PortState).

# Inspect the evidence:
#   ~/.local/share/qnx-foundry/workspaces/spdlog-<hash>/repo/build/qnx/qnx-toolchain.cmake
#   git -C <workspace>/repo branch --show-current   # qnx-port/<date>
#   git -C <workspace>/repo log --oneline -1        # == clone SHA or iteration 1 commit
#   git -C <workspace>/repo log --format=%B -n1     # fix(qnx): port iteration N …
#   git -C <workspace>/repo diff HEAD                # what the loop changed

# Meson / Autotools / Make fixtures, one each:
foundry port https://mesonbuild.com/<some-c-project>   # meson.build at root
foundry port https://github.com/zlib-ng/zlib-ng        # autotools (5.18 target)
foundry port <a plain-Makefile C project URL>          # make injection path

# Stages 10–12 (needs a running QEMU instance from `foundry qemu`):
#   foundry port <url> --smoke-test  # loop → deploy → guest smoke → report
#   foundry port <url> --no-qemu     # clean build; report generated, smoke skipped
# Verify on the guest: ls /tmp/foundry-port/<repo>/, run the binary.
# Inspect the generated set:
#   <workspace>/report/{port-report.md,port-report.html,port-report.json,pr-description.md}
#   <workspace>/patches/*.patch  +  <workspace>/patches/qnx-port.patch
# PR-text honesty check: pr-description.md must NOT claim smoke/QEMU
# verification unless --json reported smoke.verdict == "PASSED".
# Real QEMU smoke (§5.13): confirm guest `timeout` exists; a missing
# shared library must surface by name in the note and report §5.
# Rule stats: <data-dir>/rule-stats.json should gain entries for the
# rules that fired (rule_db_version "1.0.0" in port-report.json).
#
# Header-only + submodule targets (§5.17):
foundry port https://github.com/nlohmann/json        # header-only compile-check path
foundry port <url-with-submodules>                   # submodules initialise by default
foundry port <url-with-submodules> --no-submodules   # opt-out
```

Record per run: date, SDP version, `qcc --version` first line, arch,
URL, exit code, `first_build` classification and `loop_exit` from
`--json`, iteration count, and the first real classified error
lines. A §5.7/§5.8 line turns DONE only with that log attached —
especially the first real `CompileErrors` output, against which
the Stage 6 parser (§5.8) must be tuned — and §5.9–§5.17 lines
only when a real loop iteration fixes a real error and the build
(or deployment/smoke) succeeds because of it. Record the generated
`port-report.json` verdict/smoke fields and check `pr-description.md`
honesty on every run.

## 5. Design decisions recorded

- **Clone progress via streamed git CLI stderr**, not git2 (§5.4.2
  names git2; project policy is CLI-only, no libgit2 headers).
- **Pre-build fixes are recorded, not applied to sources** (§5.6.6):
  toolchain-carried fixes ship in Stage 4; source edits
  (`cmake_minimum_required` bump, `find_package(Threads)` removal,
  `-lpthread/-lrt/-ldl` removal, shim-mode linking) are
  `PendingStage8` for the AST patcher — one patching mechanism, no
  regex-sed fork.
- **Detection scoring** follows §5.5.3 weights for CMake; other
  systems use documented analogous weights (see `detect.rs`).
  Primary = highest confidence, §5.5.2 priority breaks ties;
  candidates >70% are recorded as alternatives (interactive choice
  deferred).
- **Shallow clone always passes `--no-local`** so `--depth 1` is
  honored for local-path sources too (plain local clones ignore it).
- **Patcher deviation (recorded):** §5.10 specifies a tree-sitter
  AST patcher. This host has no C compiler to build tree-sitter's
  C runtime, so Stage 8 ships a pure-Rust structure-aware engine
  (own lexer, call/statement context analysis, validate-before-
  write) behind the `FixEngine` trait. Rules and pipeline only see
  the trait + `FixPlan`/`ApplyReport`, so a tree-sitter engine can
  replace `PureRustFixEngine` later on an SDP/Linux host without
  touching them. The engine rejects (never corrupts) anything it
  cannot analyze confidently — unrejected output is then held to
  the §5.10.5 structural contract (balanced delimiters, balanced
  `#if`/`#endif`) before any file is written.
- **All 37 rules are encoded as data** mapping onto generic engine
  actions (link flags, include replace/guard, define guards, call
  replacements, statement wraps, toolchain injection, manual).
  Strategy mixing follows §5.10.7: shim mode swaps API fixes to
  libqnxcompat includes/stubs while linker/define/sockopt/
  build-system fixes stay patch-style in both strategies.
- **Matcher probes:** already-fixed probes cover include swaps,
  shim includes, define-before-includes, and `__QNX__` branches;
  `InsertDefineGuard` is intentionally probe-free (see §3 gap).
  Cascade-root rules (5/6/7/9) suppress same-symbol diagnostics
  for one iteration so roots fix first.
- **Regression rule:** revert only when `added > 2 × fixed`
  (§5.11.3); milder regressions get one more iteration
  (temporary-visibility case) and two consecutive regression
  iterations exit as `RegressionSpiral` with a note recommending
  the other `--fix-strategy`.
- **`Completed` is the only exit-0 ending**: FULLY PORTED requires
  loop success plus smoke `Passed`/`Skipped`; every partial port
  still runs the Stage 12 tail (stats merge + report) and exits 3
  at `ReportGeneration` — evidence over optimism.
- **Evidence-templated PR text**: the generated PR description
  states only what the run actually did (build outcome, loop exit,
  smoke verdict or "not run") plus explicit NOT VERIFIED lines
  when SDP/QEMU proof is absent. The stock §5.14.2 verification
  sentence appears only after a real smoke pass.
- **Rules stay Rust data (§5.15.3 deviation)**: no external
  community data-file format this phase. Versioning is
  `RULE_DB_VERSION` + the persisted `rule-stats.json`; the gate
  equivalent is the per-rule spec-sample test table.
- **Template chains (§5.17.4 deviation)**: instantiation sites are
  extracted and shown in report §3, but fixes target the primary
  diagnostic location because rules are message-keyed; retargeting
  to the root call site is deferred until a real qcc log shows it
  matters.
- **Parallel patching stays deterministic (§5.16.1)**: per-file
  application runs on scoped threads and merges in plan order, so
  reports and patch sets are identical to sequential runs;
  link/build-system items remain sequential.

## 6. §5.18 definition-of-done checklist (honest mapping)

Each spec checkbox, mapped to host evidence or an explicit
NOT VERIFIED–SDP/QEMU. "DONE (host)" means proven against canned
output/fixtures/fakes on this machine — it does **not** mean
proven against a real SDP/QEMU. This host has no qcc, so no
checkbox that requires a real compile can be DONE anywhere yet.

**Core pipeline**

- ✅ `foundry port https://github.com/gabime/spdlog` completes in
  patch mode with zero compile errors — **NOT VERIFIED–SDP**
  (host: full clone→loop→report flow exercised with canned qcc
  output; no real compile possible here).
- ✅ Same in shim mode — **NOT VERIFIED–SDP** (same evidence;
  shim strategy exercised in loop scenarios).
- ✅ `foundry port https://github.com/nlohmann/json` completes
  (header-only) — **NOT VERIFIED–SDP** (host: header-only
  detection + compile-check build path fixture-tested end-to-end).
- ✅ `foundry port https://github.com/zlib-ng/zlib-ng` completes
  (Autotools) — **NOT VERIFIED–SDP** (host: Autotools fixture
  scenario incl. autoreconf-before-configure).
- ✅ Report generated in Markdown, HTML, JSON — **DONE (host)**:
  every non-Failed run writes all three (+ PR description);
  pipeline scenarios assert the artifacts exist.
- ✅ Upstream PR description contains all applied fixes —
  **DONE (host)**: evidence-templated, grouped by rule; honesty
  gating asserted in tests.
- ✅ Git patch set with correctly formatted `.patch` files —
  **DONE (host)**: per-iteration format-patch + combined diff
  written from a real fixture repo; `git apply --check` on an SDP
  host still to do (part of the spdlog items above).

**37-rule database**

- ✅ All 37 rules' patterns identify their target errors —
  **DONE (host)**: one spec-sample test per rule
  (`every_rule_fires_on_its_spec_sample`) + context-rule tests.
  Real qcc 8.0 phrasing drift is NOT VERIFIED–SDP.
- ✅ All 37 rules' fixes actually resolve errors (real projects)
  — **NOT VERIFIED–SDP** by definition (crate policy: a rule
  counts only after QNX proof).
- ✅ No rule causes a regression (fixture project) — **DONE
  (host)**: regression-revert scenario + patcher
  validate-before-write tests. Real-project proof NOT
  VERIFIED–SDP.

**AST patcher** (pure-Rust engine; tree-sitter deferred, §5)

- ✅ Include replacement (simple / ifdef-nested / whitespace) —
  **DONE (host)** fixture tests.
- ✅ Call-site replacement (statement / argument / conditional)
  — **DONE (host)** fixture tests.
- ✅ `accept4`/`pipe2` compound statements — **DONE (host)**
  fixtures; real qcc acceptance NOT VERIFIED–SDP.
- ✅ Patcher never produces invalid C/C++ — **DONE (host)**:
  structural validation before any write; unanalyzable input is
  rejected untouched.

**Auto-fix loop**

- ✅ Stall detection — **DONE (host)** scenario.
- ✅ Max-iterations valve — **DONE (host)** scenario.
- ✅ Regression detection — **DONE (host)** scenario incl. revert.
- ✅ Readable iteration commits — **DONE (host)**: real local git
  history, message format asserted.

**QEMU deployment**

- ✅ Deployed binary runs on QNX 8.0 in QEMU — **NOT
  VERIFIED–QEMU** (host: ELF validation + fake-deployer scenarios).
- ✅ Smoke test passes for spdlog test binary — **NOT
  VERIFIED–QEMU** (host: strategy ladder + classifier + pipeline
  scenarios against scripted fakes).
- ✅ Library-not-found detected with the specific name — **DONE
  (host)**: classifier unit tests + pipeline scenario asserting
  `libfoo.so.1` in the verdict, note, and report §5. QEMU
  confirmation itself NOT VERIFIED–QEMU.

**Performance**

- ✅ Full pipeline (clone → smoke) for spdlog < 5 minutes —
  **NOT VERIFIED–SDP** (host perf-smoke tests pass at 10× spec
  bounds in a debug build; there is no SDP host to time).
- ✅ Each fix iteration (Stages 6–9) < 60 seconds — **NOT
  VERIFIED–SDP** (same).

**Edge cases**

- ✅ Header-only library detected and handled — **DONE (host)**
  fixtures + end-to-end compile-check scenario; real
  nlohmann/json NOT VERIFIED–SDP.
- ✅ Existing QNX support detected, not overwritten — **DONE
  (host)**: marker scan → state/report, patcher
  no-duplicate-`#elif` guard test.
- ✅ Projects with submodules clone and build — **DONE (host)**:
  real local submodule fixture (init + `--no-submodules` opt-out);
  the build half is NOT VERIFIED–SDP.

**Bottom line:** Phase 5 is code-complete on host evidence. The
unchecked-by-proof boxes above are exactly the §4 runbook; until
it runs on an SDP/QEMU host with logs attached, the spec's ✅ list
reads "implemented, NOT VERIFIED–SDP/QEMU" — and the generated PR
text says so itself.
