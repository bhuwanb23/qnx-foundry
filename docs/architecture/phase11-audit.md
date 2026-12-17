# Phase 11 Audit — QNX Demo Workloads (§11.0–§11.6)

Implements [docs/plan/phase_11.md](../plan/phase_11.md) in full:
the shared `qcc`/make build infrastructure (§11.0), the three C
demo workloads — hello-qnx slog2 demo (§11.1), `/dev/foundry-demo`
resource manager server+client (§11.2), tracelogger workload
(§11.3) — and the QNX 8 demo buildfile that lints CLEAN under our
own analyzer (§11.4). §11.5 names Phase 12 integration-test
targets (authoring them is Phase 12); §11.6 codelab checkpoints
need no code artifact.

Host constraints for this audit (same as Phases 5–10): Windows, **no
C compiler, no `qcc`, no `mkifs`, no QNX SDP 8.0, no real QEMU** —
so nothing in `demo/` has been compiled or run anywhere. All
verification is headless/structural: source/Makefile content and
call-order assertions, scaffold-template alignment against
`templates/resmgr/src-main.c`, and the analyzer's own CLEAN verdict
on the demo buildfile. Every SDP/QEMU runtime item is marked
NOT VERIFIED below. Honesty policy unchanged: nothing here claims
QNX verification that did not happen.

## What was built

| File | Contents |
|---|---|
| `demo/Makefile` | §11.0 top-level build: `all`/`clean`/`install DESTDIR=` loops over the three workloads with a combined pass/fail verdict |
| `demo/hello-qnx/{Makefile,hello-qnx.c}` | §11.1 slogger2 registration + severity demo (§11.1 sequence below) |
| `demo/resmgr/{Makefile,server.c,client.c}` | §11.2 nine-layer resmgr server + exact-seven-tests client |
| `demo/trace-wl/{Makefile,trace-wl.c}` | §11.3 controller + four trace-pressure workers |
| `demo/foundry-demo.buildfile` | §11.4 QNX 8 image definition; analyzer verdict CLEAN |
| `demo/*/bin/x86_64/…` | Placeholder binaries (text) so BF-STR-002 existence checks pass before `make` on an SDP host overwrites them — see Deviations |
| `crates/foundry-cli/tests/demo.rs` | 9 structural tests: Makefile contract, per-workload token/order/histogram assertions, scaffold alignment, buildfile CLEAN, flawed-sample regression |

The pre-existing intentionally-flawed QNX 7 sample
(`demo/demo.buildfile`, `demo/qnx7-app/`) is untouched and still
verdicts UNSAFE (8 errors / 5 warnings / 8 INFO); a regression test
pins that. No Rust production code changed in this phase — doctor
in particular is untouched (user decision; see Deviations).

## §11.0–§11.6 coverage

- **§11.0 Shared build infrastructure** — per-workload Makefiles
  share one skeleton: `QCC` from `$QNX_HOST/usr/bin/qcc`, `ARCH`
  (default `x86_64`) selecting `-Vgcc_ntox86_64`/`-Vgcc_ntoaarch64le`
  and `bin/$(ARCH)/` output, common flags
  `-std=c11 -Wall -Wextra -g -O0 -D_QNX_SOURCE=1 -I$(QNX_TARGET)/usr/include`,
  sysroot `-L` dirs (`x86_64/lib|usr/lib`, `aarch64le/lib|usr/lib`
  for `ARCH=aarch64` — SDP 8.0 layout), `clean` and
  `install DESTDIR=` targets. Per-workload libs only:
  hello-qnx `-lslog2`; resmgr server `-lresmgr -ldispatch -lio`
  (client: none); trace-wl: none (no `-lpthread` — QNX libc).
  Top-level `demo/Makefile` loops all three with a combined
  verdict line. Content-asserted by tests; `make`+`qcc` never run
  here (NOT VERIFIED).
