# Phase 16 — Post-Submission Hardening

## Overview

The Devpost submission closed December 15, 2026. Judging runs January 15–29, 2027. That window is thirty-one days of paid development time. The judges evaluate the repository as it exists at judging time — not as it existed at submission. This phase is not maintenance. It is a deliberate second sprint, informed by everything learned during Phase 11–13 development, targeted at the specific failure modes that only appear when the system meets real-world inputs at scale.

The submission proved the concept. This phase proves the product.

The hardening work divides into five tracks that run in parallel:

1. **Real-world porter validation** — run against 5+ real popular Linux libraries and repair any rules that misfire
2. **libqnxcompat target validation** — run the compat library against real QNX 8.0 on QEMU and verify runtime semantics
3. **Dashboard polish** — eliminate all visual roughness: flicker, resize artefacts, stale data indicators
4. **Edge case hardening** — systematically cover the cases the fixture library could not anticipate
5. **Performance tuning** — make every module fast enough that no user waits unnecessarily

A sixth track runs continuously across all five: README polish, GIF updates, and quick-start refinement as new capabilities become demonstrable.

---

## Sub-Phase 16.0 — Hardening Triage and Priority Model

### 16.0.1 — Why Triage First

Five tracks running simultaneously without priority means five tracks making equal progress toward nothing. The first action of Phase 16 is a structured triage that determines which failures, if discovered, would most damage the judge's impression of the tool, and addresses those first.

