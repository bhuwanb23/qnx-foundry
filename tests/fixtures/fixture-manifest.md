# Fixture Manifest (§12.1.1)

Rule → planted-violation map for `linux-fixture-project/`. The
§12.4 coverage tests (in-process matcher run + gated binary run)
use this table as the expected-coverage oracle: every rule below
must fire at least once against this fixture. Rule IDs are the
37-rule fix-database IDs (`crates/foundry-port/src/rules.rs`,
`RULE_DB_VERSION` in `manifest.json`).

| Rule | Name | Planted at | Diagnostic shape used by tests |
|---|---|---|---|
| 1 | Add -lsocket | `src/net.c` socket/connect/bind/listen calls | `undefined reference to 'socket'` (linker) |
| 2 | Remove -lpthread | `CMakeLists.txt` `target_link_libraries(... -lpthread ...)` | `library 'pthread' is unnecessary` |
| 3 | Remove -lrt | `CMakeLists.txt` `target_link_libraries(... -lrt ...)` | `library 'rt' is unnecessary` |
| 4 | Remove -ldl | `CMakeLists.txt` `target_link_libraries(... -ldl ...)` | `library 'dl' is unnecessary` |
| 5 | epoll.h | `src/main.c` `#include <sys/epoll.h>` | `sys/epoll.h: No such file or directory` |
| 6 | eventfd.h | `src/main.c` `#include <sys/eventfd.h>` | `sys/eventfd.h: No such file or directory` |
| 7 | timerfd.h | `src/main.c` `#include <sys/timerfd.h>` | `sys/timerfd.h: No such file or directory` |
| 8 | signalfd.h | `src/main.c` `#include <sys/signalfd.h>` | `sys/signalfd.h: No such file or directory` |
| 9 | memfd_create | `src/main.c` `#include <linux/memfd.h>` + call | `‘memfd_create’ was not declared` |
| 10 | prctl.h | `src/main.c` `#include <sys/prctl.h>` | `sys/prctl.h: No such file or directory` |
| 11 | sendfile.h | `src/main.c` `#include <sys/sendfile.h>` + call | `sys/sendfile.h: No such file or directory` |
| 12 | linux/futex.h | `include/app.h` `#include <linux/futex.h>` | `linux/futex.h: No such file or directory` |
| 13 | getrandom | `src/main.c` `getrandom(...)` call | `‘getrandom’ was not declared` |
| 14 | sched_setaffinity | `src/main.c` call | `‘sched_setaffinity’ was not declared` |
| 15 | accept4 | `src/main.c` call (co-located with 17) | `‘accept4’ was not declared` |
| 16 | pipe2 | `src/main.c` call | `‘pipe2’ was not declared` |
| 17 | SOCK_NONBLOCK | `src/main.c` accept4 line | `‘SOCK_NONBLOCK’ was not declared` |
| 18 | SOCK_CLOEXEC | `src/main.c` socket() line | `‘SOCK_CLOEXEC’ was not declared` |
| 19 | MSG_NOSIGNAL | `src/main.c` send() flags | `‘MSG_NOSIGNAL’ was not declared` |
| 20 | TCP_FASTOPEN | `src/net.c` setsockopt | `‘TCP_FASTOPEN’ was not declared` |
| 21 | TCP_INFO | `src/net.c` setsockopt | `‘TCP_INFO’ was not declared` |
| 22 | SO_REUSEPORT | `src/net.c` setsockopt | `‘SO_REUSEPORT’ was not declared` |
| 23 | _GNU_SOURCE w/o _QNX_SOURCE | `include/app.h` `#define _GNU_SOURCE` (context rule) | any diagnostic in `include/app.h` |
| 24 | Missing __QNX__ guard | `src/platform.c` `#ifdef __linux__` block, no `__QNX__` (context rule) | any diagnostic in `src/platform.c` |
| 25 | linux/*.h includes | `include/app.h` `#include <linux/limits.h>` | `linux/limits.h: No such file or directory` |
| 26 | elf.h path | `include/app.h` `#include <elf.h>` | `elf.h: No such file or directory` |
| 27 | malloc.h → stdlib.h | `include/app.h` `#include <malloc.h>` | `malloc.h: No such file or directory` |
| 28 | features.h | `include/app.h` `#include <features.h>` | `features.h: No such file or directory` |
| 29 | execinfo.h | `include/app.h` `#include <execinfo.h>` | `execinfo.h: No such file or directory` |
| 30 | inotify | `src/main.c` `#include <sys/inotify.h>` + call | `sys/inotify.h: No such file or directory` |
| 31 | getauxval | `src/main.c` call | `‘getauxval’ was not declared` |
| 32 | madvise Linux-only flags | `src/main.c` `madvise(..., MADV_RANDOM)` | `‘MADV_RANDOM’ was not declared` |
| 33 | CLOCK_MONOTONIC_RAW | `src/main.c` `clock_gettime(CLOCK_MONOTONIC_RAW, ...)` | `‘CLOCK_MONOTONIC_RAW’ was not declared` |
| 34 | pthread_setname_np signature | `src/main.c` 3-argument call | `too many arguments to function 'pthread_setname_np'` |
| 35 | O_TMPFILE | `src/main.c` `open(..., O_TMPFILE \| ...)` | `‘O_TMPFILE’ was not declared` |
| 36 | Strip libraries from pkg-config/CMake | `CMakeLists.txt` adjacent `-lpthread -lrt` pair on the link line | `-lpthread -lrt` flag cluster |
| 37 | CMAKE_SYSTEM_NAME not QNX | `CMakeLists.txt` (no QNX system name anywhere) | `CMAKE_SYSTEM_NAME not set` |

Guard plant (not a rule): `src/platform.c` keeps an
`#include <sys/epoll.h>` inside `#ifdef __linux__` — guard-aware
patching must leave that line untouched (IT-PORT-010).

## Other fixture categories

- `partial-fix-fixture/` — shim-variant rules only (5, 6, 8, 9, 13,
  15, 16, 19): `src/shim-needed.c`.
- `buildfiles/` — A is the Phase 11 demo buildfile (reused, not
  copied); B = `B-warnings.buildfile` (WARNINGS, 4 planted
  warnings: DEP-010, SEC-005, SVC-002, STR-006); C =
  `C-unsafe.buildfile` (UNSAFE: DEP-004 + SEC-002 errors,
  SVC-003 + SVC-007 warnings, BP-002 info).
- `logs/` — A: 500 uniform INFO/NOTICE lines (HEALTHY HIGH);
  B: 2000 lines, exponential density growth + 400-ERROR burst in
  ~3 s (DEGRADED, trend INCREASING); C: 450 INFO then 50 CRITICAL
  procnto lines (CRITICAL HIGH).
- `mock-env/` — doctor descriptors A (all pass), B (8 planted
  non-required failures), C (env unset cascade). Fake trees are
  materialized by the tests next to the descriptor copy.
- `qnx7-fixture/` — one firing sample per migrate pattern
  (59 patterns; NET-006 lands in `co_located_patterns` after
  §6.5 dedup against NET-001). `band-{clean,minor,moderate,major}/`
  calibrate effort bands CLEAN/MINOR/MODERATE/MAJOR.

## Integrity (§12.11)

`checksums.json` (this directory) pins a SHA-256 per fixture file,
computed over LF-normalized bytes (CRLF-insensitive across
checkouts). `IT-FIXTURE-001` in `crates/foundry-cli/tests/registry.rs`
verifies the tree against it. Any fixture edit must regenerate
`checksums.json` and add an entry to `CHANGELOG.md` in the same
change. `checksums.json` itself is the only file not hashed (a
manifest cannot contain its own hash).
