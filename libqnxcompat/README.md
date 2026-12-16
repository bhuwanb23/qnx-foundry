# libqnxcompat

## What it is

`libqnxcompat` is a standalone C11, source-level Linux API compatibility
library for QNX 8.0. A Linux project is recompiled with `qcc`, links this
library, and keeps its `epoll`, `eventfd`, `timerfd`, `memfd_create`,
`getrandom`, `accept4`, `pipe2`, `MSG_NOSIGNAL`, socket flag and CPU
affinity calls without rewriting every call site. It is not a Linux
binary compatibility layer: Linux binaries do not run on QNX. The
project is in `libqnxcompat/` and is independent of QNX Foundry; the
library can be built, installed and used on its own (section 4.14.1).

Design principles (section 4.1.4): behavioural fidelity first, no
silent failures (bad input returns an error with `errno` set),
thread-safe APIs, every resource freed on close, small footprint with
no allocation in the hot path, and both static and shared linkage.

Explicit non-goals (section 4.1.5): no `inotify`, no Linux-only socket
options (such as `TCP_FASTOPEN`), no `/proc` or `/sys` emulation, no
`fork()` semantic emulation, no Linux `madvise`/`MAP_POPULATE`
emulation, no sealing enforcement, and no binary compatibility.

## API coverage

Coverage is **Full** when the API behaves like Linux for normal use,
or **Partial** when a documented difference exists. The standard in
section 4.2.2 is: every man-page behaviour used by real applications
must work; only named exclusions may fail, with `errno` set.

| API group | Coverage | What works | Known differences |
|---|---|---|---|
| `getrandom` | Partial | Fills a buffer from a cached `/dev/urandom` fd, loops over large buffers, returns 0 for a zero length, accepts `GRND_NONBLOCK` | `GRND_RANDOM` and unknown flags return `EINVAL`; `GRND_NONBLOCK` is accepted and ignored because QNX `/dev/urandom` never blocks, so `EAGAIN` is never returned |
| `accept4` | Partial | `accept()` plus `SOCK_NONBLOCK` / `SOCK_CLOEXEC`; unknown flags give `EINVAL`; closes the new fd if `fcntl()` fails | Flags are applied with separate `fcntl()` calls after `accept()`, not atomically |
| `pipe2` | Full (native) | QNX 8.0 libc already provides `pipe2()` with `O_NONBLOCK` / `O_CLOEXEC`; no wrapper is needed | None on QNX 8.0; the header does not redeclare it |
| `MSG_NOSIGNAL` (`send`, `sendmsg`) | Partial | Weak interposers block `SIGPIPE` in the calling thread, strip the flag, keep the real result and `errno` | Implemented with a per-thread `pthread_sigmask()` around the call, not a per-call kernel flag; an application's own `send`/`sendmsg` wins and must handle it |
| `socket()` with `SOCK_NONBLOCK` / `SOCK_CLOEXEC` | Partial | Weak interposer strips the type flags, creates the socket, then sets `O_NONBLOCK` / `FD_CLOEXEC` | Flags are applied with `fcntl()` after creation; not atomic |
| `memfd_create` | Partial | Anonymous shm fd created with `shm_open()` then immediately unlinked; supports `ftruncate()`, `mmap()`, `read()`/`write()`, `fstat()`, fd passing, `MFD_CLOEXEC`; 10 or more independent fds | `MFD_ALLOW_SEALING` accepted but not enforced (no `F_ADD_SEALS`); `MFD_HUGETLB` and unknown flags return `EINVAL`; the name argument is ignored |
| FD state table and `close()` | Full (with one rule) | Tracks epoll, eventfd and timerfd fds; weak `close()` interposer frees library state, then calls the real `close()` | An application that defines its own `close()` takes precedence and must call `libqnxcompat_close_internal(fd)` |
| `epoll` | Partial | `epoll_create1`, `epoll_ctl`, `epoll_wait`; `EPOLLIN`, `EPOLLOUT`, `EPOLLERR`, `EPOLLHUP`, `EPOLLET`, `EPOLLONESHOT`; ADD/MOD/DEL; user data; `maxevents`; timeouts; many threads; resize past 64 fds; works with pipes, sockets, eventfd and timerfd | `EPOLLEXCLUSIVE`, `EPOLLWAKEUP` and epoll-fd nesting return `EINVAL`; edge-triggered mode is best effort and has a non-atomic state read (a quick change can lose one edge); epoll fd is a pipe read-end handle; closing a monitored target fd does not remove it automatically (a later wait reports `EPOLLERR`); only flags defined in `epoll.h` are accepted |
| `eventfd` | Partial | Counter and semaphore (`EFD_SEMAPHORE`) modes; initial value; exactly 8-byte reads and writes; `EFD_NONBLOCK`, `EFD_CLOEXEC`, `EFD_SEMAPHORE`; overflow blocks or returns `EAGAIN`, never wraps; `poll()`/`select()`/`epoll` readability; blocking read; `eventfd_read()`/`eventfd_write()` helpers | fd is the read end of a pipe backed by library state; write of 0 or `UINT64_MAX` gives `EINVAL`; short buffers give `EINVAL`; `EFD_CLOEXEC` cross-exec semantics are not emulated |
| `timerfd` | Partial | `CLOCK_REALTIME` and `CLOCK_MONOTONIC`; relative and `TFD_TIMER_ABSTIME` (past and future); one-shot and repeating; disarm and re-arm; `timerfd_gettime()` remaining time and interval; old value; expiration count in 8-byte `read()`; `poll()`/`select()`/`epoll` readability; multiple independent timers | `TFD_TIMER_CANCEL_ON_SET` returns `EINVAL`; `write()` returns `EINVAL`; backed by a QNX pulse thread and pipe, so timing has pulse latency and jitter; other clock ids return `EINVAL` |
| `sched_setaffinity` / `sched_getaffinity` | Partial | `pid == 0` and `pid == getpid()`; Linux-sized `cpu_set_t` (128 bytes, 1024 bits) with `CPU_ZERO/SET/CLR/ISSET`; set, get and restore; default is all configured CPUs; QNX 64-bit `ThreadCtl` runmask | Only `pid == 0` and `pid == getpid()` are supported (other pids return `EPERM`); `pid == getpid()` changes or reads the calling thread only; bits above 63, bits at or above the configured CPU count, an empty mask or a non-cluster mask return `EINVAL`; `cpusetsize` smaller than `sizeof(cpu_set_t)` returns `EINVAL`; `NULL` mask returns `EFAULT` |
| `qnxcompat_version` | Full | Returns a static version string (`"0.2.0"`) | None |

