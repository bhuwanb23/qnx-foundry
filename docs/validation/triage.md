# Phase 16 Triage — visibility × severity ordering

Date: 17 December 2026. Baseline: 739 passing tests at Phase 13 close
(`cargo test --workspace`, 1 ignored). Host for this pass: Windows,
network available, **no QNX SDP/`qcc`, no QEMU image, no C compiler,
no TTY** — items needing those are authored precisely and gated to
the SDP runbook, never claimed as run.

## Regression contract (spec §16.0.2)

Every hardening fix lands with a new or updated Tier 0 test in the
same change. Test count at Phase 16 close must exceed the 739
baseline. Misfires found by trials get: fix + regression test +
RULES.md/CHANGELOG note. Generated docs are regenerated in the same
change (drift guards enforce).

## Tier A — judges see it, core claim breaks (do first)

| # | Item | Visibility | Severity | Where |
|---|---|---|---|---|
| A1 | Porter misfires (false pos/neg, wrong patches) on the 5 trial libraries — demo path is a real-library port | High | High | §16.1 trials |
| A2 | Guard-context errors: `#ifndef __QNX__` blocks currently *not* exempt (only `__linux__` branches are) — real-world already-guarded code gets rewritten | High | High | §16.4.2 |
| A3 | Dashboard false-STALE from pure timestamp thresholds; modals that trap input or lose state on resize — judges interact with the TUI directly | High | High | §16.3 |
| A4 | `libqnxcompat` runtime semantics unverified (compile-only so far) | Medium | High | §16.2 suite authored; execution gated |

## Tier B — visible degradation, core claim survives

| # | Item | Where |
|---|---|---|
| B1 | Slightly-wrong patches from trial findings (ordering/cascade) | §16.1 repairs |
| B2 | Clone has no retry/backoff; permanent-vs-transient errors indistinguishable | §16.4.4 |
| B3 | State files trusted blindly on read (partial/corrupt JSON → panic paths) | §16.4.4 |
| B4 | Migrate follows symlinks by default (`follow_links(true)` in watch); binary files scanned | §16.4.5 |
| B5 | Whole-file log loading + O(N·W) burst recomputation (50k-line logs) | §16.5 |
| B6 | No port `--build-system` override; multi-system projects "will not be used" alternates | §16.4.1 |
| B7 | Sequential patch/scan on large trees (abseil-scale) | §16.5 (rayon approved) |
| B8 | SCP drops mid-transfer reported generically, no verify/retry | §16.4.4 |

## Tier C — cosmetic / beyond-threshold

| # | Item | Where |
|---|---|---|
| C1 | Dashboard resize blank-frame flash; sub-80×24 layout collapse messaging | §16.3.3 |
| C2 | Poller burst collisions (4 pollers firing simultaneously) | §16.5.5 |
| C3 | Frame-time visibility (`--perf`) | §16.5.5 |
| C4 | README known-limitations section; PARTIAL quick-start branch | §16.6 |
| C5 | Extra GIFs (watch-mode now; libuv/dashboard gated shot-lists) | §16.6 |
| C6 | macOS: doctor HVF check, release codesign, CI macos job (code + CI; real-Mac run gated) | §16.4.3 |

## Explicitly gated (SDP/QEMU/TTY/host resources absent here)

- §16.1 Stages 3–4: `qcc` compilation of trial patches, QEMU runtime.
- §16.2: executing the libqnxcompat runtime suite on QNX/QEMU.
- Dashboard TTY visual behaviour (flicker, resize artefacts).
- Real macOS host behaviour; porter wall-clock totals on SDP hardware.

All four are written as exact runbook procedures with SKIP-labeled
recording formats in the validation reports.

## Trial findings (§16.1, appended 2026-12-17)

All 5 libraries trialled offline in-process (`spdlog.md`, `libuv.md`,
`nlohmann-json.md`, `abseil.md`, `mosquitto.md`). A1 misfires found
and repaired, each with a Tier 0 test:

| Finding | Class | Repair |
|---|---|---|
| `include_is_guarded` accepted any preceding `#if` (e.g. `__ANDROID__`) → permanently parked diagnostics (mosquitto) | False negative | Probe rewritten on `linux_guarded_lines` + guard-naming directive |
| CMake header-only scan root-only → mosquitto misclassified | Incorrect detection | Subdirectory CMake walk (tests/ skipped) |
| `sched_setaffinity` patch used size arg as RUNMASK mask (abseil) | Incorrect fix | `args[1]` → `args[2]` |
| Rule 24 `#elif` inserted before `#elif __linux__` branches (abseil) | Ordering | Branch-state tracking in elif inserter |
| GuardCallSites wrapped declarations (`static int ev_poll(`) | Incorrect fix | Declaration-site skip |
| CMake `-lsocket` duplicated per target (mosquitto) | Incorrect fix | Cross-target dedupe |
| Rule 34 missed Unicode-quoted clang diagnostics (libuv) | False negative | ‘’ “” quote pattern added |
| Symbol diag on `defined(X)` directive line patched → nesting corruption (json) | Cascade | Directive-line guard suppression, symbol-keyed |
| Rule 1 appends `-lsocket` inside `if(ANDROID)`/`if(WIN32)` blocks (spdlog/libuv/json) | Incorrect fix, minor | **Finding F-A: documented, deferred** — inert on QNX; fix needs target-selection policy change |
| `syslog` (spdlog/mosquitto), `linux/errqueue.h` (libuv): no dedicated rule | Coverage gap | Recorded; QNX has syslog; needs SDP failure sample before a new rule |

B1 (ordering/cascade) is closed by the elif + directive-line repairs.
Harness artifacts (mention-vs-call diagnostics, single-pass line
shifts) are documented per-library; the patcher's refusals on those
are correct behaviour, exercised by the structural validator.
