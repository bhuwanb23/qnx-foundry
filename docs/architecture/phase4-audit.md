# Phase 4 Audit — `libqnxcompat` Spec vs Code vs Proof

Date: 16 Dec 2026. Spec: `docs/plan/phase_4.md` (858 lines).
Code: `libqnxcompat/`.
Result: **4.1–4.12, 4.14 and the library side of 4.13 are implemented in
source and docs. The QNX build, QNX test runs and the `foundry port`
integration are not proven on this host. Phase 4 is therefore NOT green
yet (section 4.15).**

Nothing here claims a QNX build or a QEMU run: this host has no QNX SDP
8.0, no `qcc`, no QEMU and no C compiler. The only checks run were GNU
Make dry runs (`make -n` with fake `CC=true AR=true`) and Python
structure checks.

**Closure pass (16 Dec 2026, host-closable scope):** the 4.12 coverage
matrix in section 5 maps every spec bullet to TAP checks; gaps found
there were closed (27 new `check()` sites, 357 total by the structural
counter, plus `tests/test_smoke.c`). Static review fixed: epoll
edge-triggered not-ready state recording, one-shot disarm on a
non-reported edge, `EPOLLWAKEUP` silently accepted, `FD_CLOEXEC`
applied unconditionally by epoll/eventfd/timerfd creation, a timerfd
teardown data race, and `sched_getaffinity` zeroing. Everything still
requiring `qcc`/QNX remains NOT VERIFIED with the runnable pack in
section 6; 4.13 remains BLOCKED on Phase 5.

## 1. Sub-phase audit

| Spec | State | Evidence |
|---|---|---|
| 4.1 Design philosophy | Done | Source-level library, design principles, non-goals and boundaries in `README.md` and `include/qnxcompat/qnxcompat.h` |
| 4.2 API coverage and fidelity | Done in code | Eight API groups covered; fidelity and named exclusions in `README.md` coverage table and headers |
| 4.3 Internal architecture | Done | `src/internal/fd_table.h`, `src/internal/fd_io.h`, `src/fd_table.c`: sparse per-FD state table, weak `close()` interposer, `libqnxcompat_close_internal()`; `tests/test_fd_table.c` includes 4-thread concurrency and double-close `EBADF` |
| 4.4 epoll | Done in code | `src/epoll.c`, `include/qnxcompat/epoll.h`, `tests/test_epoll.c` (80 checks): create/ctl/wait, level, edge, one-shot, MOD re-arm, DEL, `EPOLLOUT`, `EPOLLERR`/`EPOLLHUP` (also when not requested), timeouts 0/positive/-1 blocks, `maxevents`, 100 fds past capacity 64, two-thread waits. `EPOLLERR`/`EPOLLHUP` masking bug fixed during this audit |
| 4.5 eventfd | Done in code | `src/eventfd.c`, `include/qnxcompat/eventfd.h`, `tests/test_eventfd.c` (54 checks): counter, three-write accumulation, semaphore, helpers, `UINT64_MAX` `EINVAL`, overflow `EAGAIN` no wrap, poll/epoll, blocking read |
| 4.6 timerfd | Done in code | `src/timerfd.c`, `include/qnxcompat/timerfd.h`, `tests/test_timerfd.c` (82 checks): clocks, flags, one-shot, repeating (10 ms/50 ms), disarm before fire, re-arm, `ABSTIME` past and 100 ms future, gettime, poll/epoll, five independent timers |
| 4.7 memfd_create | Done in code | `src/memfd.c`, `include/qnxcompat/memfd.h`, `tests/test_memfd.c` (22 checks): unlinked shm object, 1 MiB pattern through two mappings, fstat size, 10 independent fds, `MFD_CLOEXEC`, `MFD_HUGETLB`/unknown `EINVAL`, anonymity (no shm name, `shm_open` fails, double close `EBADF`) |
| 4.8 misc APIs | Done in code | `src/misc.c`, `include/qnxcompat/misc.h`, `tests/test_misc.c` (42 checks): getrandom (32 B, 64 B, 1 MiB chi-square, 4 threads, flags/errors), accept4 together and one flag at a time, native pipe2 together and one flag at a time, socket flags, `send`/`sendmsg` `MSG_NOSIGNAL` |
| 4.9 sched affinity | Done in code | `src/sched.c`, `include/qnxcompat/sched.h`, `tests/test_sched.c` (24 checks): default all CPUs, set/get CPU 0, `getpid()`, restore, invalid CPU/bit >63/empty/NULL/small size, other pid `EPERM`, worker-thread isolation; 64-bit `ThreadCtl` runmask |
| 4.10 Public headers | Done; Linux compile not verified | Eight headers under `include/qnxcompat/`, unique include guards, inline docs for every public function; module headers pass through on non-QNX hosts. Guard/doc checks passed by Python; no C compiler here to compile a Linux passthrough test |
| 4.11 Build system | Done; real `qcc` build not verified | `Makefile`: per-arch rules (`arch_rules` defined before `foreach/eval`), static + shared for `x86_64` and `aarch64le`, `install DESTDIR` guard and per-arch layout, wildcard sources/headers/tests, `DEBUG=1`, help. `make -n` dry runs with `CC=true AR=true` show both target flags (`-Vgcc_ntox86_64`, `-Vgcc_ntoaarch64le`) and 7 test rules |
| 4.12 Tests | Written; QNX run not verified | Eight C TAP programs (incl. `test_smoke.c`), 357 `check()` sites by structural counter; every 4.12.3–4.12.9 bullet mapped in section 5. None compiled or run on QNX here |
| 4.13 Integration with `foundry port` | Library side done; port pipeline BLOCKED | `include/qnxcompat/api.h` umbrella include for shim mode; `README.md` has the shim-vs-patch decision guide and exact build/include/link changes. `crates/foundry-port/src/lib.rs` is still the Phase 0 skeleton and `Commands::Port` in `crates/foundry-cli/src/commands/mod.rs` is a stub that exits with "built in Phase 5"; `--fix-strategy shim` is not implemented yet |
| 4.14 Documentation | Done | `README.md` (382 lines) has What it is, API coverage table, Quick start (5 steps), API reference, foundry shim/patch guide, consolidated Known behavioral differences, Building from source, Running the tests, Contributing. `tests/README.md` lists test coverage by section |
| 4.15 Definition of Done | NOT GREEN | Every QNX-required line is unverified; see section 2 |

