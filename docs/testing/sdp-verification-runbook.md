# SDP Verification Runbook — closing every NOT VERIFIED item

Everything in this repository that could not be proven on the
development host (Windows, no C compiler, no QNX SDP) is collected
here as executable-against-a-real-host steps. One pass on a
licensed **QNX SDP 8.0** host (Linux or macOS) flips each item
from NOT VERIFIED to verified. Estimated wall time: under an hour
excluding image builds.

## 0. Prerequisites

- Linux/macOS host with licensed QNX SDP 8.0, SDP environment
  sourced (`source $QNX_HOST/qnxsdp-env.sh` or your installer's
  equivalent), so `qcc`, `q++`, `mkifs`, `traceprinter` are on PATH
  and `QNX_HOST`/`QNX_TARGET` point at the real SDP.
- Rust 1.94 (`rust-toolchain.toml` pin), `git`, `cmake`, `gcc`.
- A QNX 8.0 x86_64 disk/IFS image for QEMU. Build one from the
  demo buildfile, e.g.:

  ```sh
  mkifs demo/foundry-demo.buildfile ~/images/qnx800.ifs
  # (or reuse an existing BSP image; record which one you used)
  ```

Sanity gate first — this must be READY (exit 0) before anything
below means much:

```sh
cargo build --workspace --locked
./target/debug/foundry doctor            # expect READY, exit 0
./target/debug/foundry doctor --json | head -30
```

## 1. Port binary layer — IT-PORT-001..010 full pipeline (§12.4)

Needs `gcc` + `cmake` + `qcc` + `git` (the test gates on all
four). On the dev host these tests SKIP; here they must RUN.

```sh
cargo test -p foundry-cli --test port
# expect: 10 passed; 0 failed
#   - IT-PORT-001: all 37 rule IDs in the report coverage matrix
#   - IT-PORT-002: patched landmarks in the workspace clone
#   - IT-PORT-006: [qnx-port] commits apply via git am
#   - IT-PORT-007: markdown/html/json report files well-formed
#   - IT-PORT-010: platform.c sys/epoll.h untouched inside
#     #ifdef __linux__; report JSON suppressed_by_guard lists it
```

If this fails, capture the failing test output verbatim — it is
the first real-toolchain evidence either way. Also run the
in-process layer (already green offline, must stay green):

```sh
cargo test -p foundry-port                       # expect all ok
```

## 2. QEMU lifecycle — IT-QEMU-001..004 online legs (§12.7)

```sh
export FOUNDRY_QEMU_TEST=1
export FOUNDRY_QEMU_IMAGE=~/images/qnx800.ifs   # from step 0
export FOUNDRY_QEMU_HELLO_BIN=$PWD/demo/hello-qnx/bin/x86_64/hello-qnx  # after step 4

cargo test -p foundry-cli --test qemu
# expect: 4 passed
#   - IT-QEMU-001: boot → READY poll → port ranges → stop
#   - IT-QEMU-002: deploy + test PASS
#   - IT-QEMU-003: twin instances get distinct SSH/QMP ports
#   - IT-QEMU-004: stale-state recovery (also passes offline)
```

Manual cross-checks worth doing once by hand:

```sh
./target/debug/foundry qemu boot demo1 --image ~/images/qnx800.ifs
./target/debug/foundry qemu status demo1      # READY, ssh hint shown
./target/debug/foundry qemu shell demo1       # guest shell opens
./target/debug/foundry qemu stop demo1        # state STOPPED or removed
```

## 3. Trace — IT-TRACE-001 online leg (§12.8)

Needs host `traceprinter` (in `$QNX_HOST/usr/bin`) plus a built
tracelogger workload binary (step 4):

```sh
export FOUNDRY_QEMU_TRACE_BIN=$PWD/demo/trace-wl/bin/x86_64/trace-wl
cargo test -p foundry-cli --test trace
# expect: all passed (stub test runs on Unix; online leg captures
# a 20 s trace, summary total_events > 0, check verdict
# NORMAL or WARNING — TC-004 expected on the workload)
```

