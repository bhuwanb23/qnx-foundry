# Phase 5 Audit — `foundry port` Stages 1–5 (§5.3–§5.7)

Date: 16 Dec 2026. Spec: `docs/plan/phase_5.md`.
Code: `crates/foundry-port/`, `crates/foundry-cli/src/commands/port.rs`,
plus two helpers in `crates/foundry-core/src/git.rs`.

Result: **Stages 1–5 are implemented and host-verified. No real QNX
compile has happened anywhere yet.** This host (Windows) has git but
no QNX SDP 8.0, no `qcc`, and no QEMU, so every line that needs a
real cross-compile is NOT VERIFIED–SDP below, with the exact runbook
to verify it. Stages 6–12 (§5.8–§5.14) remain typed stubs; a run
that finishes Stage 5 exits 3 with `Stopped`, never a fake success.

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
| 5.8–5.14 Stages 6–12 | NOT IMPLEMENTED (typed stubs) | `stage_error_parsing` … `stage_report_generation` in `pipeline.rs` |

## 2. Pipeline outcome and exit codes

- `Stopped { last_completed: InitialBuild, … }` → CLI exit **3**.
  The note distinguishes the §5.7.4 clean-port case from expected
  compile/configure failures (data for Stage 6).
- `Failed` → exit **2** for validation, **1** for everything else
  (pre-flight, workspace, clone, toolchain, build tool-not-found).
- `--json` prints exactly one JSON object with `status`,
  `last_completed_stage`, `first_build` classification, `clone_sha`,
  `port_branch`, and `build_system`.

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

## 4. SDP verification runbook (to turn NOT VERIFIED into DONE)

On a Linux/macOS host with QNX SDP 8.0 sourced and QEMU available
later (Stages 6+ need it; Stages 2–5 do not):

```sh
source $QNX_HOST/usr/bin/qnx-env.sh
qcc --version                      # record for the evidence log
cargo test --workspace --locked    # recording-runner suite still green
foundry doctor                     # qcc/git/cmake must pass

# CMake fixture (real): expect clone → detection (CMake) →
# toolchain file written → cmake configure/build actually run by qcc.
foundry port https://github.com/gabime/spdlog
echo "exit=$?"                     # 3 = stopped after Stage 5 (expected)

# Inspect the evidence:
#   ~/.local/share/qnx-foundry/workspaces/spdlog-<hash>/repo/build/qnx/qnx-toolchain.cmake
#   git -C <workspace>/repo branch --show-current   # qnx-port/<date>
#   git -C <workspace>/repo log --oneline -1        # == recorded clone SHA

# Meson / Autotools / Make fixtures, one each:
foundry port https://mesonbuild.com/<some-c-project>   # meson.build at root
foundry port https://github.com/zlib-ng/zlib-ng        # autotools (5.18 target)
foundry port <a plain-Makefile C project URL>          # make injection path
```

Record per run: date, SDP version, `qcc --version` first line, arch,
URL, exit code, `first_build` classification from `--json`, and the
first classified error lines if any. A §5.7 line turns DONE only with that
log attached — especially the first real `CompileErrors` output,
which is the input Stage 6 (§5.8) will be built against.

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