QNX 8.0 facts checked against the QNX docs (these correct the plan
document): QNX libc already ships `pipe2()`; QNX ships `epoll` and
`eventfd` only as separate port libraries (`-lepoll`, `-leventfd`), not
in libc; affinity uses the 64-bit `ThreadCtl` runmask
(`_NTO_TCTL_RUNMASK_GET_AND_SET_64`), and the plan's 32-bit
`_NTO_TCTL_RUNMASK_GET` does not exist.

## Quick start (5 steps)

1. **Build and install the library** on a machine with QNX SDP 8.0
   available:

   ```sh
   source $QNX_HOST/usr/bin/qnx-env.sh   # or your SDP environment script
   make -C libqnxcompat
   make -C libqnxcompat install DESTDIR=/path/to/sysroot
   ```

   `make` builds static and shared libraries for `x86_64` and
   `aarch64le`. You can also use `libqnxcompat/build/x86_64/` directly
   without installing.

2. **Add the include path** to your compiler flags:

   ```sh
   -I/path/to/sysroot/include
   ```

   (or `-I/path/to/libqnxcompat/include`).

3. **Add one include line** to a source file that uses emulated APIs:

   ```c
   #include <qnxcompat/api.h>       /* umbrella header used by shim mode */
   /* or #include <qnxcompat/qnxcompat.h>                            */
   /* or one module header, e.g. #include <qnxcompat/epoll.h>        */
   ```

   On Linux hosts the module headers pass through to the native Linux
   headers, so the same include compiles on both platforms.

4. **Link against the library.** Static:

   ```sh
   qcc -I/path/to/sysroot/include app.c \
       /path/to/sysroot/lib/libqnxcompat.a -ldl -o app
   ```

   Shared:

   ```sh
   qcc -I/path/to/sysroot/include app.c \
       -L/path/to/sysroot/lib -lqnxcompat -ldl -o app
   ```

   Deploy `libqnxcompat.so` to the target's library path for shared
   linking. For CMake, add `target_link_libraries(app PRIVATE qnxcompat)`
   and the include directory. For Make, add `-I.../include` to
   `CPPFLAGS` and `-L.../lib -lqnxcompat` to `LDFLAGS`.

5. **Compile with `qcc` for the target and run.** Check the return
   value and `errno` on errors; the library never fails silently.

## API reference

The headers in `include/qnxcompat/` are the full reference: every
function has a comment with parameters, return/`errno`, known
differences and an example.

- **`<qnxcompat/qnxcompat.h>`** — master header; declares
  `qnxcompat_version()` and includes every module.