## 4. libqnxcompat + demo workloads (§11, Phase 4)

```sh
make -C libqnxcompat                 # static + shared, x86_64/aarch64le per Makefile
make -C libqnxcompat test            # tests/test_*.c if the Makefile wires them
make -C demo                         # hello-qnx, resmgr, trace-wl binaries
```

Then run hello-qnx on the guest (`qemu deploy`/`test` from
step 2, or the generated `scripts/qemu-boot.sh` in a scaffolded
project). Expected: slog2 severity lines appear in the guest
log; resmgr client reports its 7-test sequence passing;
trace-wl produces kernel events during a step-3 capture.

Image assembly check (Phase 11 §11.4):

```sh
mkifs demo/foundry-demo.buildfile /tmp/foundry-demo.ifs   # expect clean build
./target/debug/foundry analyze buildfile demo/foundry-demo.buildfile --ci   # expect exit 0 CLEAN
```

## 5. Scaffold qcc gate + wizard TTY (§12.3, Phase 3)

```sh
./target/debug/foundry scaffold app gate-check --no-git --build-test
# expect: "Build test: ..." success line (real qcc compile), exit 0

./target/debug/foundry scaffold        # interactive wizard on a real TTY
# answer the prompts; expect the same tree as the flag-driven form
diff -r gate-check <wizard-output>     # expect only name-dependent diffs
```

All four templates: repeat `--build-test` for `resmgr`,
`service`, `port`.

## 6. Dashboard on a real TTY (§12.9 leftovers)

The binary smoke tests cover non-TTY refusal and validation.
On a terminal ≥80×24 run through the spec checklist manually:

1. `foundry dashboard` at 120×40 — starts <2 s, four panels render.
2. Press `q` — exits 0, terminal back in cooked mode (prompt sane).
3. Resize below 80×24 — minimum-size guard refuses/keeps rendering sanely.
4. `foundry dashboard --test-panic` — process dies but the terminal
   is restored (no raw-mode leak; `reset` not needed).

In-process coverage (already green offline, re-run to confirm):

```sh
cargo test -p foundry-dashboard
```

## 7. Recording outcomes (how NOT VERIFIED flips to verified)

For each item, append evidence — do not edit history:

1. **Completion audit**: in `docs/architecture/completion-audit.md`,
   move the item's row from NOT VERIFIED to Verified and add
   date + host (`SDP 8.0, <machine>, <date>`) + the exact command
   output excerpt.
2. **Registry**: in `docs/testing/integration-test-registry.md`,
   update the row's Status to note the online pass (keep the
   gate — CI without SDP must still skip cleanly).
3. **Phase audits**: add a short "SDP verification" addendum at
   the end of the relevant `docs/architecture/phase*-audit.md`
   (phase4 for libqnxcompat, phase5 for the porter binary layer,
   phase8/9/10/11 for qemu/trace/dashboard/demo).
4. **Failures**: a failing step is a bug report against this
   runbook's expectations — record output verbatim, fix forward,
   and note the fix commit in the same addendum. Fixture changes
   require `checksums.json` regeneration + a
   `tests/fixtures/CHANGELOG.md` entry (IT-FIXTURE-001 enforces).

## 8. Phase 16 §16.1 — porter trials, stages 3–4 (per library)

The offline trials (`docs/validation/<library>.md`) cover stages
1–2 only (detection + matcher/patcher on harvested diagnostics).
Stages 3–4 below close them on an SDP host. Pinned refs are
recorded in each validation report; re-pin to those exact refs
(depth-1 clones used for the trials).

For **each** of spdlog, libuv, nlohmann/json, abseil-cpp,
mosquitto:

```sh
# Stage 3 — qcc convergence loop (the full pipeline minus QEMU).
# Time it: the §16.5.1 targets are spdlog < 3 min, libuv < 8 min
# (excluding QEMU boot).
time foundry port <url>@<pinned-ref> --no-qemu
# expect: verdict recorded; compare rules fired / iterations /
# unresolved against the offline report's JSON. Divergence is a
# finding, not a failure of the runbook — append it to the
# validation report (stage-3 addendum) verbatim.

# Stage 4 — deploy + smoke test on the guest.
foundry qemu boot demo            # once, stays running
time foundry port <url>@<pinned-ref> --qemu-instance demo --smoke-test
# expect: deployment record + smoke verdict in the report;
# note the dev-mode (SSH-user) smoke caveat from §12.7 if used.
```