## 2. Phase 4.15 Definition of Done status

### Build verification

| DoD line | Status | Evidence / blocker |
|---|---|---|
| `make all` builds static and shared for x86_64, zero errors and warnings | **NOT VERIFIED** | No `qcc`/SDP 8.0. Only `make -n` dry run with `CC=true AR=true`; it expands the expected compile/archive/link rules |
| `make all` builds static and shared for aarch64le, zero errors and warnings | **NOT VERIFIED** | Same; dry run shows `-Vgcc_ntoaarch64le` |
| `make install` installs headers and libraries to a test prefix | **NOT VERIFIED** (dry run only) | `make -n install DESTDIR=... ARCH=aarch64le` shows headers to `<path>/include/qnxcompat/` and libs to `<path>/lib/` and `<path>/lib/<arch>/`; `api.h` is covered by the `*.h` copy |
| Simple program includes `<qnxcompat/qnxcompat.h>` and links `libqnxcompat.a` | **NOT VERIFIED** | `tests/test_smoke.c` includes both `<qnxcompat/api.h>` and the master header and is built by `make test`; installed-prefix compile is step 6.4 of the pack. No compile happened here |

### API correctness on QNX 8.0 via QEMU

All lines are **NOT VERIFIED**: the test programs exist and pass Python
structure checks, but nothing was compiled or run on QNX/QEMU.

