# Port Rules Database — the 37-rule fix database (`foundry port`)

Every compiler/linker error the porter cannot explain becomes a
diagnostic; every diagnostic is matched against this database
(`crates/foundry-port/src/rules.rs`, `RULE_DB_VERSION = "1.0.0"`).
This document is the reference for what each rule detects, why the
violation breaks on QNX 8.0, and exactly what the fixer does about
it. The summary and coverage tables at the end are generated — never
edit them by hand (see "Living documentation" in the
[architecture doc](ARCHITECTURE.md)).

## Anatomy of a rule

Each of the 37 rules is a data entry in `all_rules()` with eight
fields; there is no per-rule code to write:

| Field | Meaning |
|---|---|
| **ID** | Integer `1..=37` in database order. Docs display it zero-padded as `QNX-PORT-NNN` (e.g. `QNX-PORT-005`); reports use the same label. |
| **Name** | Short catalog name ("Add -lsocket", "epoll.h", …). |
| **Description** | One line: the error and the QNX rationale, carried into reports and PR text. |
| **Category** | One of Linker, Header, API, Socket option, Define, Build system. |
| **Confidence** | `High` / `Medium` / `Low` reliability rating of the fix. The matcher ranks competing rules by confidence; context rules (23, 24) sit at Medium/Low because they fire per-file. |
| **Detection patterns** | Regexes over compiler diagnostic text, with named captures (e.g. `?P<symbol>` for the undefined socket symbol). |
| **Fix actions** | A `patch` action always; a `shim` action when the rule also supports strategy mixing. Actions are data (`AddLinkFlag`, `ReplaceInclude`, `GuardInclude`, call replacements, …), interpreted by one patcher. |
| **Cascade / conflicts / upstream** | `cascade_root` + `cascade_symbols` (diagnostics this fix probably clears), explicit `conflicts_with` pairs, and `upstream_friendly` (whether the result is safe to offer upstream as a PR). |

## The two fix strategies

`foundry port --fix-strategy` chooses per run (default `patch`):

- **`patch`** — remove the Linuxism at the source. The rewritten code
  is native QNX: `epoll.h` becomes `<qnxcompat/epoll.h>` only where a
  shim exists, socket flags become `fcntl` calls, `-lpthread` simply
  disappears. Patch-strategy output is what you would offer upstream.
- **`shim`** — keep call sites untouched and satisfy the missing API
  through `libqnxcompat`: the include path gains `qnxcompat/…`
  headers and the link line gains the library. Rules without a shim
  variant always use their patch action (strategy mixing is per-rule).

`patch` is preferred because the result no longer depends on the
compat layer; `shim` is the escape hatch for APIs with no reasonable
source-level rewrite. Every rule in the summary table below records
which strategies it supports.

## Execution order

Rules are not applied in ID order. Per iteration:

1. **Pre-build (Stage 4):** toolchain-level facts are fixed before the
   first compile — the QNX toolchain injection (rule 37) and link
   flags that Stage 4 can compute without diagnostics.
2. **Match:** each diagnostic is matched against all patterns; the
   highest-confidence rule wins. Explicit conflicts resolve the same
   way; the loser is retried next iteration.
3. **Cascade suppression:** diagnostics mentioning a cascade root's
   symbols (rules 5, 6, 7, 9) are held for one iteration — fixing the
   root header usually clears them, and patching them blind would
   create churn.
4. **Guard suppression:** diagnostics inside `#ifdef __linux__`-only
   branches are never rewritten (recorded in `suppressed_by_guard`).
   Feature guards (`#if defined(HAVE_EPOLL)`) are *not* skipped.
5. **Apply + rebuild:** fixes are applied, committed, and the project
   rebuilt; fingerprint comparison decides progress/stall/regression
   (regressions revert). Already-fixed probes run before any
   include/link edit so re-runs are idempotent — probes are
   substring-based, which is why fixture comments must never quote
   trigger strings.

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