The triage model uses two axes: **visibility** (will a judge see this failure during a 15-minute evaluation?) and **severity** (if seen, how badly does it undermine the project's core claim?). High visibility + high severity failures are addressed in the first week. Low visibility + low severity are addressed in the third week if time permits.

**Tier A — Address Week 1:**
- Porter crashes or produces garbage output on a real popular library (high visibility because the demo uses a real library, high severity because the core value proposition breaks)
- libqnxcompat shims produce wrong behaviour at runtime (high severity: if the compat library silently misbehaves, everything built on it is unreliable)
- Dashboard enters an unrecoverable state (high visibility because judges will interact with the TUI directly)

**Tier B — Address Week 2:**
- Porter correctly detects violations but produces slightly wrong patches (medium severity: the build still fails, but the report is accurate)
- Edge cases that produce unhelpful error messages instead of panics (medium: not a crash, but bad UX)
- Performance regressions on larger codebases (medium: visible to a judge running the porter on a non-trivial library)

**Tier C — Address Week 3:**
- Minor cosmetic inconsistencies in output formatting
- Documentation inconsistencies discovered during real-world testing
- Performance improvements beyond the minimum acceptable threshold

### 16.0.2 — The Regression Contract

Every fix applied during hardening must be covered by a new or updated integration test before the fix is merged. This is not optional. The hardening phase should increase test count, not just fix code. Each real-world library test run that reveals a misfiring rule produces both a fix *and* a new Tier 0 unit test for that specific error pattern. By the end of Phase 16, the test suite is broader and denser than it was at submission.

---

## Sub-Phase 16.1 — Real-World Porter Validation

### 16.1.1 — Library Selection Criteria

The five target libraries are chosen to cover a matrix of dimensions rather than being picked arbitrarily:

- **Build system diversity:** At least two CMake, one Meson, one Autotools, one hybrid
- **C vs C++:** At least two pure C, two C++, one mixed
- **Complexity scale:** At least one header-only, one small single-purpose library, one medium library, one large multi-component library
- **QNX relevance:** All are plausible dependencies for real embedded/automotive/robotics QNX projects
- **Violation density:** Each is known or suspected to have different subsets of the 37 rules firing — good coverage means no two libraries trigger identical rule sets

**Selected libraries:**

**Library 1 — spdlog (C++, CMake, medium):** Already used in the codelab. The definitive baseline. If this doesn't port correctly after Phase 16, nothing else matters. Expected rules: linker flags, `_GNU_SOURCE`, thread naming, some header guards. This run is the regression check — it must still produce the same result as Phase 13's codelab documents.

**Library 2 — libuv (C, CMake/Autotools, large):** The async I/O library used by Node.js and many others. libuv has deep Linux-specific internals: epoll, eventfd, signalfd, inotify, timerfd, `SOCK_NONBLOCK`, `SO_REUSEPORT`, `TCP_FASTOPEN`, `MSG_NOSIGNAL`, `accept4`, `pipe2`, `getrandom`. It is the highest-density real-world test of the portability rules — many of the 37 rules exist specifically because of patterns that appear in libuv-style code. Expected difficulty: HIGH. Expected rules fired: 15–20. This library will reveal more rule misfires than any other target.

**Library 3 — nlohmann/json (C++, CMake, header-only):** Possibly the most widely-used C++ JSON library. Header-only, CMake-based, minimal Linux-isms. Expected rules: primarily `_GNU_SOURCE` and linker flag cleanup. Expected difficulty: LOW. Its purpose in the matrix is to verify that the porter correctly identifies a nearly-clean project, produces a minimal report, and does not introduce false-positive patches. The "no-op" correctness test.

**Library 4 — Abseil-cpp (C++, CMake, large multi-component):** Google's C++ common libraries. abseil has a sophisticated CMake build system with many components, internal dependency management, and platform detection logic. Expected rules: `sched_setaffinity`, `pthread_setname_np`, `CLOCK_MONOTONIC_RAW`, CMake `CMAKE_SYSTEM_NAME` injection, some header guards. Expected difficulty: MEDIUM-HIGH. Its purpose is to stress the build system detection and CMake toolchain injection, which must handle complex multi-target CMake projects correctly.

**Library 5 — Mosquitto (C, CMake/Autotools, medium):** The Eclipse MQTT broker/library, widely used in IoT — directly relevant to QNX's expansion into industrial automation and robotics. Expected rules: socket flags (`SOCK_NONBLOCK`, `MSG_NOSIGNAL`, `SO_REUSEPORT`), epoll, `-lsocket` injection, `-lpthread` removal, some platform guards. Expected difficulty: MEDIUM. Its purpose is to validate a networking-heavy library in a domain directly adjacent to QNX's target markets.

### 16.1.2 — The Validation Protocol

Each library run follows the same five-stage validation protocol. Skipping stages is not permitted — the protocol exists to ensure systematic coverage, not just to confirm that the build eventually succeeds.

**Stage 1 — Baseline capture:** Run `foundry port <library-url>` and capture the full JSON report. Record: rules fired, iteration count, elapsed time, final verdict, any rules that the porter acknowledges as unresolved.

**Stage 2 — Patch inspection:** Read every generated patch. For each changed file, verify manually that the transformation is semantically correct — not just syntactically valid. A patch that makes the code compile but changes its behaviour is worse than a patch that makes it fail to compile, because the latter is immediately visible and the former is a silent bug.

**Stage 3 — Compilation verification:** Apply the patches and attempt to compile with qcc for the x86_64 QNX target. Record the full compiler output. If compilation fails, determine whether the failure is a missing rule (a Linux-ism not yet in the database), a misfiring rule (a rule was incorrectly applied), or a genuine project-level incompatibility that is out of scope.

**Stage 4 — Runtime verification (Tier 3 when image available):** Deploy to QEMU and run the library's own test suite (if it has one) or the smoke test binary. Record pass/fail per test. Any runtime failures are investigated — compilation succeeds does not mean the compat shims behave correctly.

**Stage 5 — Report quality assessment:** Read the port report as a judge would. Is the report clear? Does it correctly explain what was done and why? Does the upstream PR description accurately describe the changes in terms that the library's maintainers would understand? Is anything missing that a real contributor would need?

### 16.1.3 — Rule Misfire Categories and Repair Strategy

Real-world library validation will reveal rule misfires. There are five categories of misfire, each with a different repair strategy:

**False positive — rule fires when it should not:** The detection pattern is too broad. Example: a rule that looks for `#include <linux/...>` fires inside a `#ifdef __linux__ ... #endif` block that was already correctly guarded. The patcher should not touch guarded blocks. Fix: tighten the detection pattern to check preprocessor context before firing. Add a Tier 0 test with the guarded variant that asserts the rule does not fire.

**False negative — rule does not fire when it should:** The detection pattern is too narrow. Example: the `-lpthread` removal rule looks for the exact string `target_link_libraries(... -lpthread ...)` but the library uses the imported target form `Threads::Threads` which also brings in `-lpthread` transitively. Fix: expand the detection pattern to cover the alternate form. Add a Tier 0 test for the new variant.

**Incorrect fix — rule fires and is correctly detected, but the patch is semantically wrong:** Example: the `MSG_NOSIGNAL` rule replaces the flag with per-thread signal masking at the call site, but the library wraps `send()` in a macro, and the patcher replaces the macro's internal `MSG_NOSIGNAL` correctly but fails to add the signal mask setup code at the actual call site. Fix: improve the patcher's scope detection — it needs to understand that a macro expansion is not the same as a direct call site. This is the hardest category to fix correctly.

**Ordering conflict — two rules fight each other:** Example: Rule 2A removes `-lpthread` from CMake, and Rule 2B removes `-lrt`. But the library's CMakeLists uses a custom function that concatenates link flags, and removing both in separate iterations leaves the concatenation function malformed. Fix: introduce an ordering constraint that ensures all linker-flag removal rules fire in a single pass, not across separate iterations.

**Cascade false positive — a cascade-secondary error is incorrectly matched to a rule:** The cascade identification algorithm marks downstream errors as secondary, suppressing them from rule matching. If the cascade identification is too aggressive, it may suppress an error that is actually a primary error coincidentally similar in pattern to a cascade-secondary. Fix: tune the cascade window (the maximum number of lines between a primary and its secondaries) and the cascade pattern (what message patterns qualify as cascade-secondary).

Each misfire found during real-world validation gets a repair, a regression test, and a note in the CHANGELOG. The rule database document is updated to document the repaired behaviour.

### 16.1.4 — Rule Database Expansion

Real-world validation will almost certainly reveal violations not in the 37-rule database. These become new rules. The expansion process follows the documented procedure from Phase 13's rules database document exactly: assign ID, determine detection pattern, determine fix strategy, implement detection, implement fix, update fixture, add test, update documentation.

The goal is not to reach a specific number of rules — it is to reach complete coverage of the violations found in the five target libraries. If libuv reveals 5 patterns not in the current database, those 5 become rules 38–42. The database is a living artefact.

---

## Sub-Phase 16.2 — libqnxcompat Target Validation

### 16.2.1 — Why Target Validation Is Different From Compilation Testing

Phase 11 (demo workloads) and Phase 12 (integration tests) verified that libqnxcompat compiles with qcc and links without undefined symbols. They did NOT verify that the runtime behaviour is correct. These are completely different things. A timer that creates its bridge thread correctly but delivers pulses 100ms late is not a usable timerfd shim. An epoll that correctly handles level-triggered events but silently drops edge-triggered events when the buffer is full is a production bug waiting to happen.

Target validation means running code on a real QNX 8.0 instance (QEMU is acceptable) and asserting that the runtime semantics match what the compat shims promise.

### 16.2.2 — The Compat Validation Test Suite

A dedicated C test program is written (compiled with qcc, targeting QNX 8.0) that exercises each of the six libqnxcompat modules with specific runtime assertions. This is not the integration test suite from Phase 12 — those test compilation. This is a QNX-side runtime test suite.

**epoll module runtime tests:**

*Level-triggered basic:* Create an epoll instance. Create a socket pair. Write 10 bytes to the write end. Register the read end with `EPOLLIN` (level-triggered). Call `epoll_wait`. Assert exactly one event is returned. Read 5 bytes. Call `epoll_wait` again. Assert one event is returned again (level-triggered means the fd is re-signalled as long as data remains). Read the remaining 5 bytes. Call `epoll_wait` with 0 timeout. Assert no events (buffer empty).

*Edge-triggered basic:* Same setup, but register with `EPOLLIN | EPOLLET`. Write 10 bytes. Call `epoll_wait`. Assert one event returned. Call `epoll_wait` again immediately with 0 timeout. Assert no events (edge-triggered: only fires on state change, not on persistent condition). Read all 10 bytes. Write 5 more bytes. Call `epoll_wait`. Assert one event returned (new state change occurred).

*EPOLLONESHOT:* Register with `EPOLLIN | EPOLLONESHOT`. Write bytes. Call `epoll_wait`. Assert one event. Call `epoll_wait` again. Assert no events (oneshot: automatically disarmed after first delivery). Re-arm with `epoll_ctl(EPOLL_CTL_MOD, ...)`. Call `epoll_wait`. Assert one event.

*Multiple file descriptors:* Register 10 socket pairs. Write to 3 of them. Call `epoll_wait` with `maxevents=10`. Assert exactly 3 events returned, corresponding to the 3 written pairs. Assert event fd values match the written pairs.

*Close interposer:* Register a socket fd. Close it without calling `epoll_ctl(EPOLL_CTL_DEL)`. Assert the epoll instance does not hold a dangling reference (verified by calling `epoll_wait` and asserting no events for the closed fd, and no EBADF errors).

**eventfd module runtime tests:**

*Counter semantics:* Create an eventfd with initial value 0. Write value 5 (as `uint64_t`). Write value 3. Read. Assert returned value is 8 (counter accumulates). Assert subsequent read with no writes blocks or returns EAGAIN (non-blocking mode).

*Semaphore mode:* Create with `EFD_SEMAPHORE`. Write value 1 three times. Read three times. Assert each read returns exactly 1 (semaphore mode: each read decrements by 1, not all-or-nothing).

*Non-blocking:* Create with `EFD_NONBLOCK`. Read with no prior writes. Assert return value is -1 and `errno` is `EAGAIN`.

**timerfd module runtime tests:**

*Absolute expiry:* Create a timerfd with `CLOCK_MONOTONIC`. Set to expire 50ms from now using an absolute time (relative offset). Wait. Read. Assert return value is 1 (one expiry occurred). Assert elapsed wall time is between 45ms and 100ms (allowing generous slack for QEMU timing variance).

*Periodic timer:* Set interval to 20ms. Wait 110ms. Read. Assert return value is 5 (±1 for QEMU timing variance). Assert subsequent read before next interval returns EAGAIN.

*Disarm:* Set a periodic timer. Disarm it by setting both `it_value` and `it_interval` to zero. Wait 100ms. Read. Assert EAGAIN (no expirations — timer was disarmed correctly).

*Interaction with epoll:* Register a timerfd with an epoll instance. Set a 30ms one-shot timer. Use `epoll_wait` to wait for the timer. Assert the timerfd becomes readable and epoll delivers the event.

**memfd_create module runtime tests:**

*Basic semantics:* Create a memfd. Write a known byte pattern. Seek to 0. Read back and assert byte pattern is identical. Assert the fd is a valid file descriptor that supports `ftruncate`, `mmap`, and `fstat`.

*Anonymous:* Assert the memfd does not appear in `/proc` or `/dev/shmem` (since the underlying shm object should be unlinked immediately after creation). Verify by attempting to open `/dev/shmem/<name>` and asserting it does not exist.

*Fork behaviour:* Fork a child process. Assert the child can read from the memfd via the inherited file descriptor. This validates that the fd is inheritable across fork, which Linux memfd guarantees and the shm_open implementation must preserve.

**misc module runtime tests:**

*getrandom:* Call with a 32-byte buffer. Assert return value is 32. Assert the returned bytes are not all zero (not a statistical guarantee, but zero across 32 bytes is astronomically unlikely). Call a second time. Assert the two results are not identical (again, astronomically unlikely to fail).

*accept4 with SOCK_NONBLOCK:* Create a listening socket. Connect a client. Call `accept4` with `SOCK_NONBLOCK`. Assert the returned socket fd is valid. Assert that attempting to `recv` with no data returns -1 with errno `EAGAIN` (confirming non-blocking mode is set).

*pipe2 with O_CLOEXEC:* Call `pipe2` with `O_CLOEXEC`. Assert both fds have the `FD_CLOEXEC` flag set via `fcntl(F_GETFD)`.

*MSG_NOSIGNAL:* Set up a socket pair. Close the read end. Send to the write end with `MSG_NOSIGNAL`. Assert the return value is -1 with errno `EPIPE`, and that SIGPIPE was NOT delivered to the process (verified by setting a SIGPIPE handler that sets a flag, then asserting the flag is not set after the send).

**sched_compat module runtime tests:**

*sched_setaffinity:* Get the current CPU count via `sysconf(_SC_NPROCESSORS_ONLN)`. Build a CPU mask with only CPU 0 set. Call `sched_setaffinity`. Assert return value is 0. Run a busy loop for 10ms. Use `ThreadCtl(_NTO_TCTL_RUNMASK_GET_AND_SET)` to read back the affinity and assert CPU 0 is the only bit set.

### 16.2.3 — Failure Response Protocol

Each runtime test has three possible outcomes: PASS, FAIL, or SKIP (if the specific QNX behaviour cannot be tested in the QEMU environment due to emulation limitations).

**FAIL outcomes** are categorised:
- **Semantic error:** The shim's behaviour diverges from Linux semantics in a way that would break real applications (e.g., eventfd semaphore mode counts incorrectly). This is a Tier A failure — fix immediately before judges evaluate.
- **Performance issue:** The shim is semantically correct but unacceptably slow (e.g., timerfd with 20ms interval is delivering at 200ms due to QNX pulse delivery overhead). Document the performance characteristic. If fixable, fix. If not, document it as a known limitation with a clear note in `libqnxcompat/README.md`.
- **Edge case divergence:** Behaviour diverges only in a specific edge case that most applications do not exercise (e.g., eventfd non-blocking read returns a different errno than Linux). Document precisely which errno Linux returns vs. what the shim returns. Assess whether any real application would break.

**SKIP outcomes** are explicitly documented in the test results rather than silently ignored. A SKIP means "this behaviour cannot be validated in this environment" — it does not mean "this behaviour is correct."

---

## Sub-Phase 16.3 — Dashboard Polish

### 16.3.1 — The Three Roughness Categories

Dashboard roughness falls into three categories identified during Phase 10 development that are only fully visible under real-world conditions:

**Visual roughness:** Flicker on data refresh, panel borders that redraw unnecessarily, stale data indicators that flash even when data is current, colour transitions that look jarring on terminals with limited colour support.

**Interaction roughness:** Resize handling that leaves artefacts (content from the old layout visible after resize), modal dialogs that don't dismiss correctly on Escape, keyboard navigation that wraps incorrectly at boundary conditions, action bar labels that are truncated on 80-column terminals.

**Data roughness:** Panels that show PENDING spinners for longer than necessary during first load, job state file parsing that fails silently if a file is partially written (the atomic write guarantee reduces this but does not eliminate it under heavy I/O), QEMU instance state that shows STALE when the instance is actually running (SSH probe timing issue).

### 16.3.2 — Smooth Refresh Algorithm

The current implementation uses a dirty flag to prevent redundant renders. During hardening, this is extended into a full differential refresh model for each panel.

Each panel maintains two versions of its data: the **committed state** (what is currently on screen) and the **pending state** (what the latest poll produced). On each render tick, the panel computes the diff between committed and pending. If the diff is empty (no visible change), the panel is not redrawn. If the diff is non-empty, only the rows/cells that changed are updated — not the entire panel.

The practical effect: a panel showing 10 QEMU instances where only instance #3's status changed from `STARTING` to `RUNNING` redraws exactly one row. The other 9 rows are not touched. On a 60Hz refresh loop, this eliminates the visual flutter caused by redrawing unchanged content.

For the port job progress panel, smooth refresh means the three progress bars advance continuously (using real-time interpolation between known data points) rather than jumping discretely when the state file is re-read. The interpolation uses the last-known error count and the current iteration's elapsed time to project a smooth progress value between state file reads.

### 16.3.3 — Resize Handling

The current implementation calls `terminal.clear()` on resize and redraws from scratch. This is correct but causes a full-screen flash on terminals that have a brief blank-frame between the clear and the first render.

The hardened resize handling uses Ratatui's `backend.size()` poll to detect resize events before the next render tick. When a resize is detected, the layout engine recomputes panel geometry for the new terminal size, then renders the full layout in a single pass. The key improvement is that the render happens on the same tick as the resize detection — there is no intermediate blank frame.

For the specific case of resize below the 80×24 minimum, the hardened version shows a helpful inline message within the constrained space (not a full-screen error) explaining the minimum size requirement, so the user understands why the layout has collapsed rather than seeing a corrupted display.

### 16.3.4 — Stale Data Indicator Accuracy

The STALE indicator currently fires when the data freshness timestamp exceeds the poll interval by more than 50%. This was chosen conservatively to avoid false FRESH indicators when polling is slow. During real-world testing, this produces false STALE indicators on fast machines where the poll completes within 90% of the interval.

The hardened model uses a **polling lifecycle state** rather than a timestamp threshold. Each panel tracks: `IDLE` (no poll in progress), `POLLING` (poll started, not yet returned), `FRESH` (poll completed successfully within the last interval), `STALE` (poll completed but data is older than 2× the interval), `DEAD` (poll has not completed within 5× the interval — connection likely lost).

The transition from `FRESH` to `STALE` only occurs after a completed poll returns data that is older than expected — not after a time threshold. This eliminates false STALE indicators caused by background poller timing jitter.

### 16.3.5 — Modal Dialog Hardening

The three dashboard modals (Boot QEMU, Port Repo, Scaffold) each have three known rough edges that are fixed during hardening:

**Input validation feedback:** Currently, entering an invalid value (e.g., a non-existent image path in the Boot QEMU modal) shows no error until the action is submitted. The hardened version validates inline — after each keystroke for fields with validateable values — and shows a small inline error indicator at the bottom of the modal field.

**Dismiss consistency:** The Escape key dismisses modals in the current implementation, but pressing Enter on a "Cancel" button does not. The hardened version ensures all modals have consistent dismiss mechanics: Escape always cancels, Enter on a focused Cancel button also cancels, Tab cycles focus between form fields and buttons.

**State preservation on resize:** If the terminal is resized while a modal is open, the current implementation closes the modal (the state is lost). The hardened version preserves modal state through resize events by storing the modal's current field values independently of the layout geometry.

---

## Sub-Phase 16.4 — Edge Case Hardening

### 16.4.1 — Missing or Unrecognised Build System

The porter's build system detection step returns a confidence score. The current implementation requires a minimum confidence of 0.5 to proceed. Below this threshold, the porter exits with an error message: "Build system not recognised."

The hardened version adds a `--build-system` override flag and improves the detection algorithm for edge cases:

**Projects with no CMakeLists.txt, Makefile, or meson.build:** These are common in header-only libraries distributed as a single directory. The hardened detection recognises the header-only pattern (a directory containing only `.h`/`.hpp` files and no build scripts) and reports `build_system: header-only` with a specialised handling path that generates a minimal CMakeLists.txt for QNX compilation testing rather than attempting to detect and patch a non-existent build system.

**Projects with multiple build systems:** A project that has both a `CMakeLists.txt` and a `Makefile` (common for libraries that support both). The current implementation picks the highest-confidence detection. The hardened version reports all detected build systems in the JSON report and applies the same toolchain injection to all of them, since the user may choose either.

**Meson projects:** The initial implementation covers Meson at a basic level. Hardening extends the Meson path to handle `meson_options.txt` correctly, inject the QNX cross-compilation definition file (Meson uses a different mechanism than CMake toolchain files — a cross-file in INI format), and handle Meson's wrap dependency system when wraps reference Linux-specific packages.

**Autotools projects with generated configure scripts:** Some Autotools projects do not have a hand-written `configure.ac` — their `configure` script is pre-generated and not in the repository. The hardened detection handles this by recognising the generated `configure` script pattern and working with the pre-generated script directly, rather than attempting to invoke `autoreconf`.

### 16.4.2 — Project Already QNX-Compatible

When the porter runs against a project that already has QNX support (e.g., a library that has previously been ported), two failure modes exist:

**False positives from existing guards:** A correctly guarded block like:
```c
#ifndef __QNX__
#include <sys/epoll.h>
#endif
```
...should trigger zero rule matches. If the patcher's guard-context detection is imprecise, it may fire Rule 3 (epoll header) even inside the guard. The hardened patcher treats any source location inside a `#ifndef __QNX__` block as exempt from all rules. This was partially implemented in Phase 5 but not fully validated against real-world guarded code patterns.

**Over-aggressive libqnxcompat injection:** A project that already links against its own QNX compatibility layer should not have libqnxcompat injected. The hardened porter checks for the presence of QNX-specific headers or QNX-specific CMake variables before injecting the libqnxcompat dependency, and skips the injection if the project already has QNX-compatible equivalents.

The porter's report for an already-compatible project should clearly communicate: "No violations found. This project may already support QNX or requires only minor verification." A clean report is a correct output — the hardened version ensures it is communicated clearly rather than producing an empty report that looks like an error.

### 16.4.3 — macOS Host Support

The Foundry binary is distributed for macOS (arm64 and x86_64). Several modules have macOS-specific edge cases that do not exist on Linux:

**`foundry doctor` on macOS:** The KVM check is not applicable on macOS. The hardened version detects the host OS and substitutes the HVF (Hypervisor.framework) check on macOS. The QEMU flag builder already supports HVF (`-accel hvf`), but the doctor check was not updated to verify HVF availability. The hardened check: probe `/usr/bin/hcutil` or the macOS virtualization entitlement system to determine if HVF is available.

**`foundry qemu` on macOS:** QEMU on macOS behaves differently from Linux in three ways: the default bridge networking is unavailable without a setuid helper, tap interfaces require different setup, and HVF acceleration requires explicit enablement. The hardened QEMU flag builder adds macOS-specific flags and documents the macOS networking setup (NAT mode instead of bridge) in both the CLI help text and the architecture document.

**`foundry port` on macOS:** The build execution engine uses `tokio::process` to spawn qcc and CMake. On macOS, the QNX SDP sets up environment variables in a way that may not persist across spawned subprocesses if the user's shell configuration sources them in a non-inherited way. The hardened version explicitly re-sources the QNX environment setup in each spawned subprocess, using the QNX-standard `source qnxsdp-env.sh` mechanism.

**Binary distribution for macOS:** The macOS release binary requires code signing to run without Gatekeeper warnings. The hardened release pipeline adds an ad-hoc signature (`codesign --sign -`) for the unsigned binary so that macOS users can run it without manually approving it in System Preferences. A fully notarised binary (requiring an Apple Developer account) is out of scope, but ad-hoc signing eliminates the most common barrier.

### 16.4.4 — Network and I/O Edge Cases

**Git clone failures:** The porter's clone stage currently retries once on network errors. The hardened version implements exponential backoff for clone retries (3 retries at 2s, 4s, 8s intervals), distinguishes between transient network errors (retry) and permanent errors like 404 (do not retry, report clearly), and provides a `--local <path>` flag to skip cloning entirely when the user already has the repository.

**Partial state file reads:** The QEMU state file and port job state file are written atomically via lock + temp-file rename. However, the rename is not atomic across filesystem boundaries, and the reader can observe a partially-renamed file on some Linux kernels under extreme I/O pressure. The hardened reader validates JSON schema before using any state file — if the file fails schema validation, it is treated as `DEAD` rather than causing a parse panic.

**SSH connection drops mid-operation:** `foundry qemu deploy` transfers files via SCP. If the SSH connection drops mid-transfer, the current implementation reports a generic connection error. The hardened version: detects incomplete transfers via post-transfer size verification, automatically retries with a fresh SSH connection (up to 3 retries), and distinguishes between connection drops (retry) and authentication failures (do not retry, report immediately).

**Large log files in `foundry analyze logs`:** The slog2 parser is designed for streaming (line-by-line reading). However, the sparkline computation and burst detection algorithms buffer events in memory. For extremely large log files (>100k lines), the burst detection's sliding window could accumulate significant memory. The hardened version caps the sliding window at 10,000 events and uses reservoir sampling for the sparkline bucket computation, capping memory usage at O(1) regardless of log file size.

### 16.4.5 — `foundry migrate` Edge Cases

**Binary files in the scan path:** The migration scanner uses `walkdir` to enumerate files and `ignore` to apply `.gitignore` patterns. If the scan path contains binary files (compiled objects, images, archives), the regex engine should not attempt to scan them. The current implementation checks file extension before scanning. The hardened version adds a heuristic binary detection check on the first 512 bytes: if more than 10% of bytes are non-UTF-8, the file is treated as binary and skipped, with a debug-level log message.

**Symbolic links and circular references:** `walkdir` handles symbolic links but can be confused by circular symlink structures. The hardened version passes `follow_links: false` to walkdir by default and adds a `--follow-links` flag for users who need it, with a warning about circular reference risk.

**Files with inconsistent line endings:** QNX projects developed on Windows may have CRLF line endings. The regex patterns in the dual-engine detect CRLF correctly because Rust's regex engine matches `$` to both `\n` and `\r\n` by default. However, the tree-sitter engine may not. The hardened tree-sitter path normalises line endings to LF before passing content to the parser, then maps byte offsets back to the original content for accurate source location reporting.

---

## Sub-Phase 16.5 — Performance Tuning

### 16.5.1 — Performance Baselines and Targets

Performance tuning without baselines is guesswork. The first action of this sub-phase is to establish baseline measurements for each module's most performance-sensitive operation, using the real-world library test cases from Sub-Phase 16.1.

**Measurement approach:** Each benchmark runs 5 times on a cold filesystem cache (drop caches between runs on Linux), discards the first run as a warm-up artefact, and reports the median of the remaining 4. All measurements are taken on the same reference machine (documented hardware spec) so they are comparable across Phase 16 iterations.

**Baseline metrics to establish:**
- `foundry port` total pipeline time for each of the 5 target libraries (from clone to report)
- `foundry migrate` scan time for the QNX 7.x fixture and for the libuv codebase (larger, real-world scale)
- `foundry analyze logs` parse time for the 2000-line Log B fixture and a synthesised 50,000-line log
- `foundry doctor` total check time
- `foundry dashboard` time-to-first-frame (from invocation to first visible render)
- Dashboard render loop frame time (99th percentile frame time, not average)

**Performance targets (not minimums — improvements above these are still welcome, but these are the thresholds below which user experience is acceptable):**
- `foundry port` on spdlog: under 3 minutes total (excluding QEMU boot)
- `foundry port` on libuv: under 8 minutes total
- `foundry migrate` on a 50,000-line codebase: under 10 seconds
- `foundry analyze logs` on a 50,000-line log: under 2 seconds
- `foundry doctor`: under 5 seconds
- Dashboard time-to-first-frame: under 500ms
- Dashboard 99th percentile frame time: under 10ms (100 FPS equivalent)

### 16.5.2 — Porter Performance Tuning

The porter's inner loop — error parsing → rule matching → AST patching → rebuild — runs sequentially by necessity (each rebuild's output depends on the previous iteration's patches). But within each stage, parallelism is available:

**Parallel file patching:** The AST patcher currently processes files sequentially — one file at a time per iteration. Files are independent of each other at the patching stage. The hardened patcher processes files in parallel using a `rayon` parallel iterator, with each file's patch work happening on a separate thread. For projects with many source files (abseil has hundreds), this can reduce the patching stage from O(N) sequential to O(N/threads) parallel.

The constraint: the git commit that records each iteration must include all patches from that iteration atomically. Parallelisation is at the patching level, not the commit level. The parallel patcher collects all results, then the commit happens after all patches are applied.

**tree-sitter parser caching:** The tree-sitter parser re-parses each file on every pass within a five-pass iteration. If a file is not modified during a pass, it does not need to be re-parsed. The hardened patcher maintains a parse cache: a mapping from file content hash to parsed tree. On each pass, if the hash is unchanged, the cached tree is used. For large projects where most files are unaffected by any given rule, this eliminates most of the re-parse overhead.

**Build system detection caching:** Build system detection currently re-reads and re-analyses all build files on every invocation. For the convergence loop where the porter rebuilds 2–5 times, the build system does not change between iterations. The hardened porter caches the detection result after the first run and reuses it for all subsequent iterations.

### 16.5.3 — Migration Scanner Performance Tuning

The migration scanner's regex engine uses `RegexSet` for single-pass multi-pattern matching. This is already optimal for the regex layer. The performance bottleneck is the tree-sitter layer: for each file, the scanner parses the full AST even when only a small number of tree-sitter patterns are relevant.

**Pattern pre-filtering:** Before invoking tree-sitter, the scanner runs a fast byte-level pre-filter on each file. The pre-filter checks for the presence of specific byte sequences (the function names, macro names, or type names that tree-sitter patterns look for). If none of the byte sequences are present, the file is skipped for tree-sitter analysis. This reduces tree-sitter invocations on clean files from O(files) to O(files_with_suspect_content).

**Parallel file scanning:** `foundry migrate` uses `walkdir` for file enumeration. The scan itself is parallelisable — each file's regex and tree-sitter analysis is independent. The hardened scanner uses `rayon`'s parallel iterator to process files concurrently. This is effective for I/O-bound workloads on fast SSDs (the common case for developer machines).

**Watch mode efficiency:** The watch mode currently re-scans all files on any file system event. The hardened watch mode tracks file modification timestamps and only re-scans modified files. For a large codebase with a single file change, the incremental scan time should be proportional to the size of the changed files, not the entire codebase.

### 16.5.4 — Log Analyzer Performance Tuning

The log analyzer's current bottleneck is the burst detection algorithm. The sliding window burst detection is O(N) in the number of log lines, but the constant factor is high because each window evaluation computes a dominant pattern via numeric token stripping and string comparison.

**Dominant pattern extraction optimisation:** Rather than recomputing the dominant pattern across the full sliding window on every new line, the hardened version uses a frequency map with lazy eviction. When a new line enters the window, its pattern is added to the frequency map. When the oldest line exits the window, its pattern is removed. The dominant pattern is the key with the highest value — updated incrementally rather than recomputed from scratch. This reduces burst detection from O(N×W) to O(N) where W is the window size.

**Streaming parse for large files:** The current log parser reads the entire file into memory before processing. For very large log files (>100MB, common in production crash scenarios), this is unacceptable. The hardened parser uses a streaming reader that processes one line at a time, maintaining only the sliding window and running statistics in memory. Peak memory usage is bounded by the window size, not the file size.

### 16.5.5 — Dashboard Render Performance Tuning

**Frame time profiling:** Add lightweight frame time instrumentation to the render loop — record the wall time for each `terminal.draw()` call and maintain a rolling 1000-frame window. Expose this via a `foundry dashboard --perf` flag that overlays frame time statistics in the action bar. This makes render performance visible during development without requiring external profiling tools.

**Ratatui backend buffer optimisation:** Ratatui's `CrosstermBackend` uses differential rendering — it only writes changed cells to the terminal. The hardened dashboard ensures that panel widgets do not perform unnecessary string formatting in the render path. Specifically: formatted strings (uptime calculations, elapsed time displays, file sizes) are pre-computed by the background pollers and stored in the data model, not recomputed on each render tick. The render path should be pure layout and paint, with no computational work.

**Background poller scheduling:** Currently all four pollers run on independent tokio intervals. If all four happen to trigger simultaneously (possible since they may be initialised at the same time), the channel fills with updates that the render loop must process in a burst. The hardened poller scheduling staggers the initial delay of each poller by `interval/4` so that in steady state, pollers fire roughly evenly distributed across the interval — one poll every `interval/4` time rather than four polls simultaneously.

---

## Sub-Phase 16.6 — README Polish and Visual Asset Updates

### 16.6.1 — Post-Hardening README Accuracy Pass

After five real-world library ports, libqnxcompat runtime validation, and dashboard polish, the README requires an accuracy pass to reflect the improved system:

**Quick start update:** The quick start's Path 3 ("I want to port a library") now has a broader example set. The spdlog example remains primary (it is the codelab anchor). A secondary example showing libuv — a harder, more impressive case — is added as a "want to see more?" callout, linking to the codelab's extended examples appendix.

**Feature overview table update:** If Phase 16 adds new rules to the database (expected), the porter row is updated: "detects and fixes 37 categories" becomes "detects and fixes 40+ categories" (or the accurate count). The rule count is auto-generated from the rule database, so this update is effectively free.

**Known limitations section:** A "Known Limitations" collapsible section is added to the README — a brief one (3–5 bullets pointing to the architecture document's full treatment). Judges who look for intellectual honesty rather than puffery will appreciate this. It also pre-empts the most common criticism: "this tool doesn't handle X" — the README says so first, with a clear explanation of why.

### 16.6.2 — GIF Demo Updates

The original GIF from the submission covers: doctor → scaffold → qemu boot → port spdlog → dashboard. Post-hardening GIFs add:

**GIF 2 — libuv port (the impressive one):** A 45-second GIF showing `foundry port https://github.com/libuv/libuv --qemu-instance demo`. libuv has more violations than spdlog, so the pipeline goes through more iterations and applies more rules. The convergence loop being visible (3–4 iterations before green) is actually more impressive than a one-shot success — it shows the tool working through a genuinely hard problem.

**GIF 3 — Migration scanner in watch mode:** 20-second GIF showing `foundry migrate --watch` running against a codebase, then a file being edited to remove a migration issue, and the scanner's progress indicator updating in real time to show improvement. This demonstrates the developer workflow integration.

**GIF 4 — Dashboard with live data:** 30-second GIF showing the dashboard running with a real QEMU instance active and a port job in progress. The job progress panel's smooth progress bars updating, the QEMU panel showing SSH port and uptime, the doctor panel showing READY. This demonstrates the platform's monitoring capability in a way that static screenshots cannot.

GIF file size discipline: each GIF is recorded at a reduced colour depth (256 colours) and 10–15 FPS to keep file size under 3 MB. The colour reduction is performed after recording using a palette-optimisation pass. The result should be visually clear on GitHub's README renderer without slowing page load.

### 16.6.3 — Quick Start Validation

The quick start is re-executed top-to-bottom against the hardened binary on a clean machine (a fresh Linux VM with no QNX environment configured) to verify that every command produces the documented output and no step fails silently. Any step that produces different output is updated to match reality.

Three specific improvements identified during Phase 13:

**More actionable error guidance:** When `foundry doctor` shows NOT READY, the quick start currently says "see the README's setup section." The hardened quick start inlines the three most common fixes (setting `QNX_HOST`/`QNX_TARGET`, installing Rust QNX targets, installing QEMU) directly in the quick start rather than pointing away. Users who hit these errors during quick start should be unblocked without navigating.

**Expected output for partial environments:** The quick start currently shows expected output only for the happy path (all tools present, READY verdict). The hardened quick start adds a collapsible section showing expected output for a PARTIAL environment (QNX SDP present, QEMU missing) so a user in that state understands they are seeing correct behaviour, not a bug.

**Copy-safe commands:** All commands in the quick start are verified to be copy-pasteable from GitHub's rendered Markdown — no invisible Unicode characters, no smart quotes, no line-continuation characters that GitHub may render incorrectly.

---

## Definition of Done

Phase 16 is complete when all of the following are true:

1. **Five real-world libraries validated:** All five target libraries (spdlog, libuv, nlohmann/json, abseil-cpp, mosquitto) have been run through the full porter pipeline. Each has a documented run report (JSON format, committed to `docs/validation/`) showing the rules applied, iteration count, and final verdict. At minimum three of the five produce a PORTED verdict. Any failures are documented as known limitations or tracked issues with root cause analysis.

2. **Rule database stable or expanded:** The rule database post-validation contains at least 37 rules (all original rules) and any new rules discovered during validation, each documented and tested. No existing rule was removed — only refined or supplemented.

3. **libqnxcompat runtime tests pass:** All runtime tests from Sub-Phase 16.2 that are not marked SKIP pass on a real QNX 8.0 instance running in QEMU. All SKIP outcomes are documented with the specific reason. No runtime test returns FAIL for a Tier A failure (semantic error that breaks real applications).

4. **Dashboard polish complete:** No observable flicker during data refresh at the standard poll intervals. Terminal resize from 120×40 to 80×24 and back produces no visual artefacts. All three modals have consistent dismiss mechanics. The STALE indicator does not fire false positives on a machine where data is actually current. All dashboard tests from Phase 12 still pass.

5. **Edge cases handled:** The porter correctly identifies and reports (without crashing) all four build system edge cases: missing build system (header-only), multiple build systems, Meson projects with cross-files, pre-generated Autotools configure scripts. The porter correctly produces a CLEAN report with no false-positive patches on the nlohmann/json already-compatible project. macOS host works without manual workarounds for the three documented macOS-specific differences.

6. **Performance targets met:** All six performance metrics meet their documented targets: porter on spdlog under 3 minutes, porter on libuv under 8 minutes, migrate on 50k lines under 10 seconds, log analysis on 50k lines under 2 seconds, doctor under 5 seconds, dashboard time-to-first-frame under 500ms, dashboard 99th percentile frame time under 10ms. Measurements are documented in `docs/PERFORMANCE.md` with the reference machine spec and methodology.

7. **New integration tests added:** Every rule misfire repaired during Sub-Phase 16.1 has a corresponding new Tier 0 integration test that would have caught it before the fix. The integration test count is higher than at the Phase 12 baseline.

8. **README is accurate and polished:** Quick start validated on a clean machine. All expected outputs match reality. Feature overview table reflects current rule count. At least two new GIF demos added (libuv port, dashboard with live data). Known limitations section present. All links functional.

9. **No regressions from Phase 12:** The full Tier 0 and Tier 1 test suites pass without modification. No test that passed at the Phase 12 Definition of Done now fails. Hardening improves the system without breaking what already worked.

10. **Validation reports committed:** The five real-world library validation reports, the libqnxcompat runtime test results, and the performance benchmark results are all committed to the repository in `docs/validation/` so judges can inspect the evidence directly without running anything.