| DoD line | Test program |
|---|---|
| All epoll test cases pass | `tests/test_epoll.c` |
| All eventfd test cases pass | `tests/test_eventfd.c` |
| All timerfd test cases pass | `tests/test_timerfd.c` |
| All memfd_create test cases pass | `tests/test_memfd.c` |
| All getrandom test cases pass | `tests/test_misc.c` |
| All accept4 and pipe2 test cases pass | `tests/test_misc.c` |
| All sched_setaffinity test cases pass | `tests/test_sched.c` |

### Thread safety

**NOT VERIFIED on QNX.** Thread cases exist:
- `tests/test_fd_table.c`: 4 concurrent threads.
- `tests/test_misc.c`: 4 threads call `getrandom()` concurrently.
- `tests/test_epoll.c`: two threads wait on one epoll fd.
- `tests/test_eventfd.c`: blocking reader thread plus main writer.
- `tests/test_sched.c`: worker thread affinity isolation.
- `tests/test_timerfd.c`: QNX pulse thread wakes the emulated timer.

No QNX run means no proof of no crashes, deadlocks or corruption.

### Integration

| DoD line | Status | Evidence / blocker |
|---|---|---|
| `foundry port --fix-strategy shim` adds libqnxcompat to a test project and it compiles | **BLOCKED** | `foundry port` is a Phase 5 stub; the Phase 4 library provides `include/qnxcompat/api.h`, static/shared libs and install layout. The pipeline itself must be built in Phase 5 and then tested with a real project |
| epoll emulation works with timerfd (timerfd fd pollable via emulated epoll) | **NOT VERIFIED** | Code path exists: `src/epoll.c` waits on target fds with `poll()`, and `src/timerfd.c` backs readiness with a pipe. `tests/test_timerfd.c` has the emulated-epoll check; not run on QNX |
| eventfd emulation works with epoll (eventfd fd pollable via emulated epoll) | **NOT VERIFIED** | Same; `tests/test_eventfd.c` has the emulated-epoll check; not run on QNX |

### Headers

| DoD line | Status | Evidence |
|---|---|---|
| All headers have correct include guards | **DONE** | Python check: 8 of 8 headers have matching `#ifndef`/`#define` guards, all unique |
| Linux passthrough works: `<qnxcompat/epoll.h>` compiles on Linux and uses native epoll | **NOT VERIFIED** | Header has the `#ifndef __QNX__` passthrough to `<sys/epoll.h>`; no C compiler exists on this host to compile it |
| All public functions have documentation comments | **DONE by inspection** | Each declared function has description, parameters, return/`errno`, known differences and an example in its header |

### Documentation

| DoD line | Status | Evidence |
|---|---|---|
| Library README has API coverage table, quick start, known differences | **DONE** | `libqnxcompat/README.md`; section keyword check passed |
| All known behavioral differences from Linux are documented | **DONE** | Consolidated section in `README.md` covers epoll, eventfd, timerfd, accept4, pipe2, `MSG_NOSIGNAL`, socket flags, affinity, memfd_create, getrandom and `close()` |

## 3. What is still needed to close Phase 4

Run the verification pack in section 6 on a host with QNX SDP 8.0 and
a QNX 8.0 QEMU target: both-arch build, install to a test prefix,
installed-prefix smoke link, all eight TAP programs on the guest,
and the Linux passthrough probe. Record every exit code in the
evidence template (6.7); a helper or DoD line is green only after
its QNX test passes. For 4.13, implement `foundry port
--fix-strategy shim` in Phase 5 and run its integration test on a
test project (acceptance test defined in section 1, row 4.13).

## 4. Decisions and plan corrections recorded in Phase 4

- QNX 8.0 libc already provides `pipe2()`; no wrapper or redeclaration is
  added. QNX provides `epoll`/`eventfd` only as separate port libraries,
  so the library supplies its own emulations.
- Affinity uses the 64-bit `ThreadCtl` runmask
  (`_NTO_TCTL_RUNMASK_GET_AND_SET_64`); the plan's 32-bit
  `_NTO_TCTL_RUNMASK_GET` does not exist in QNX 8.0.
- `TFD_TIMER_CANCEL_ON_SET` is defined as 2 (Linux `1 << 1`) and is
  rejected with `EINVAL` because QNX has no clock-set cancellation.