† = also available under `--fix-strategy shim`.

## Before / after, per category

Every "before" line below is quoted verbatim from the planted
violations in `tests/fixtures/linux-fixture-project/`; "after" shows
the transformation the catalog describes.

### Linker rules (1–4, 36)

On QNX 8.0 the socket, pthread, realtime, and dl APIs all live in
libc, so the Linux link line is wrong in both directions: missing
`-lsocket` (rule 1, the single most common porting failure — every
`socket()`/`connect()`/`bind()` caller hits it) and carrying
`-lpthread`/`-lrt`/`-ldl` that `qcc` rejects as unnecessary
(rules 2–4). Rule 36 mops up the adjacent-flag cluster that
`find_package(Threads)` and pkg-config sprinkle into CMake files.

Before (`CMakeLists.txt`, rules 2/3/4/36):

```diff
-target_link_libraries(fixture-app PRIVATE Threads::Threads -lpthread -lrt -ldl)
+target_link_libraries(fixture-app PRIVATE Threads::Threads -lsocket)
```

Rule 1's trigger is the linker's undefined references from
`src/net.c` (`socket`, `bind`, `listen`, …); the fix appends
`-lsocket` to the same line (CMake `target_link_libraries`, Meson
`link_with`, Autotools `LDFLAGS` are all handled).

### Header rules (5–12, 25–29)

Linux exposes kernel features through headers that simply do not
exist on QNX. The porter has three answers, in preference order:
point at the `libqnxcompat` equivalent (rules 5, 6, 7, 9-shim),
rewrite to the QNX-native mechanism (rules 9-patch, 11), or guard the
include and its call sites so the Linux-only path compiles away
(rules 8, 10, 12, 25–29).

Before (`src/main.c`):

```diff
-#include <sys/epoll.h>    /* Rule 5 */
-#include <sys/eventfd.h>  /* Rule 6 */
-#include <sys/timerfd.h>  /* Rule 7 */
-#include <sys/signalfd.h> /* Rule 8 */
-#include <linux/memfd.h>  /* Rule 9 */
-#include <sys/prctl.h>    /* Rule 10 */
-#include <sys/sendfile.h> /* Rule 11 */
-#include <sys/inotify.h>  /* Rule 30 */
+#include <qnxcompat/epoll.h>
+#include <qnxcompat/eventfd.h>
+#include <qnxcompat/timerfd.h>
+#ifdef __linux__
+#include <sys/signalfd.h>
+#endif
+/* memfd_create: shim include, or shm_open/mkstemp rewrite in patch mode */
+#ifdef __linux__
+#include <sys/prctl.h>
+#endif
+/* sendfile(): rewritten to a read/write loop at the call site */
+#ifdef __linux__
+#include <sys/inotify.h>
+#endif
```

Before (`include/app.h`, rules 12, 25–29, plus context rule 23):

```diff
-#define _GNU_SOURCE 1
+#define _GNU_SOURCE 1
+#define _QNX_SOURCE 1
-#include <malloc.h>        /* rule 27 */
+#include <stdlib.h>
-#include <features.h>      /* rule 28 */
-#include <execinfo.h>      /* rule 29 */
-#include <linux/futex.h>   /* rule 12 */
-#include <linux/limits.h>  /* rule 25 */
+#ifdef __linux__
+#include <features.h>
+#include <execinfo.h>
+#include <linux/futex.h>
+#include <linux/limits.h>
+#endif
```

(Rule 26's `elf.h` becomes the QNX sysroot path; it is planted in
the same header.)

#### Deep dive: rule 5 (epoll)