Recording format (append one row per library to the Phase 16
closure in `docs/architecture/completion-audit.md`):

| Library | Pinned ref | Stage 3 verdict + wall time (date/host) | Stage 4 smoke verdict | vs offline trial |
|---|---|---|---|---|
| spdlog | | | | |
| libuv | | | | |
| nlohmann/json | | | | |
| abseil-cpp | | | | |
| mosquitto | | | | |

Header-only note (nlohmann/json): expect the CLEAN assessment
("No violations found…", §16.4.2) — a header compile-check
instead of a binary smoke test is the correct stage-4 outcome.

## 9. Phase 16 §16.2 — libqnxcompat runtime suite execution

The suite is authored at `libqnxcompat/tests-runtime/` (78
assertion sites, 20 scenarios, PASS/FAIL/SKIP protocol) and was
**not executed** during Phase 16 (no C compiler on the dev host;
all outcomes SKIP). On the SDP host:

```sh
make -C libqnxcompat test-runtime        # builds build/test_runtime_*.c
for t in libqnxcompat/build/test_runtime_*.c; do :; done  # (list built exes)
for exe in libqnxcompat/build/test_runtime_*; do
  foundry qemu deploy demo "$exe" --dest "/tmp/$(basename $exe)" --chmod +x
  foundry qemu test demo "/tmp/$(basename $exe)"
  # record the RESULT line + any FAIL lines verbatim
done
```

Expected: `RESULT <prog> pass=N fail=0 skip=K` per program
(skip only where the harness documents a conditional: sched
readback without `_NTO_TCTL_RUNMASK_GET_AND_SET_64`, and the
epoll close-without-DEL safety property which asserts
no-EBADF rather than the spec-sketch event — see
`docs/validation/libqnxcompat-runtime.md` for the three encoded
divergences). Categorise every FAIL per §16.2.3 (Tier A semantic
/ timing jitter / environment) in the addendum; a Tier A FAIL
blocks flipping §16.2 to verified. Repeat for aarch64le when a
guest image is available.

## 10. Phase 16 §16.3/§16.5.5 — dashboard TTY checklist (extends §6)

On a real TTY ≥ 120×40 (plus one resize step), in addition to §6:

1. **Freshness honesty:** boot a QEMU instance while the
   dashboard runs — the QEMU panel must not flash STALE during a
   slow poll; poller dots show POLLING→FRESH, and STALE appears
   only after a completed poll returns old data.
2. **Staggering:** with `--perf`, watch frame times during a
   port job — no periodic 4-panel refresh burst spikes.
3. **Resize:** drag the terminal smaller/larger mid-run — no
   blank frame; below minimum size shows the inline message;
   with a modal open, field values survive the resize.
4. **Modals:** open each form (boot/port/scaffold) — Tab cycles
   fields then Confirm/Cancel stops; ←/→ cycles dropdowns;
   typing shows inline validation immediately; Enter on Cancel
   dismisses; Esc dismisses.
5. **Perf recording:** launch `foundry dashboard --perf`, record
   (a) time-to-first-frame from process start (target < 500 ms),
   (b) action-bar frame stats after 60 s idle and 60 s under a
   running port job (target p99 < 10 ms; the overlay shows
   avg + last — note the rolling-window caveat when reporting).

Record: host, terminal size, TTF ms, idle/under-load frame
stats, pass/fail per numbered item.

## What this runbook does not cover

- Phase 16 hardening *execution* is covered by §§8–10 above
  (offline halves are done and committed under
  `docs/validation/`); the SDP/TTY executions themselves remain
  gated on a licensed host.
- Phase 17 stretch goals (library registry, batch porting, VS Code
  extension) — future directions, not verification debt.