- `eventfd` write of `UINT64_MAX` returns `EINVAL` (Linux and section
  4.5.6); overflow past `UINT64_MAX - 1` returns `EAGAIN` or blocks and
  never wraps. Section 4.12.4's wording that `UINT64_MAX` gives `EAGAIN`
  conflicts with Linux and was not followed.
- `struct epoll_event` is packed on x86_64 (12 bytes) and naturally
  aligned on aarch64le (16 bytes), matching the Linux ABI.
- `EPOLLERR` and `EPOLLHUP` are always reported even when not requested,
  as the Linux `epoll_ctl` man page specifies (fixed in this audit).
- `foundry port` is a Phase 5 feature; Phase 4.13 delivers the
  `qnxcompat/api.h` shim header, build/install layout and the user
  decision guide, not a partial port engine.

## 5. Section 4.12 coverage matrix (closure audit, 16 Dec 2026)

Every 4.12 bullet mapped to TAP checks. "Covered" means a `check()`
exercises it; on-QNX execution is still pending for all rows (see
section 6 runbook). Gaps found in this pass were closed in the same
change; nothing below was waived silently.

### 4.12.3 epoll (`tests/test_epoll.c`)

| Spec bullet | Status |
|---|---|
| ADD readable pipe, write, wait reports readable | Covered (level-triggered) |
| `EPOLLOUT` writable reported | Covered |
| `EPOLLERR` on a socket error condition | Covered (refused connect; also closed-fd POLLNVAL) |
| `EPOLLET` fires only on transitions | Covered for observable transitions; drain must be observed by a wait (documented best-effort limit, 4.4.5). Test sequence and `epoll_wait` not-ready state recording fixed in this pass |
| `EPOLLONESHOT` does not fire twice | Covered |
| `EPOLL_CTL_MOD` re-arms one-shot | Covered |
| `EPOLL_CTL_DEL` removes interest | Covered |
| `maxevents` limiting | Covered (8 of 100, then all 100) |
| Timeout 0 / positive / -1 | Covered (0 immediate, 40 ms waits, -1 blocks until write) |
| Concurrent `epoll_wait`, two threads | Covered |
| 100 fds (resize past 64) | Covered |
| `EPOLL_CLOEXEC` set only when requested | Covered (set + clear checks; unconditional-cloexec defect fixed) |
| `EPOLLWAKEUP` unsupported | Covered (`EINVAL`; previously silently accepted) |

### 4.12.4 eventfd (`tests/test_eventfd.c`)

| Spec bullet | Status |
|---|---|
| Counter write/read round trip | Covered |
| Three writes accumulate | Covered (3+4+5=12) |
| Semaphore: write 3, three reads of 1 | Covered (plus write-5 poll sequence) |
| Overflow | Covered: `UINT64_MAX` write is `EINVAL` (Linux/4.5.6, deviation from 4.12.4 wording); past `UINT64_MAX-1` is `EAGAIN` non-blocking and blocks in blocking mode (condvar path now tested) |
| Non-blocking empty read `EAGAIN` | Covered |
| `poll()` interop | Covered |
| Emulated epoll interop | Covered |
| `EFD_CLOEXEC` set only when requested | Covered (set + clear checks; defect fixed) |

### 4.12.5 timerfd (`tests/test_timerfd.c`)

| Spec bullet | Status |
|---|---|
| One-shot 50 ms reads count 1 | Covered (100 ms one-shot reads 1) |
| Repeating 10 ms over ~50 ms reads ~5 | Covered with tolerance (60 ms wait, count 2..20) |
| `timerfd_gettime` remaining ≈ set value | Covered (10 s, asserts 8..10 s) |
| `CLOCK_REALTIME` and `CLOCK_MONOTONIC` | Covered (both fire; ABSTIME past on REALTIME) |
| `TFD_TIMER_ABSTIME` +100 ms future | Covered (asserts waited ≥ 80 ms) |
| Disarm before fire | Covered (plus pending-count reset) |
| Re-arm with new interval | Covered (one-shot re-arm; repeating counts covered separately) |
| `poll()` / emulated epoll interop | Covered (both) |
| Five independent timerfds | Covered |
| `TFD_CLOEXEC` set only when requested | Covered (set check existed; clear check added, defect fixed) |