`epoll` is the most-used Linux event API in modern networking code,
and QNX has no `sys/epoll.h` — its native equivalent is `ionotify`.
The `libqnxcompat` shim builds a compliant epoll surface on top of
QNX primitives: an interest list per epoll instance, last-seen event
state so edge-triggered mode approximates Linux semantics, and a pipe
read-end as the pollable handle. Supported: `epoll_create1`,
`epoll_ctl` (ADD/MOD/DEL), `epoll_wait`, level- and edge-triggered
modes, `EPOLLONESHOT`, user data, resizing past 64 fds. Documented
limits: `EPOLLEXCLUSIVE`/`EPOLLWAKEUP` and epoll-fd nesting return
`EINVAL`; edge-triggered delivery is best-effort (a very fast
change can lose one edge); closing a monitored fd does not
auto-remove it (a later wait reports `EPOLLERR`). Full matrix in
[`libqnxcompat/README.md`](../libqnxcompat/README.md). Epoll is a
cascade root: fixing the include usually clears the
`EPOLLIN`/`epoll_ctl` diagnostics, so the matcher holds those for
one iteration.

### API rules (13–19, 30–35)

Missing functions split into two families. *Flag-carrying variants*
(`accept4`, `pipe2`, `getrandom`, `MSG_NOSIGNAL` — rules 13, 15, 16,
19) rewrite to the base call plus explicit `fcntl` setup, or shim
to `libqnxcompat`. *Linux-only facilities* (`sched_setaffinity`,
`getauxval`, `madvise` flags, `CLOCK_MONOTONIC_RAW`,
`pthread_setname_np` arity, `O_TMPFILE`, inotify — rules 14, 30–35)
rewrite to the QNX-native mechanism or guard out.

Before (`src/main.c`):

```diff
-    getrandom(entropy, sizeof(entropy), 0);                /* 13 */
-    sched_setaffinity(0, 0, 0);                             /* 14 */
-    getauxval(0);                                           /* 31 */
-    madvise((void *)0, 4096, MADV_RANDOM);                  /* 32 */
-    int client = accept4(listen_fd, 0, 0, SOCK_NONBLOCK);   /* 15+17 */
-    int cloexec_fd = socket(AF_INET, SOCK_STREAM | SOCK_CLOEXEC, 0); /* 18 */
-    pipe2(pipefds, 0);                                      /* 16 */
-    clock_gettime(CLOCK_MONOTONIC_RAW, &ts);                /* 33 */
-    pthread_setname_np(pthread_self(), "fixture", 0);       /* 34 */
-    int tmpfd = open(path, O_TMPFILE | O_RDWR, 0600);       /* 35 */
-    int watch = inotify_init();                             /* 30 */
-    send(client, "x", 1, MSG_NOSIGNAL);                     /* 19 */
+    /* 13: read from /dev/urandom (patch) or qnxcompat include (shim) */
+    /* 14: ThreadCtl(_NTO_TCTL_RUNMASK, ...) */
+    /* 31/32: guarded out on QNX */
+    int client = accept(listen_fd, 0, 0);                   /* 15 */
+    fcntl(client, F_SETFL, O_NONBLOCK);                     /* 17 */
+    int cloexec_fd = socket(AF_INET, SOCK_STREAM, 0);       /* 18 */
+    fcntl(cloexec_fd, F_SETFD, FD_CLOEXEC);
+    pipe(pipefds);                                          /* 16 */
+    /* + fcntl flag setup when pipe2 flags were requested */
+    clock_gettime(CLOCK_MONOTONIC, &ts);                    /* 33 */
+    pthread_setname_np(pthread_self(), "fixture");          /* 34 */
+    /* 35: mkstemp + unlink pattern */
+    /* 30: stubbed/guarded; use ionotify on QNX */
+    send(client, "x", 1, 0);  /* 19: MSG_NOSIGNAL -> SIGPIPE ignored */
```

Rules 17/18 (`SOCK_NONBLOCK`/`SOCK_CLOEXEC`) are macros the Linux
headers define; with no header they are undeclared identifiers. The
fix defines them away and applies the flags with `fcntl` immediately
after creation — behavior-identical, no shim needed.