- **`<qnxcompat/api.h>`** — shim-mode umbrella header; includes
  `<unistd.h>` (for native `pipe2()`) and the master header. Use this
  single include when adding shim mode to a source file.
- **`<qnxcompat/misc.h>`**
  - `getrandom(buf, buflen, flags)` — fill a buffer with random bytes
    from `/dev/urandom`.
  - `accept4(sockfd, addr, addrlen, flags)` — accept a connection and
    set `SOCK_NONBLOCK` / `SOCK_CLOEXEC`.
  - `libqnxcompat_close_internal(fd)` — close an fd and free library
    state; call this from an application's own `close()` wrapper.
  - `pipe2()` is native QNX 8.0 libc (`<unistd.h>`).
  - `send()` / `sendmsg()` with `MSG_NOSIGNAL`, and `socket()` with
    `SOCK_NONBLOCK` / `SOCK_CLOEXEC`, are weak interposers declared
    by `<sys/socket.h>`.
- **`<qnxcompat/memfd.h>`**
  - `memfd_create(name, flags)` — create an anonymous shared-memory
    file descriptor, sized with `ftruncate()`.
- **`<qnxcompat/epoll.h>`**
  - `epoll_create1(flags)` — create an epoll instance.
  - `epoll_ctl(epfd, op, fd, event)` — add, modify or remove interest.
  - `epoll_wait(epfd, events, maxevents, timeout)` — wait for ready
    events (milliseconds; `-1` waits forever).
- **`<qnxcompat/eventfd.h>`**
  - `eventfd(initval, flags)` — create a counter fd.
  - `eventfd_read(fd, value)` / `eventfd_write(fd, value)` — glibc
    helper wrappers for an 8-byte read or write.
- **`<qnxcompat/timerfd.h>`**
  - `timerfd_create(clockid, flags)` — create a timer fd.
  - `timerfd_settime(fd, flags, new_value, old_value)` — arm, disarm
    or change a timer.
  - `timerfd_gettime(fd, curr_value)` — read remaining time and
    interval.
- **`<qnxcompat/sched.h>`**
  - `sched_setaffinity(pid, cpusetsize, mask)` — set the CPU runmask.
  - `sched_getaffinity(pid, cpusetsize, mask)` — read the CPU runmask.

## Using with foundry port: shim mode vs patch mode

In QNX Foundry, `foundry port` selects the fix strategy with
`--fix-strategy patch` or `--fix-strategy shim` (section 4.13.2). The
port engine is built in Phase 5; in Phase 4 the library side is ready.
When shim mode is selected, the porting pipeline will:

1. Add libqnxcompat to the project build: CMake
   `target_link_libraries(... qnxcompat)`, Make
   `LDFLAGS += -lqnxcompat` (plus `-ldl` where needed).
2. Add the libqnxcompat include path (`-I.../include`) to the
   project include flags.
3. For errors matched by rules 5-9 and 13-16 (the epoll, eventfd,
   timerfd, memfd, getrandom, accept4 and pipe2 rules), add one
   `#include <qnxcompat/api.h>` line to the offending file instead of
   patching the call sites. One or two include lines often resolve an
   entire class of errors.
4. The source calls remain unchanged and resolve at link time to the
   library (or to QNX libc for native `pipe2`).

Choose **shim mode** when:

- The goal is to stay close to upstream; minimal diffs make upstream
  pull requests easier.
- The project uses the covered Linux APIs pervasively; patch mode
  would require many source changes.
- The target QNX system will always have libqnxcompat available.
- Porting speed matters more than zero runtime dependencies.

Choose **patch mode** when:

- The goal is a fully independent port with no library dependencies.
- The project ships as a product where controlling every dependency
  matters.
- The emulated APIs are used in only a few places.
- Performance is critical and emulation overhead is not acceptable.

**Use both together.** Some projects benefit from patch mode for most
issues and shim mode for complex ones (especially epoll). Mixing is
allowed: apply shim mode first to get the project compiling, then
optionally apply patch mode to specific files afterward.

## Known behavioral differences from Linux

This is the consolidated list (section 4.14.2). The headers repeat the
relevant differences for each function.

- **epoll**
  - `EPOLLEXCLUSIVE` is not supported and returns `EINVAL`.
  - `EPOLLWAKEUP` (`0x20000000`) is not supported and returns
    `EINVAL` rather than being silently ignored.
  - Monitoring an epoll fd inside another epoll fd is not supported
    and returns `EINVAL`.
  - Edge-triggered mode (`EPOLLET`) is best effort. The state read
    between `poll()` and the update is not atomic, so a fast change
    can lose one edge (section 4.4.5).
  - The epoll fd is the read end of a pipe used as a handle, not a
    Linux kernel epoll object. Wait uses `poll()` on a snapshot of the
    interest list each time.
  - Closing a monitored target fd does not remove it from the interest
    list automatically. A later `epoll_wait()` reports `EPOLLERR` for
    the stale fd; delete it explicitly or close the epoll fd.
  - A one-shot fd is disarmed after it is reported and stays quiet
    until `EPOLL_CTL_MOD` re-arms it.
  - `EPOLLERR` and `EPOLLHUP` are reported even when not requested, as
    on Linux.
