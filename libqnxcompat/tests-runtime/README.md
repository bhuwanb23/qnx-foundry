# libqnxcompat runtime validation suite (Phase 16, §16.2)

QNX-side **runtime** tests for the six libqnxcompat modules: they
assert that shim *behaviour* matches Linux semantics at run time on
a real QNX 8.0 instance (QEMU acceptable). This is distinct from
`tests/` (compile/link coverage built in earlier phases): a shim
can compile and link perfectly yet misbehave at runtime — a
timerfd delivering 100 ms late, an epoll dropping edge-triggered
events (§16.2.1).

Status on this host: **authored, not executed** — no `qcc`/SDP or
QEMU image exists here. All current outcomes are **SKIP (not run)**
in `docs/validation/libqnxcompat-runtime.md` until an SDP host runs
the suite. Nothing here has been compiled; the first SDP-host build
may surface syntax fixes, which are harness bugs, not shim results.

## Protocol (§16.2.3)

Each scenario prints exactly one line — `PASS <name>`,
`FAIL <name> (line N)`, or `SKIP <name> (<reason>)` — via
`runtime_harness.h`, followed by `RESULT <program> pass=N fail=M
skip=K`. Exit code is 0 iff no FAIL lines (SKIP does not fail).
**A SKIP means "cannot be validated in this environment", never
"correct"** — every SKIP must be recorded with its reason.

FAILs are categorised when recorded:

- **Semantic error** — behaviour diverges from Linux in a way that
  breaks real applications. Tier A: fix before ship.
- **Performance issue** — correct but too slow (e.g. pulse-latency).
  Document timing; fix or record as known limitation in
  `libqnxcompat/README.md`.
- **Edge-case divergence** — diverges only in a narrow case.
  Document Linux vs shim behaviour precisely; assess app impact.

## Scenarios (§16.2.2)

| Program | Scenarios |
|---|---|
| `test_runtime_epoll.c` | level-triggered basic; edge-triggered basic; EPOLLONESHOT + MOD re-arm; 10 fds / 3 writable; close-without-DEL safety |
| `test_runtime_eventfd.c` | counter accumulates to 8 then EAGAIN; semaphore mode (each read = 1); non-blocking empty read EAGAIN |
| `test_runtime_timerfd.c` | absolute expiry (count 1 + timing window); periodic 20 ms ≈ 5 expiries then EAGAIN; disarm; epoll interaction |
| `test_runtime_memfd.c` | pattern read/write + ftruncate + mmap MAP_SHARED visibility + fstat; anonymity (no `/dev/shmem` entry, name-open fails); fork child reads via inherited fd |
| `test_runtime_misc.c` | getrandom 32 B non-zero/differing; accept4 `SOCK_NONBLOCK` applied + recv EAGAIN; pipe2 `O_CLOEXEC` both ends; `MSG_NOSIGNAL` → EPIPE with no SIGPIPE delivered |
| `test_runtime_sched.c` | sysconf ≥ 1; `sched_setaffinity` CPU 0; readback via shim getter + raw `ThreadCtl(_NTO_TCTL_RUNMASK_GET_AND_SET_64)`; restore all CPUs |

Documented shim differences are **encoded as expectations**, not
discovered as failures (see `libqnxcompat/README.md` “Known
behavioral differences”): epoll ET is best-effort; a stale fd after
close-without-DEL reports `EPOLLERR` (the suite asserts the safety
property — no EBADF return, no crash — which is the §16.2.2 intent);
timerfd timing includes pulse jitter (window widened to
40–1000 ms for a 50 ms timer, measured value printed as `INFO`);
sched readback uses the `_64` ThreadCtl command (QNX 8.0 has no
get-only/32-bit variant).

## Build and run (SDP host)

```sh
make test-runtime          # builds build/x86_64/test_runtime_*
# deploy the six binaries to a QNX 8.0 QEMU instance and run each;
# record the PASS/FAIL/SKIP + RESULT lines into
# docs/validation/libqnxcompat-runtime.md (format there).
```

Each program links the static library directly (like `tests/`), so
no shared-library path is needed at run time. Exit code is the
verdict per program; the `RESULT` line is the record.
