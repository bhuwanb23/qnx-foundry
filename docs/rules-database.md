# Port Rules Database — the 37-rule fix database (`foundry port`)

Every compiler/linker error the porter cannot explain becomes a
diagnostic; every diagnostic is matched against this database
(`crates/foundry-port/src/rules.rs`, `RULE_DB_VERSION = "1.0.0"`).
The table below is the human-readable catalog: trigger shape,
category, and the fix applied under the **patch** strategy.
Under the **shim** strategy, rules marked † instead add a
`libqnxcompat` include and leave call sites alone; rule 8 has no
shim (`Manual`). The machine-readable oracle is
[`tests/fixtures/fixture-manifest.md`](../tests/fixtures/fixture-manifest.md):
every rule must fire at least once against
`tests/fixtures/linux-fixture-project/` (enforced by IT-PORT-001).

## How matching works

- Each rule carries message patterns (regexes over the compiler
  diagnostic text) with named captures. The highest-confidence
  matching rule wins per diagnostic.
- **Already-fixed probes**: before applying an include/link fix,
  the matcher checks the target file doesn't already contain the
  fix (e.g. a `qnxcompat/…` include or `_QNX_SOURCE` define).
  Probes are substring-based — fixture comments must never quote
  the trigger strings they document (see the fixture changelog
  warning in `tests/fixtures/CHANGELOG.md`).
- **Cascade roots** (rules 5, 6, 7, 9): errors mentioning their
  symbols (`EPOLLIN`, `eventfd`, …) are suppressed for one
  iteration — fixing the root header usually clears them.
- **Guard suppression** (IT-PORT-010): diagnostics inside a
  `__linux__`-only preprocessor branch are never rewritten.
  They are recorded in the report's `suppressed_by_guard` list.
  Feature guards (`#if defined(HAVE_EPOLL)`) are **not** skipped.
- **Context rules** (23, 24) fire per-file, not per-diagnostic.
- **Explicit conflicts** (§5.15.4): conflicting rules resolve to
  the higher-confidence one this iteration; the loser is retried
  next iteration.

## The catalog

### Linker

| # | Rule | Trigger (diagnostic shape) | Patch fix |
|---|---|---|---|
| 1 | Add -lsocket | `undefined reference to 'socket'` | Append `-lsocket` to the link line (QNX keeps sockets out of libc) |
| 2 | Remove -lpthread | `library 'pthread' is unnecessary` | Strip `-lpthread` (pthreads are in QNX libc) |
| 3 | Remove -lrt | `library 'rt' is unnecessary` | Strip `-lrt` (POSIX timers are in QNX libc) |
| 4 | Remove -ldl | `library 'dl' is unnecessary` | Strip `-ldl` (dynamic linking is in QNX libc) |
| 36 | Strip libraries from pkg-config/CMake | `-lpthread -lrt` flag cluster from pkg-config/`find_package(Threads)` | Strip the cluster from the CMake link line |

### Header