### Socket-option rules (20–22)

`TCP_FASTOPEN`, `TCP_INFO`, and `SO_REUSEPORT` are Linux socket
options with no QNX 8.0 equivalent. They are performance or
diagnostic extras, never correctness requirements, so the fix is a
guard — the code runs, just without the optimization:

Before (`src/net.c`):

```diff
-    setsockopt(fd, SOL_SOCKET, SO_REUSEPORT, &one, sizeof(one)); /* 22 */
-    setsockopt(fd, IPPROTO_TCP, TCP_FASTOPEN, &one, sizeof(one)); /* 20 */
+#ifdef SO_REUSEPORT
+    setsockopt(fd, SOL_SOCKET, SO_REUSEPORT, &one, sizeof(one));
+#endif
+#ifdef TCP_FASTOPEN
+    setsockopt(fd, IPPROTO_TCP, TCP_FASTOPEN, &one, sizeof(one));
+#endif
```

### Define / context rules (23–24)

These two fire per-file (any diagnostic in the file), not per
diagnostic. Rule 23: defining `_GNU_SOURCE` without `_QNX_SOURCE`
can hide QNX API declarations; the fix defines `_QNX_SOURCE`
alongside (shown in the `app.h` diff above). Rule 24: a file with a
`__linux__` branch and no QNX branch is a porting smell; the fix
adds an `#elif defined(__QNX__)` branch for the maintainer to fill
in. Guard suppression (IT-PORT-010) is the mirror image: a Linux-only
include *inside* `#ifdef __linux__` in `src/platform.c` must survive
patching untouched.

### Build-system rule (37)

CMake projects that never heard of QNX build for the host by
default. The porter generates a QNX toolchain file
(`cmake/toolchain-qnx.cmake`, wiring `$QNX_HOST`/`$QNX_TARGET`) and
injects it via `CMAKE_TOOLCHAIN_FILE` handling (`ToolchainInject`),
so `CMAKE_SYSTEM_NAME` resolves to QNX and `qcc` drives the build.
This runs at Stage 4, before the first compile.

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
5. Add the row to this catalog (category table above), document its
   before/after, bump `RULE_DB_VERSION` if the change is breaking
   for existing reports, and run `python3 scripts/generate-docs.py`
   to refresh the generated tables — the drift guards
   (`docs_drift` tests) fail CI otherwise.

## Rule summary (generated)

<!-- GENERATED:BEGIN rules-summary -->
Generated from `all_rules()` in `crates/foundry-port/src/rules.rs` by `scripts/generate-docs.py`. Rule DB version: `1.0.0` (`RULE_DB_VERSION`). IDs are the integer database IDs; the `QNX-PORT-NNN` spelling is a zero-padded display label.

