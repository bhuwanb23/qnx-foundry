# Phase 5 Audit — `foundry port` Stages 1–10 (§5.3–§5.12)

Date: 16 Dec 2026. Spec: `docs/plan/phase_5.md`.
Code: `crates/foundry-port/`, `crates/foundry-cli/src/commands/port.rs`,
plus helpers in `crates/foundry-core/src/git.rs`.

Result: **Stages 1–10 are implemented and host-verified against
canned compiler output, source fixtures, and fake deployers. No
real QNX compile or deployment has happened anywhere yet.** This
host (Windows) has git but no QNX SDP 8.0, no `qcc`, and no QEMU,
so every line that needs a real cross-compile is NOT
VERIFIED–SDP below, with the exact runbook to verify it. Stages
11–12 (§5.13–§5.14) remain typed stubs; a run that finishes Stage
10 exits 3 with `Stopped`, never a fake success. A rule "counts"
only after QNX/QEMU proof (crate policy) — §5.9's 37 rules are
encoded and fixture-tested, none is yet QNX-proven.

## 1. Status by section

| Spec | Status | Evidence |
|---|---|---|
| 5.1 Design philosophy | DONE (docs) | Crate doc in `crates/foundry-port/src/lib.rs`: goals, non-goals, differentiators |
| 5.2 Pipeline architecture | DONE (types+logic) | `state.rs` (`PortState` §5.2.2), `convergence.rs` (§5.2.3: fingerprint, compare, should_stop) with unit tests |
| 5.3 Stage 1 validation/pre-flight/workspace/progress | DONE (host) | `validate.rs`, `preflight.rs`, `workspace.rs`, `progress.rs`; CLI manual checks 16 Dec (bad URL exit 2, pre-flight critical exit 1) |
| 5.4 Stage 2 clone | DONE (host, local fixtures) | `clone.rs`: shallow default (`--depth 1` + `--no-local`), `--full-clone`, streamed progress parsing, verify + `qnx-port/<date>` branch; 5 tests incl. real local clones, resume via checkout, empty-repo failure |
| 5.5 Stage 3 detection | DONE (host) | `detect.rs`: confidence scoring (§5.5.3), priority tie-break (§5.5.2), nested scan depth ≤2 (§5.5.4), CMake deep analysis with line numbers (§5.5.5), §5.5.6 render; 9 tests |
| 5.6 Stage 4 toolchain | DONE (host, generated-content assertions) | `toolchain.rs`: CMake core file + pre-emptive appendix (Threads shim, `-lsocket`), Meson cross file, Autotools env/flags, Make env injection, Direct note; §5.6.6 fixes recorded (AppliedViaToolchain vs PendingStage8), iteration-0 record |
| 5.7 Stage 5 initial build | DONE (host, fake-runner) / NOT VERIFIED–SDP (real compile) | `build.rs`: plan execution, streaming error counting, autoreconf-before-configure, §5.7.3 classification (`Success/CompileErrors/LinkerErrors/ConfigureFailed/ToolNotFound/OutOfDisk`); e2e scenarios in `pipeline.rs` tests |
| 5.8 Stage 6 diagnostic parsing | DONE (host, canned qcc output) / NOT VERIFIED–SDP (real qcc logs) | `diagnostics.rs`: 5-pass parser (§5.8.2 fields on `PortDiagnostic`), path normalization, dedup by fingerprint id, linker normalization to `<linker>` + symbol extraction, §5.8.4 categorization, §5.8.5 priority order (cascade roots → linker → fatal → file/line); 10 canned-output tests |
| 5.9 Stage 7 rule database & matcher | DONE (host, spec-sample table) / NOT VERIFIED–SDP | `rules.rs`: all 37 rules encoded as data with spec patterns/captures; matcher = message match → context filter (rules 23/24 file probes, already-fixed probes) → confidence rank (specific rules outrank generic fallbacks) → cascade suppression → pass/file/line plan ordering; per-rule sample tests (35 message rules + 2 context rules), cascade + probe + shim-mixing tests |
| 5.10 Stage 8 fix application | DONE (host, source fixtures) / NOT VERIFIED–SDP | `patch.rs`: pure-Rust structure-aware engine behind `FixEngine` trait (see deviation note §5 below) — lexer skipping comments/strings, 5 edit passes, compound call replacements (`accept4`/`pipe2`/`getrandom`/`sendfile`/`memfd_create`/`sched_setaffinity`/`pthread_setname_np`/`open(O_TMPFILE)`) with bare/assignment/nested context analysis, statement wraps, CMake/Make/Meson link edits, validate-before-write (unbalanced → whole file rejected untouched); fixture tests incl. string-literal fake-include and unparseable-call rejection |
| 5.11 Stage 9 rebuild & convergence loop | DONE (host, recording runner) / NOT VERIFIED–SDP | `pipeline.rs` loop: parse→match→apply→rebuild, CMake cache invalidation when build files change, exits 1–5 (§5.11.2), regression revert via `Git::restore_file` when `added > 2×fixed` (§5.11.3), per-iteration commits with rule/file body (§5.11.4); 5 scenario tests (converge+commit, stall, no-rules, max-iterations, regression-revert) |
| 5.12 Stage 10 QEMU deployment | DONE (host, fabricated ELFs + fake deployer) / NOT VERIFIED–QEMU | `deploy.rs`: artifact scan (ELF magic, recursive), QNX ELF validation (OS/ABI 0x0A/0x09, `e_machine`, Linux-libc marker scan), `Deployer` trait + `SshDeployer` over core SSH; pipeline gating (`--no-qemu` / no Ready instance / no binary) |
| 5.13–5.14 Stages 11–12 | NOT IMPLEMENTED (typed stubs) | `stage_smoke_test`, `stage_report_generation` in `pipeline.rs`; loop/deploy success stops at Stage 10 with exit 3 |

## 2. Pipeline outcome and exit codes

- `Stopped { last_completed: Rebuild | QemuDeployment, … }` → CLI
  exit **3**. The note distinguishes: loop exits (stall / max
  iterations / no matching rules / regression spiral — partial
  port, Stage 12 not implemented), clean build with deployment
  gated off (`--no-qemu`, no running instance, or no binary), and
  successful deployment (`Stage 11 smoke (§5.13) not implemented`).
- `Failed` → exit **2** for validation, **1** for everything else
  (pre-flight, workspace, clone, toolchain, build, deploy/ELF
  validation).
- `--json` prints exactly one JSON object with `status`,
  `last_completed_stage`, `first_build` classification, `clone_sha`,
  `port_branch`, `build_system`, `loop_exit`, `unresolved_count`,
  and `deployment` (instance/remote_dir/artifacts when deployed).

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
foundry port https://github.com/gabime/spdlog
echo "exit=$?"                     # 3 = stopped after Stage 10/loop (expected)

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

# Stage 10 (needs a running QEMU instance from `foundry qemu`):
#   foundry port <url>            # loop success → ELF validation → SSH deploy
#   foundry port <url> --no-qemu  # clean build, deployment skipped
# Verify on the guest: ls /tmp/foundry-port/<repo>/, run the binary.
# Next after that: Stage 11 smoke tests (§5.13) against the deployed binary.
```

Record per run: date, SDP version, `qcc --version` first line, arch,
URL, exit code, `first_build` classification and `loop_exit` from
`--json`, iteration count, and the first real classified error
lines. A §5.7/§5.8 line turns DONE only with that log attached —
especially the first real `CompileErrors` output, against which
the Stage 6 parser (§5.8) must be tuned — and §5.9–§5.12 lines
only when a real loop iteration fixes a real error and the build
(or deployment) succeeds because of it.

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