- **eventfd**
  - The fd is the read end of a pipe; counter and semaphore rules are
    applied by `libqnxcompat` read/write interposers, not by a native
    kernel eventfd object.
  - Writes of 0 or `UINT64_MAX` return `EINVAL`; short buffers return
    `EINVAL`. Overflow blocks in blocking mode or returns `EAGAIN` in
    non-blocking mode and never wraps; the maximum value is
    `UINT64_MAX - 1`.
  - `EFD_CLOEXEC` sets `FD_CLOEXEC`; cross-exec semantics are not
    emulated.
- **timerfd**
  - `TFD_TIMER_CANCEL_ON_SET` is not supported and returns `EINVAL`.
  - `write()` on a timerfd returns `EINVAL`.
  - The timer is backed by a QNX pulse thread and a pipe. Expiration
    counts and readability are correct, but timing includes pulse
    latency and jitter. Only `CLOCK_REALTIME` and `CLOCK_MONOTONIC`
    are accepted.
- **accept4**
  - Flag application is not atomic with `accept()`: `SOCK_NONBLOCK`
    and `SOCK_CLOEXEC` are applied by separate `fcntl()` calls after
    the new socket exists. If `fcntl()` fails, the new fd is closed and
    the error is kept.
- **pipe2**
  - Native in QNX 8.0 libc, so there is no wrapper and no atomicity
    difference.
- **MSG_NOSIGNAL (`send`, `sendmsg`)**
  - Implemented by per-thread signal masking: the weak interposer
    blocks `SIGPIPE` in the calling thread with `pthread_sigmask()`,
    strips `MSG_NOSIGNAL`, calls the real function and restores the
    mask. It is not a per-call kernel flag. Other threads are not
    affected. If the application supplies its own `send()` or
    `sendmsg()`, that version wins and must handle `MSG_NOSIGNAL`.
- **sched_setaffinity / sched_getaffinity**
  - Only `pid == 0` (calling thread) and `pid == getpid()` are
    supported. Other pids return `EPERM`.
  - `pid == getpid()` changes or reads the calling thread only,
    because `ThreadCtl()` has no process-wide target.
  - QNX uses a 64-bit runmask. A mask with a bit above 63, a bit at or
    above the configured CPU count, no bits, or a subset that is not
    a QNX cluster (all CPUs or one CPU by default) returns `EINVAL`.
  - `cpusetsize` smaller than `sizeof(cpu_set_t)` returns `EINVAL`; a
    `NULL` mask returns `EFAULT`.
- **memfd_create**
  - `MFD_ALLOW_SEALING` is accepted but sealing is not enforced; there
    is no `F_ADD_SEALS` equivalent on QNX.
  - `MFD_HUGETLB` and unknown flags return `EINVAL`; the name argument
    is ignored.
  - The backing object is a POSIX shared-memory object unlinked at
    creation, so the fd is anonymous and can be passed to another
    process as a normal shm fd.
- **getrandom**
  - Reads `/dev/urandom` through a cached fd. QNX `/dev/random` and
    `/dev/urandom` provide the same functionality, so `GRND_NONBLOCK`
    is accepted and ignored and `EAGAIN` is never returned.
  - `GRND_RANDOM` and unknown bits return `EINVAL`.
- **socket `SOCK_NONBLOCK` / `SOCK_CLOEXEC`**
  - Flags are applied with `fcntl()` after socket creation, not
    atomically.
- **FD state table and `close()`**
  - The library provides a weak `close()` interposer that frees
    emulated fd state and then calls the real `close()`. An
    application that defines its own `close()` takes precedence and
    must call `libqnxcompat_close_internal(fd)` to avoid a state leak.

## Building from source

Requires QNX SDP 8.0 with `qcc` in `PATH` (source the SDP environment
script). The library uses QNX-native APIs (`ChannelCreate`,
`MsgReceivePulse`, `ThreadCtl`, `timer_create` with pulse delivery),
so the real library cannot be compiled with a host GCC, and the Linux
CI cannot build it. `make host` is only a host-compiler syntax check,
not proof.

