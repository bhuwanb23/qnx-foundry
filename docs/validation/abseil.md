# Phase 16 trial — Abseil

- Repository: `abseil/abseil-cpp`, HEAD `c1a7cf5` (shallow clone, 2026-12-17)
- Method: offline in-process harness — detection + matcher + patcher on
  harvested diagnostics. **Stages 3–4 (qcc compile, QEMU run): SKIP —
  no SDP on this host** (runbook protocol).
- Machine evidence: `abseil.json` (this directory).

## Detection

CMake 100%, header_only=false, 23 nested build systems (per-target
CMakeLists). Correct.

## Diagnostics and patches

20 harvested → 10 plan items, 12 suppressed_by_guard, 0 unresolved;
6 applied, 4 rejected. Rules fired: 1, 3, 13, 14, 24 ×3, 26, 31, 33.

| File | Verdict |
|---|---|
| `absl/random/internal/nanobenchmark.cc` | ✅ `sched_setaffinity(pid, sizeof(set), &set)` → `ThreadCtl(_NTO_TCTL_RUNMASK, (void *)(&set), 0)` (rule 14). **This is the §16.1 arg-index fix verified on real code**: previously the size argument was used as the mask. |
| `absl/debugging/internal/vdso_support.cc` | ✅ `getauxval(AT_SYSINFO_EHDR)` wrapped with `#else 0` fallback (rule 31). Indentation of inserted directives is imperfect (cosmetic). |
| `absl/base/internal/sysinfo.cc` | ✅ `CLOCK_MONOTONIC_RAW`→`CLOCK_MONOTONIC` stub define (rule 33); rule-24 elif after `#include <sys/syscall.h>` block clean. |
| `absl/debugging/internal/elf_mem_image.h` | ✅ `<elf.h>`→`<sys/elf.h>` (rule 26). |
| `CMakeLists.txt` | ⚠️ `link_libraries(-lsocket)` appended (rule 1, finding F-A in spdlog.md); **one** copy (cross-target dedupe fix verified). |
| `absl/base/internal/sysinfo.cc` (2nd site) | ⚠️ Rejected by structural validation (`unbalanced delimiter before line 54`) — a wrap inside a macro-heavy region refused rather than guessed. Correct conservative behaviour. |

## Rejections (4)

- `no __linux__ conditional block without a __QNX__ branch found` ×2:
  rule-24 context items in files whose linux block shape the
  elif-inserter does not handle (nested/odd forms). Refused cleanly;
  recorded as a coverage gap for multi-line macro blocks.
- `no target_link_libraries() call found` ×1 (rule 3 remove-flag on
  Bazel-primary tree): Abseil's CMake is generated glue; correct refusal.
- `unbalanced delimiter` ×1: see table.

## False negatives (source grep)

`getrandom` ×13 — the `absl/random` internal implementation selects
backends by platform `#if`; the Linux site is `__linux__`-guarded
(suppressed class) and rule 13 fired once at an unguarded site.
`prctl` ×6: two `sys/prctl.h` includes are guard-suppressed; remaining
uses sit in guarded regions. `backtrace` ×36 / `execinfo` ×5: the
elf_mem_image path is handled by rule 26; execinfo.h includes are
guard-suppressed. No uncovered unguarded Linux-isms found.

## Report quality (Stage-5 read)

Credible: 12/20 diagnostics correctly recognized as already-guarded
upstream choices (Abseil is heavily platform-guarded), fixes where
unguarded. The two rule-24 refusals are the honest weak spot and are
named above.
