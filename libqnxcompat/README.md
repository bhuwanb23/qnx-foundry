# libqnxcompat

Linux API compatibility helpers for QNX 8.0, in C11, built with `qcc`.

`libqnxcompat` is a **source-level** compatibility library (Phase 4,
section 4.1): a Linux project is recompiled with `qcc` for QNX and
links this library, so Linux API calls resolve without rewriting
every call site. It is not a Linux binary compatibility layer —
Linux binaries do not run on QNX.

Sources live in `src/`: the FD state table and `close()` interposer
(`fd_table.c`, section 4.3), the one-line wrappers (`misc.c`,
section 4.8: `getrandom`, `accept4`, `send`/`sendmsg` with
`MSG_NOSIGNAL`, `socket` with `SOCK_NONBLOCK`/`SOCK_CLOEXEC`),
`memfd_create`
(`memfd.c`, section 4.7), `epoll` (`epoll.c`, section 4.4),
`eventfd` (`eventfd.c`, section 4.5, shared `read`/`write`
interposers), `timerfd` (`timerfd.c`, section 4.6, QNX pulse
thread), and sched affinity (`sched.c`, section 4.9,
`ThreadCtl` 64-bit runmask).
Headers live in `include/qnxcompat/`: one master header plus one
per module (`epoll.h`, `eventfd.h`, `timerfd.h`, `memfd.h`,
`misc.h`, `sched.h`). On non-QNX hosts each module header passes
through to the native Linux header, so the same source builds on
both platforms (section 4.10). Header contract (section 4.10):
include guards on every header; each header is self-contained;
identifiers load only the emulated APIs; Linux numeric constants
and types match (`eventfd_t` is `uint64_t`, `cpu_set_t` is 128
bytes / 1024 bits, `struct epoll_event` is packed on x86_64 and
naturally aligned on aarch64le like Linux); every declared function
has an inline comment with parameters, return/errno, differences and
an example. `memfd.h` keeps its own Linux-compatible constants
instead of including `<sys/mman.h>`, to avoid unrelated declarations.

Design principles (section 4.1.4): behavioural fidelity first, no
silent failures (bad input returns an error with `errno` set),
thread-safe APIs, every resource freed on close, small footprint
with no allocation in the hot path, static and shared linkage.

API coverage (status at Phase 4 base). The fidelity standard is
section 4.2.2: every man-page behavior that real applications use
must work; only named exclusions may fail, each with `errno` set,
never silently. Two later sections refine section 4.2.2 and win:
section 4.7.6 (sealing accepted, not enforced) and the QNX 8.0
facts below (64-bit runmask, native `pipe2`).

| API group | Status | Known differences |
|---|---|---|
| `getrandom` | implemented (cached `/dev/urandom` fd) | `GRND_NONBLOCK` accepted, never blocks on QNX; `GRND_RANDOM` returns `EINVAL` |
| `accept4` | implemented | flag setting is not atomic with `accept()` |
| `pipe2` | native in QNX 8.0 libc | no wrapper needed on QNX |
| `MSG_NOSIGNAL` (`send`, `sendmsg`) | weak interposer | per-thread `pthread_sigmask` block, not per-call kernel flag |
| `socket` `SOCK_*` flags | weak interposer | flags applied with `fcntl()` after creation |
| `memfd_create` | implemented | `MFD_ALLOW_SEALING` accepted, not enforced (section 4.7.6); `MFD_HUGETLB` rejected `EINVAL` |
| FD table + `close()` | implemented (weak interposer) | app with its own `close()` must call `libqnxcompat_close_internal()` |
| `epoll` | implemented (snapshot + `poll()` base) | level, `EPOLLET` (best effort) and `EPOLLONESHOT` must work (section 4.2.2); `EPOLLEXCLUSIVE` and epoll-fd nesting return `EINVAL`; ET mode can lose one edge (section 4.4.5) |
| `eventfd` | implemented (pipe-backed counter, read/write interposers, `eventfd_read`/`eventfd_write` helpers) | counter and semaphore modes; write of 0 or `UINT64_MAX` gives `EINVAL`; overflow blocks or returns `EAGAIN`, it does not wrap (max `UINT64_MAX - 1`); empty buffer under 8 bytes gives `EINVAL` |
| `timerfd` | implemented (QNX pulse thread + pipe readiness token) | `CLOCK_REALTIME` + `CLOCK_MONOTONIC`, relative + `TFD_TIMER_ABSTIME`, expiration count, readable in `select`/`poll`/`epoll`; `TFD_TIMER_CANCEL_ON_SET` returns `EINVAL`; `write()` returns `EINVAL` |
| `sched_setaffinity` / `sched_getaffinity` | implemented (`ThreadCtl` 64-bit runmask) | `pid==0`/`getpid()` only (other pids return `EPERM`); `pid==getpid()` changes the calling thread; a bit above 63, a bit above the CPU count or an empty mask returns `EINVAL`; the mask must match a QNX cluster (all CPUs or one CPU by default) |