### 4.12.6 memfd_create (`tests/test_memfd.c`)

| Spec bullet | Status |
|---|---|
| ftruncate 1 MiB, mmap pattern, re-read | Covered |
| Two mmaps share backing storage | Covered |
| `fstat` size reflects ftruncate | Covered |
| No way to reopen a closed memfd | Covered: no `/dev/shmem` entry, internal name `shm_open` fails `ENOENT` while open, and explicit close-then-`fstat`/`close` `EBADF` checks added |
| 10 independent memfds | Covered (independent sizes) |
| `MFD_CLOEXEC` | Covered (set check existed; clear-when-absent check added) |

### 4.12.7 getrandom, 4.12.8 accept4/pipe2 (`tests/test_misc.c`)

| Spec bullet | Status |
|---|---|
| 32 B not all zero | Covered |
| 1 MiB chi-square distribution | Covered (chi² < 400, df 255) |
| `GRND_NONBLOCK` returns data or `EAGAIN` | Covered as documented deviation: returns data, never `EAGAIN` (QNX `/dev/urandom`) |
| 4 threads concurrent | Covered |
| accept4 `SOCK_NONBLOCK` / `SOCK_CLOEXEC` | Covered (together and one at a time, incl. clear checks) |
| pipe2 `O_NONBLOCK` / `O_CLOEXEC` | Covered (native QNX, both ends, clear checks) |

### 4.12.9 sched_setaffinity (`tests/test_sched.c`)