| # | Rule | Trigger | Patch fix |
|---|---|---|---|
| 5 † | epoll.h | `sys/epoll.h: No such file or directory` | Replace with `<qnxcompat/epoll.h>` (cascade root) |
| 6 † | eventfd.h | `sys/eventfd.h: No such file or directory` | Replace with `<qnxcompat/eventfd.h>` (cascade root) |
| 7 | timerfd.h | `sys/timerfd.h: No such file or directory` | Replace with `<qnxcompat/timerfd.h>` (cascade root) |
| 8 | signalfd.h | `sys/signalfd.h: No such file or directory` | Guard include + call sites out (QNX uses `sigwaitinfo`); shim: Manual |
| 9 † | memfd_create | `‘memfd_create’ was not declared` | Rewrite to `shm_open`/`mkstemp` pattern (cascade root); shim: `<qnxcompat/memfd.h>` |
| 10 | prctl.h | `sys/prctl.h: No such file or directory` | Guard include + call sites out (no QNX equivalent) |
| 11 | sendfile.h | `sys/sendfile.h: No such file or directory` | Replace calls with a read/write loop |
| 12 | linux/futex.h | `linux/futex.h: No such file or directory` | Guard the include out (no futex on QNX) |
| 25 | linux/*.h includes | `linux/<anything>.h: No such file or directory` | Guard the include with `#ifdef __linux__` |
| 26 | elf.h path | `elf.h: No such file or directory` | Rewrite to the QNX sysroot location |
| 27 | malloc.h → stdlib.h | `malloc.h: No such file or directory` | Replace with `<stdlib.h>` |
| 28 | features.h | `features.h: No such file or directory` | Guard out (glibc-only; QNX uses `_QNX_SOURCE`) |
| 29 | execinfo.h | `execinfo.h: No such file or directory` | Guard out (glibc-only) |

### API

| # | Rule | Trigger | Patch fix |
|---|---|---|---|
| 13 † | getrandom | `‘getrandom’ was not declared` | Rewrite to read from `/dev/urandom`; shim: libqnxcompat include |
| 14 | sched_setaffinity | `‘sched_setaffinity’ was not declared` | Rewrite to `ThreadCtl(_NTO_TCTL_RUNMASK, …)` |
| 15 † | accept4 | `‘accept4’ was not declared` | Rewrite to `accept` + `fcntl` flag setup; shim: libqnxcompat include |
| 16 † | pipe2 | `‘pipe2’ was not declared` | Rewrite to `pipe` + `fcntl` flag setup; shim: libqnxcompat include |
| 17 | SOCK_NONBLOCK | `‘SOCK_NONBLOCK’ was not declared` | Define as `0`; set `O_NONBLOCK` via `fcntl` after creation |
| 18 | SOCK_CLOEXEC | `‘SOCK_CLOEXEC’ was not declared` | Define as `0`; set `FD_CLOEXEC` via `fcntl` after creation |
| 19 † | MSG_NOSIGNAL | `‘MSG_NOSIGNAL’ was not declared` | Define as `0` and ignore `SIGPIPE` at startup; shim: `<qnxcompat/misc.h>` |
| 30 | inotify | `sys/inotify.h: No such file or directory` | Stub or guard the inotify API (`ionotify` is the QNX equivalent) |
| 31 | getauxval | `‘getauxval’ was not declared` | Guard call sites; return `0` on QNX |
| 32 | madvise Linux-only flags | `‘MADV_RANDOM’ was not declared` | Guard out `madvise` calls using Linux-only flags |
| 33 | CLOCK_MONOTONIC_RAW | `‘CLOCK_MONOTONIC_RAW’ was not declared` | Define as `CLOCK_MONOTONIC` |
| 34 | pthread_setname_np signature | `too many arguments to function 'pthread_setname_np'` | Drop the Linux-only extra argument (QNX: `(thread, name)`) |
| 35 | O_TMPFILE | `‘O_TMPFILE’ was not declared` | Rewrite to `mkstemp` + `unlink` |

### Sockopt

| # | Rule | Trigger | Patch fix |
|---|---|---|---|
| 20 | TCP_FASTOPEN | `‘TCP_FASTOPEN’ was not declared` | Define the option away / guard the `setsockopt` out (no QNX equivalent) |
| 21 | TCP_INFO | `‘TCP_INFO’ was not declared` | Define the option away / guard the `setsockopt` out |
| 22 | SO_REUSEPORT | `‘SO_REUSEPORT’ was not declared` | Define the option away / guard the `setsockopt` out |

### Define (context rules)

| # | Rule | Trigger | Patch fix |
|---|---|---|---|
| 23 | _GNU_SOURCE without _QNX_SOURCE | any diagnostic in a file defining `_GNU_SOURCE` without `_QNX_SOURCE` | Define `_QNX_SOURCE` alongside `_GNU_SOURCE` |
| 24 | Missing __QNX__ platform guard | any diagnostic in a file with a `__linux__` branch but no `__QNX__` branch | Add an `#elif defined(__QNX__)` branch |

### Build system

| # | Rule | Trigger | Patch fix |
|---|---|---|---|
| 37 | CMAKE_SYSTEM_NAME not QNX | `CMAKE_SYSTEM_NAME not set` / non-QNX system name | Inject the generated QNX toolchain file (`ToolchainInject`) |

## Adding a rule

1. Add the `Rule` to `all_rules()` in
   `crates/foundry-port/src/rules.rs`: patterns with named
   captures, `patch` and (where sensible) `shim` actions,
   category, confidence, and `cascade_symbols` if it is a root.
2. Plant a violation in `tests/fixtures/linux-fixture-project/`
   and add its row to `tests/fixtures/fixture-manifest.md`.
   **Never** put a trigger string (`_QNX_SOURCE`, `qnxcompat/…`,
   …) in a fixture comment — the already-fixed probes are
   substring-based and a comment will silently suppress the rule.
3. The coverage tests assert the full id range — extend the
   `1..=37` ranges in `crates/foundry-port/tests/port_coverage.rs`
   and `crates/foundry-cli/tests/scenarios.rs` to the new length,
   and add canned diagnostics for the new rule in both places.
4. Regenerate `tests/fixtures/checksums.json` and add a
   `tests/fixtures/CHANGELOG.md` entry (same change, per §12.11).
5. Add the row to this catalog and bump `RULE_DB_VERSION` if the
   change is breaking for existing reports.