QNX 8.0 facts (checked against QNX docs; they correct the plan doc):
QNX libc already ships `pipe2()`. QNX ships `epoll`/`eventfd` only
as separate port libraries (`-lepoll`, `-leventfd`), not in libc.
Affinity uses the 64-bit `ThreadCtl` runmask
(`_NTO_TCTL_RUNMASK_GET_AND_SET_64`); the plan's 32-bit
`_NTO_TCTL_RUNMASK_GET` does not exist.

Explicit non-goals (section 4.1.5): no `inotify`, no Linux-only
socket options (`TCP_FASTOPEN`), no `/proc`/`/sys` emulation, no
binary compatibility, no `fork()` semantic emulation, no Linux
`madvise`/`MAP_POPULATE` emulation, no sealing enforcement.

Build (needs SDP 8.0):

```sh
source $QNX_HOST/usr/bin/qnx-env.sh   # or your SDP env script
make -C libqnxcompat                  # all: static + shared, x86_64 + aarch64le
make -C libqnxcompat static           # static libraries only
make -C libqnxcompat shared           # shared libraries only
make -C libqnxcompat install DESTDIR=/path/to/sysroot [ARCH=x86_64|aarch64le]
make -C libqnxcompat test             # builds x86_64 tests; run on QNX/QEMU
make -C libqnxcompat clean
make -C libqnxcompat DEBUG=1          # add -g -O0 (release -O2 has no -g)
```

Why make, not CMake: the library has one source directory and no
complex dependency detection; qcc-based Makefiles match the port
scaffold template. The build cannot run in the Linux CI: it needs
QNX SDP 8.0 because the library calls QNX-native APIs. The Makefile
compiles with `qcc -Vgcc_ntox86_64` / `-Vgcc_ntoaarch64le`,
`-std=c11 -Wall -Wextra -Wno-unused-parameter -O2 -D_QNX_SOURCE
-fPIC`, and `-ldl` for shared linking. Outputs go to
`build/x86_64/` and `build/aarch64le/`.

`make install` copies the headers to `<path>/include/qnxcompat/` and
the selected architecture's `.a` and `.so` to `<path>/lib/`; both
architectures are also copied to `<path>/lib/<arch>/` so they do not
overwrite each other. `make test` builds the test binaries in
`build/x86_64/` against the static library; it runs them only when
make runs on QNX, otherwise run them on QNX/QEMU and check each exit
code. `make host` is a host-compiler syntax check only, not proof.

Static vs shared (section 4.11.5):

- **Static `libqnxcompat.a`**: the library code is inside the
  application binary, so there is only one binary to deploy on the
  target and no dynamic linker overhead at startup. The application
  always uses the exact version it was compiled with. Best for deeply
  embedded targets, single-application systems, and production
  deployments.
- **Shared `libqnxcompat.so`**: code pages are shared between
  processes, so memory use is lower when several ported processes
  use the library, and the library can be updated without rebuilding
  them. Best for development systems and systems that run several
  ported applications.

`make host` is a host-compiler syntax check only, not QNX proof.
A helper counts as done only when its test in `tests/` passes on
QNX/QEMU with its exit code shown.