| Spec bullet | Status |
|---|---|
| Set CPU 0, verify on CPU 0 | Covered via `sched_getaffinity` runmask == {0} (the spec's own parenthetical); actual CPU placement is not observable through a portable API |
| Default is all CPUs | Covered |
| Set then get round trip | Covered |
| Invalid CPU → `EINVAL` | Covered (≥ configured count, bit 64, bit 1000) |
| Per-thread isolation | Covered (worker on CPU 0, main unchanged) |

### Thread safety (4.15)

Covered in source: `test_fd_table.c` (4 threads insert/get/remove),
`test_misc.c` (4 getrandom threads), `test_epoll.c` (2 waiters),
`test_eventfd.c` (blocking reader + blocking overflow writer),
`test_sched.c` (worker isolation), `test_timerfd.c` (pulse thread).
None of these has run on QNX yet.

## 6. QNX verification pack (run on SDP 8.0 host; turns 4.15 green)

This pack is the exact procedure that closes the NOT VERIFIED lines.
Run it on a Linux or macOS host with QNX SDP 8.0 installed. Nothing
here has been executed by the Windows closure pass; copy real output
into the evidence template (6.6) and only then tick 4.15 lines.

### 6.1 Preconditions

- SDP 8.0 environment sourced: `QNX_HOST` and `QNX_TARGET` set,
  `qcc` in PATH (`qcc --version` exits 0).
- A QNX 8.0 x86_64 QEMU image with SSH (guest port 22 forwarded).
  aarch64le build is compile-verified only unless an aarch64 image
  is available; say which in the evidence log.
- GNU make. `foundry qemu` (Phase 8) does not exist yet, so deploy
  uses plain `scp`/`ssh` to the forwarded port.

### 6.2 Build both architectures (zero errors, zero warnings)

```sh
source $QNX_HOST/usr/bin/qnx-env.sh   # or your SDP env script; record exact path
make -C libqnxcompat clean
make -C libqnxcompat all              # static + shared, x86_64 and aarch64le
ls -l libqnxcompat/build/x86_64/libqnxcompat.a libqnxcompat/build/x86_64/libqnxcompat.so \
      libqnxcompat/build/aarch64le/libqnxcompat.a libqnxcompat/build/aarch64le/libqnxcompat.so
```

Any warning fails 4.15 build verification; fix it, do not suppress.

### 6.3 Install to a test prefix (both architectures)

```sh
make -C libqnxcompat install DESTDIR=/tmp/qnxcompat-prefix ARCH=x86_64
make -C libqnxcompat install DESTDIR=/tmp/qnxcompat-prefix ARCH=aarch64le
find /tmp/qnxcompat-prefix -type f | sort
# expect: include/qnxcompat/*.h (8 headers incl. api.h),
# lib/libqnxcompat.{a,so} (last ARCH), lib/x86_64/*, lib/aarch64le/*
```

### 6.4 Smoke link against the installed prefix

```sh
qcc -Vgcc_ntox86_64 -std=c11 -Wall -Wextra -D_QNX_SOURCE \
  -I/tmp/qnxcompat-prefix/include \
  libqnxcompat/tests/test_smoke.c \
  /tmp/qnxcompat-prefix/lib/x86_64/libqnxcompat.a -ldl -pthread \
  -o /tmp/test_smoke_installed
```

`test_smoke.c` also builds with `make test` (6.5); this step proves
the installed layout, not just the build tree.

### 6.5 Build and run the TAP tests on QNX

```sh
make -C libqnxcompat test   # builds 8 x86_64 test binaries in build/x86_64/
# deploy each to the guest, e.g.:
scp -P <ssh-port> libqnxcompat/build/x86_64/test_* root@127.0.0.1:/tmp/
ssh -p <ssh-port> root@127.0.0.1 \
  'for t in test_epoll test_eventfd test_timerfd test_memfd \
            test_misc test_sched test_fd_table test_smoke; do \
     echo "== $t =="; /tmp/$t; echo "exit=$?"; done'
```

Every program must print `TAP version 13`, a `1..N` plan, zero
`not ok` lines, and exit 0. Save the full transcript.

### 6.6 Linux passthrough probe (host compiler, Linux only)

```sh
cat > /tmp/passthru.c <<'EOF'
#include <qnxcompat/epoll.h>
#include <qnxcompat/eventfd.h>
#include <qnxcompat/timerfd.h>
#include <qnxcompat/sched.h>
int main(void) { return epoll_create1(0) < 0; }
EOF
cc -Ilibqnxcompat/include -o /tmp/passthru /tmp/passthru.c && echo PASS-THROUGH-OK
```

### 6.7 Evidence template (attach to the 4.15 sign-off)

| Field | Value |
|---|---|
| Date / operator | |
| Host OS + `qcc --version` output | |
| SDP version (version file) | |
| Target arch + QEMU image/version | |
| `make all` result (errors/warnings count) | |
| `make install` result (both ARCH) | |
| Installed-prefix smoke (6.4) result | |
| Per-program TAP + exit code (8 programs) | |
| Linux passthrough probe (6.6) result | |

### 6.8 Known risks to watch during the run

- **Weak interposers under qcc static linking** (`close`, `read`,
  `write`, `send`, `sendmsg`, `socket`): the design assumes the
  library's weak definitions win for application references and
  `dlsym(RTLD_NEXT, …)` reaches libc. `test_fd_table.c` (close
  accounting) and `test_misc.c` (`MSG_NOSIGNAL`) prove or refute
  this first; if they fail, switch those tests to shared-library
  linking before changing semantics.
- **Single-vCPU QEMU images** affect `test_sched.c`: with 1 CPU the
  "invalid CPU" case uses bit 1, and default-mask == {0}; both are
  handled by deriving counts from `sysconf`, but note the vCPU count.
- **TCG timing**: timerfd/epoll timeout assertions already use
  tolerances; a failure under emulation with huge jitter should be
  re-run under KVM before declaring a defect.
- **memfd `FD_CLOEXEC` when flag absent** depends on QNX
  `shm_open` defaults; `test_memfd.c` now asserts it is clear.
- **Edge-triggered epoll** is best-effort by design (4.4.5); the
  test observes the drained state explicitly. A failure there is a
  design-limit result to record, not necessarily a code defect.