```sh
source $QNX_HOST/usr/bin/qnx-env.sh   # or your SDP environment script
make -C libqnxcompat                  # all: static + shared, x86_64 + aarch64le
make -C libqnxcompat static           # static libraries only
make -C libqnxcompat shared           # shared libraries only
make -C libqnxcompat install DESTDIR=/path/to/sysroot [ARCH=x86_64|aarch64le]
make -C libqnxcompat test             # builds x86_64 tests; runs them only on QNX
make -C libqnxcompat clean
make -C libqnxcompat DEBUG=1          # add -g -O0 (release -O2 has no -g)
make -C libqnxcompat help
```

The Makefile compiles with `qcc -Vgcc_ntox86_64` or
`-Vgcc_ntoaarch64le`, `-std=c11 -Wall -Wextra -Wno-unused-parameter
-O2 -D_QNX_SOURCE -fPIC`, and links shared libraries with
`-Wl,-soname,libqnxcompat.so -ldl`. Outputs go to `build/x86_64/` and
`build/aarch64le/`.

`make install` copies the headers (including `api.h`) to
`<path>/include/qnxcompat/` and the selected architecture's `.a` and
`.so` to `<path>/lib/`; both architectures are also copied to
`<path>/lib/<arch>/` so they do not overwrite each other. `DESTDIR`
must be non-empty.

Static vs shared (section 4.11.5):

- **Static `libqnxcompat.a`**: the library code is inside the
  application binary, so there is only one binary to deploy and no
  dynamic linker overhead. The application uses the exact version it
  was compiled with. Best for deeply embedded targets,
  single-application systems and production deployments.
- **Shared `libqnxcompat.so`**: code pages are shared between
  processes, so memory use is lower when several ported processes use
  the library, and the library can be updated without rebuilding them.
  Best for development systems and systems that run several ported
  applications.

## Running the tests

Tests are C programs in `tests/` (`test_epoll.c`, `test_eventfd.c`,
`test_timerfd.c`, `test_memfd.c`, `test_misc.c`, `test_sched.c`,
`test_fd_table.c`, `test_smoke.c`). They test QNX-specific behaviour,
so they run on a QNX 8.0 target (QEMU or hardware), not on the Linux
host. The full verification pack (build, install, deploy, evidence
template) is in `docs/architecture/phase4-audit.md` section 6.

1. Build the test programs on a machine with SDP 8.0:

   ```sh
   make -C libqnxcompat test
   ```

   This builds x86_64 binaries in `libqnxcompat/build/x86_64/`
   (`test_epoll`, `test_eventfd`, `test_timerfd`, `test_memfd`,
   `test_misc`, `test_sched`, `test_fd_table`, `test_smoke`), linked
   against the static library. For aarch64, compile the same source
   with `-Vgcc_ntoaarch64le`.

2. Deploy the binaries to the QNX target. On a QNX host, `make test`
   runs them directly; on another host, copy them with your QEMU/SSH
   deploy step and run each one in the guest.

3. Read each result. Every program prints TAP (Test Anything
   Protocol): `TAP version 13`, lines `ok N - message` or
   `not ok N - message`, a plan `1..N`, and a summary. Exit code 0
   means all checks passed; exit code 1 means at least one failed.

4. A test counts as proof only when it passes on QNX with its exit code
   shown. Tests that were never run on QNX are not proof.

## Contributing: adding emulation for a new API

1. **Add a public header** in `include/qnxcompat/<api>.h` with an
   include guard. On non-QNX hosts, include the native Linux header so
   the header passes through (`#ifndef __QNX__`). Define only the
   emulated API, and give every declaration a documentation comment
   (description, parameters, return/`errno`, known differences,
   example).
2. **Add the implementation** in `src/<api>.c`. Use QNX-native
   primitives and never fail silently: set `errno` and return -1 on
   failure.
3. **If it creates a descriptor with state**, register it in the
   per-FD state table (`src/internal/fd_table.h`, `src/fd_table.c`)
   so the `close()` interposer frees it. Add weak interposers only
   when needed, declare the real-function lookup with `dlsym`.
4. **Expose it from the umbrella headers**: include the new header in
   `include/qnxcompat/qnxcompat.h`; `api.h` includes the master
   header automatically. Update `README.md` coverage and known
   differences.
5. **Add a TAP test** `tests/test_<api>.c` covering the happy path,
   error handling, edge cases and thread safety where relevant.
   Follow the existing `check()` pattern. The Makefile picks up
   `src/*.c`, headers and `tests/test_*.c` with wildcards.
6. **Build with `qcc` and run on QNX/QEMU.** Do not claim the API as
   done until its test passes on QNX and its exit code is shown.
