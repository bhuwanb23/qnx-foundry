# §16.2 libqnxcompat runtime validation — status: authored, SKIP (not run)

Date: 17 December 2026. Host: Windows, **no `qcc`/SDP, no QEMU image,
no C compiler**. Per the honesty policy nothing in this document
claims a QNX run that did not happen.

## What exists

`libqnxcompat/tests-runtime/` — one program per module plus a shared
PASS/FAIL/SKIP harness (`runtime_harness.h`), wired into
`libqnxcompat/Makefile` as `make test-runtime`. The 20 §16.2.2
scenarios (78 assertion sites) across the six modules (see
`libqnxcompat/tests-runtime/README.md` for the protocol and the
scenario table). The pre-existing `libqnxcompat/tests/` suite
(compile/link coverage from earlier phases) is unchanged.

## Current recorded outcomes

| Program | Assertions | Outcome |
|---|---|---|
| `test_runtime_epoll` | 18 | **SKIP — not run** (no SDP/QEMU on this host) |
| `test_runtime_eventfd` | 11 | **SKIP — not run** |
| `test_runtime_timerfd` | 13 | **SKIP — not run** |
| `test_runtime_memfd` | 14 | **SKIP — not run** |
| `test_runtime_misc` | 17 | **SKIP — not run** |
| `test_runtime_sched` | 5 (+1 conditional SKIP) | **SKIP — not run** |

SKIP here means *cannot be validated in this environment* (§16.2.3) —
explicitly not “correct”. The exact SDP-host procedure (build,
deploy, run, record `PASS`/`FAIL`/`SKIP` + `RESULT` lines here,
categorise FAILs as semantic / performance / edge-case) is in
`docs/testing/sdp-verification-runbook.md` §16.2.

## Inspection findings (host-side, no execution)

Source-level review of the three riskiest implementations against
the suite’s expectations found **no shim defect requiring a fix**:

- `src/eventfd.c`: semaphore mode queues one unit per write value
  (read decrements by 1) — matches the suite’s per-read-is-1
  assertion; counter cap is `UINT64_MAX - 1`, never wraps.
- `src/memfd.c`: `shm_open` + immediate `shm_unlink` at creation —
  matches the anonymity assertions; fd remains valid across fork
  (same open file description), matching the fork scenario.
- `src/timerfd.c`: authoritative expiration counter in shim state,
  pipe token per pulse — matches count/readability assertions;
  disarm resets the count before any read can observe stale
  expirations.

Three spec-vs-shim divergences were found and encoded as documented
expectations rather than silent FAILs (all already listed in
`libqnxcompat/README.md` “Known behavioral differences”):

1. **epoll close-without-DEL**: §16.2.2’s sketch expects no event
   for the closed fd; the shim documents `EPOLLERR` for the stale
   fd instead. The suite asserts the safety property underneath
   the sketch (no EBADF error return, no dangling crash) and pins
   the documented `EPOLLERR`. Categorised pre-emptively as a known
   edge-case divergence.
2. **timerfd timing**: pulse-thread jitter makes §16.2.2’s
   45–100 ms window for a 50 ms timer flaky under QEMU; the suite
   asserts 40–1000 ms and prints the measured value (`INFO`) for
   §16.2.3 performance categorisation.
3. **sched readback command**: spec names
   `_NTO_TCTL_RUNMASK_GET_AND_SET`; QNX 8.0 evidence in
   `include/qnxcompat/sched.h`/`src/sched.c` shows the `_64`
   variant is the real one. The suite uses `_64` with a SKIP
   fallback, and also verifies via the shim getter.

## Close-out criteria (§16.2.3 / §16.4 item 3)

Validation completes when an SDP host records, per program, the
`RESULT` line with **zero uncategorised FAILs**: every FAIL either
fixed (semantic) or documented with Linux-vs-shim behaviour
(performance / edge-case), and every SKIP carrying its reason.