- **§11.1 Workload 1 hello-qnx** — `slog2_register` ("hello-qnx",
  2 buffers × 1 page) → `log_buf`/`debug_buf` → NOTICE
  registration → INFO pid → WARNING/ERROR synthetic (buffer 0) →
  DEBUG1 (buffer 1) → INFO `sysconf(_SC_NPROCESSORS_ONLN)` → INFO
  uptime via `ClockCycles()` scaled by
  `SYSPAGE_ENTRY(qtime)->cycles_per_sec` → INFO best-effort
  instrumented-kernel check (`pidin info` scan for
  `procnto-smp-instr`, never fatal) → `slog2_reset()`, exit 0;
  failures → stderr diagnostic (ENOMEM variant names the requested
  buffer size; generic variant asks whether slogger2 is running)
  + exit 1. Source-literal histogram matches spec exactly:
  NOTICE 1 / INFO 4 / WARNING 1 / ERROR 1 / DEBUG1 1.
- **§11.2 Workload 2 resmgr** — server mirrors the scaffold
  template's layer order (alignment test compares call-order
  markers against `templates/resmgr/src-main.c`): slog2
  "foundry-resmgr" → `dispatch_create` → func tables →
  `iofunc_attr_init` (S_IFCHR|0666, uid/gid 0) →
  `resmgr_attach("/dev/foundry-demo")` → `dispatch_context_alloc`
  → sigaction SIGTERM/SIGINT → dispatch loop → detach/destroy/
  `slog2_reset`. Custom read returns
  `foundry-demo: status=OK, reads=N, writes=M, uptime=Xs`;
  write counts bytes, `RESET` zeroes both counters. `--daemonize`
  double-fork + `setsid()` after attach, readiness via in-process
  `stat` poll. Client runs the spec's exact seven tests (stat
  0666, open, first-read format, write→counters, RESET→counters,
  close+reopen, ENOTTY-tolerant devctl), prints
  `foundry-demo client: N/7 tests passed`, exits 0 iff 7/7.
- **§11.3 Workload 3 trace-wl** — controller + 4 workers (default
  15 s, argv override): T1 `sched_yield` spinner (DEBUG1/2 s);
  T2 128×1024 B alloc-pattern-verify-free loop (INFO/5 s);
  T3 `ChannelCreate` + receiver thread, `MsgSendPulse` loop,
  deliberate 2 s `nanosleep` pause after 5 s (INFO pause
  start/end, NOTICE/5 s); T4 `timer_create` SIGEV_PULSE timer
  1000 Hz → 100 Hz at 10 s with per-tick sum-of-squares,
  `timer_delete` before channel destroy. Controller waits
  best-effort for `/dev/foundry-demo`, logs 1 s NOTICE summaries,
  joins all workers, exit 0. Designed to trip trace TC-004
  (>50k switches/s) with other checks passing.
- **§11.4 Demo buildfile** — `procnto-smp-instr`; slogger2 first
  (explicit `-b 2048`, `[+abilities=slog2_write]`) → random →
  pipe → io-sock virtio-net + `waitfor /dev/socket` → devc-pty →
  sshd → tracelogger entry, workload binaries under `/proc/boot/`,
  utilities ksh/ls/cat/pidin/slog2info/ifconfig/waitfor.
  `foundry analyze buildfile demo/foundry-demo.buildfile` verdicts
  **CLEAN (no findings), 0 parse errors**; capability table and
  startup order match the spec's eight rows (plus one deviation
  row, below). Pinned by `demo_buildfile_lints_clean`.
- **§11.5 Integration roles** — the commands these workloads feed
  (Phase 7 `analyze logs`, Phase 8 `qemu test`, Phase 9
  `trace check`) already exist; authoring the §11.5 integration
  tests is Phase 12 (out of scope, no code artifact here).
- **§11.6 Codelab checkpoints** — narrative only; the W1 commands
  are already supported. No code artifact by design.

## DoD mapping

Verified on this host (structural, via `crates/foundry-cli/tests/demo.rs`
— 9 tests, all passing):

- Makefile flag/lib/dir contract for all three workloads incl.
  both ARCH variants; top-level combined-verdict loop.
- W1 register config, verbatim severity messages, qtime scaling
  form, `slog2_reset`, exit paths, and the exact spec histogram
  (NOTICE 1 / INFO 4 / WARNING 1 / ERROR 1 / DEBUG1 1).