| Rule | Name | Category | Confidence | Strategy | Upstream-safe |
|---|---|---|---|---|---|
| `QNX-PORT-001` | Add -lsocket | Linker | High | patch | no |
| `QNX-PORT-002` | Remove -lpthread | Linker | High | patch | no |
| `QNX-PORT-003` | Remove -lrt | Linker | High | patch | no |
| `QNX-PORT-004` | Remove -ldl | Linker | High | patch | no |
| `QNX-PORT-005` | epoll.h | Header | High | patch + shim | no |
| `QNX-PORT-006` | eventfd.h | Header | High | patch + shim | no |
| `QNX-PORT-007` | timerfd.h | Header | High | patch + shim | no |
| `QNX-PORT-008` | signalfd.h | Header | Medium | patch + shim | no |
| `QNX-PORT-009` | memfd_create | Header | High | patch + shim | no |
| `QNX-PORT-010` | prctl.h | Header | High | patch | yes |
| `QNX-PORT-011` | sendfile.h | Header | Medium | patch | no |
| `QNX-PORT-012` | linux/futex.h | Header | High | patch + shim | yes |
| `QNX-PORT-013` | getrandom | API | High | patch + shim | no |
| `QNX-PORT-014` | sched_setaffinity | API | High | patch + shim | no |
| `QNX-PORT-015` | accept4 | API | High | patch + shim | no |
| `QNX-PORT-016` | pipe2 | API | High | patch + shim | no |
| `QNX-PORT-017` | SOCK_NONBLOCK | API | High | patch | yes |
| `QNX-PORT-018` | SOCK_CLOEXEC | API | High | patch | yes |
| `QNX-PORT-019` | MSG_NOSIGNAL | API | High | patch + shim | no |
| `QNX-PORT-020` | TCP_FASTOPEN | Socket option | High | patch | yes |
| `QNX-PORT-021` | TCP_INFO | Socket option | High | patch | yes |
| `QNX-PORT-022` | SO_REUSEPORT | Socket option | High | patch | yes |
| `QNX-PORT-023` | _GNU_SOURCE without _QNX_SOURCE | Define | Medium | patch | yes |
| `QNX-PORT-024` | Missing __QNX__ platform guard | Define | Low | patch | yes |
| `QNX-PORT-025` | linux/*.h includes | Header | Medium | patch | yes |
| `QNX-PORT-026` | elf.h path differences | Header | Low | patch | no |
| `QNX-PORT-027` | malloc.h → stdlib.h | Header | High | patch | yes |
| `QNX-PORT-028` | features.h | Header | High | patch | yes |
| `QNX-PORT-029` | execinfo.h | Header | Medium | patch | yes |
| `QNX-PORT-030` | inotify | API | Medium | patch + shim | no |
| `QNX-PORT-031` | getauxval | API | Medium | patch | yes |
| `QNX-PORT-032` | madvise Linux-only flags | API | Medium | patch | yes |
| `QNX-PORT-033` | CLOCK_MONOTONIC_RAW | API | High | patch | yes |
| `QNX-PORT-034` | pthread_setname_np signature | API | Medium | patch | yes |
| `QNX-PORT-035` | O_TMPFILE | API | Medium | patch | yes |
| `QNX-PORT-036` | Strip libraries from pkg-config/CMake | Linker | Medium | patch | no |
| `QNX-PORT-037` | CMAKE_SYSTEM_NAME not QNX | Build system | Medium | patch | yes |
<!-- GENERATED:END rules-summary -->

## Coverage matrix (generated)

<!-- GENERATED:BEGIN rules-coverage -->
Generated from `tests/fixtures/fixture-manifest.md` (planted violations) and `docs/testing/integration-test-registry.md` by `scripts/generate-docs.py`. Every rule is exercised by the in-process matcher coverage test (`IT-PORT-001`, `crates/foundry-port/tests/port_coverage.rs`) and the per-rule landmark spot checks (`IT-PORT-002`).

| Rule | Planted violation (fixture) | Exercised by | Status |
|---|---|---|---|
| `QNX-PORT-001` | `src/net.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-002` | `CMakeLists.txt` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-003` | `CMakeLists.txt` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-004` | `CMakeLists.txt` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-005` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-006` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-007` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-008` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-009` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-010` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-011` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-012` | `include/app.h` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-013` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-014` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-015` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-016` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-017` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-018` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-019` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-020` | `src/net.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-021` | `src/net.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-022` | `src/net.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-023` | `include/app.h` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-024` | `src/platform.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-025` | `include/app.h` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-026` | `include/app.h` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-027` | `include/app.h` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-028` | `include/app.h` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-029` | `include/app.h` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-030` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-031` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-032` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-033` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-034` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-035` | `src/main.c` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-036` | `CMakeLists.txt` | IT-PORT-001, IT-PORT-002 | TESTED |
| `QNX-PORT-037` | `CMakeLists.txt` | IT-PORT-001, IT-PORT-002 | TESTED |
<!-- GENERATED:END rules-coverage -->