- W2 server layer-order alignment with the scaffold resmgr
  template plus Layer-1 slog2 ordering; `/dev/foundry-demo`,
  RESET counter semantics, daemonize tokens; client seven-test
  sequence, summary string, exit-code rule.
- W3 worker roles/tokens/constants (15 s default, pause and
  frequency-change points, `timer_delete` before channel destroy).
- §11.4 buildfile: analyzer CLEAN (0/0/0) with capability and
  startup-order tables; flawed QNX 7 sample still UNSAFE
  (regression-pinned, unchanged).
- Workspace tests green (sole exception: the known migrate watch
  flake under full parallel load — passes isolated in 2.42 s, same
  as Phases 6/10); clippy `--workspace --all-targets` clean;
  `foundry doctor` unchanged (exit 2 NOT_READY on this host, as
  before — no doctor code touched).

**NOT VERIFIED** (require SDP 8.0 + QEMU on a demo machine; no
compiler exists on this host):

- Compiling any workload with `qcc` (`make -C demo`), incl. whether
  `buffer_handles[]` and `<sys/slog2.h>` match the real SDP 8.0
  `slog2api.h` (repo templates use the same header/idiom).
- Running hello-qnx and observing the DEGRADED analyze-logs
  verdict; running the resmgr server+client 7/7 sequence on target;
  trace-wl producing a TC-004 WARNING-only `trace check` verdict.
- `mkifs` image assembly and boot of `foundry-demo.buildfile`;
  DHCP/runtime networking; the <5-minute demo sequence timings.

## Deviations

1. **Doctor untouched.** §11.0's claim that `demo/Makefile` is
   doctor's compile test is aspirational: doctor compiles an
   inline `int main(void){return 0;}` in a temp dir
   (`crates/foundry-core/src/doctor/checks/compiler.rs`). User
   decision: leave doctor as-is; recorded as documentation drift.
2. **sshd gains `io_net`.** Spec §11.4 lists sshd abilities as
   `net_config,setuid,slog2_write`, but our capability DB requires
   `io_net` for sshd (BF-SEC-001 ERROR otherwise). Buildfile
   declares all four; the DB is the linter's ground truth.
3. **ksh is the 9th script line.** BF-BP-004 (INFO) requires a
   shell invoked in `[+script]`; the spec's startup list ends at
   sshd (8 rows). `ksh` appended last; rows 1–8 unchanged.
4. **`perms=0750` on DB-unknown entries.** BF-SEC-003 warns on
   world-executable binaries absent from the capability DB running
   as root; utilities/workloads use 0750. DB-known entries keep
   0755.
5. **Placeholder binaries.** `demo/*/bin/x86_64/…` are one-line
   text placeholders so BF-STR-002 existence checks pass;
   `make` on an SDP host overwrites them.
6. **Buildfile-relative paths.** Analyzer resolves host paths
   relative to the buildfile's directory (BF-STR-002), so workload
   entries read `hello-qnx/bin/…`; assemble with
   `mkifs foundry-demo.buildfile` run from `demo/`.
7. **No DHCP `if_up` postload.** The buildfile is CLEAN without
   `[+script_postload]`; runtime DHCP is NOT VERIFIED anyway.
8. **Template order for W2 layers 2–3.** Func tables before
   attributes (scaffold template order), reversing the spec
   parenthetical; alignment test pins the template order.
9. **Attach form.** Template's `resmgr_attach(dpp, …)` form is
   used; the spec's `RESMGR_FLAG_SELF` param does not exist in
   that form. Self-contained device behavior is via the attribute
   flags instead.
10. **In-process readiness.** `--daemonize` polls
    `stat("/dev/foundry-demo")` ≤5 s in-process (the spec's
    external `waitfor` equivalent); no external process needed.
11. **Wait target name.** trace-wl polls `/dev/foundry-demo`
    (the §11.2 device), not the spec text's `/dev/foundry-resmgr`.
12. **devctl tolerance widened.** Client test 7 also accepts
    ENOTSUP (what the template-style server returns) in addition
    to the spec's ENOTTY.
13. **C never compiled.** No C compiler on this host: source
    correctness evidence is careful spec authoring + structural
    tests only. Em-dash strings are verbatim UTF-8 per spec text.
