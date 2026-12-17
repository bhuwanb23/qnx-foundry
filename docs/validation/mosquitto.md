# Phase 16 trial — Mosquitto

- Repository: `eclipse-mosquitto/mosquitto`, HEAD `bc58528` (shallow
  clone, 2026-12-17)
- Method: offline in-process harness — detection + matcher + patcher on
  harvested diagnostics. **Stages 3–4 (qcc compile, QEMU run): SKIP —
  no SDP on this host** (runbook protocol).
- Machine evidence: `mosquitto.json` (this directory).

## Detection

CMake 90%, **header_only=false** (regression-fixed, see below), 37
nested build systems. Correct: compiled C broker/client libraries
whose targets live in `src/`, `lib/`, `client/` subdirectory
CMakeLists behind `custom_add_executable` wrappers.

## §16.1 misfires found and repaired here

1. **Header-only misclassification**: the root CMakeLists declares
   only `add_library(common-options INTERFACE)` + `add_subdirectory`
   calls, so a root-only compiled-targets scan said “header-only”.
   Fix: `tree_has_compiled_cmake_targets` walks subdirectory
   CMakeLists (depth ≤ 3, skipping `tests/` etc. so nlohmann/json
   stays header-only). Tier 0 tests pin both shapes.
2. **`include_is_guarded` false negative**: `#include <linux/in.h>`
   preceded by `#ifdef __ANDROID__` counted as “already guarded”
   (any preceding `#if` matched), parking the diagnostic forever.
   Fix: probe now uses `linux_guarded_lines` + guard-naming-directive
   check. Tier 0 test pins the Android shape.
3. **CMake flag duplication**: three `-lsocket` copies. Fix:
   cross-target dedupe in `edit_cmake_link_libs` (+ Tier 0 test);
   mosquitto trial now emits zero spurious link flags in its diff
   (its rules-3/4 flag *removals* correctly reject when absent).

## Diagnostics and patches

20 harvested → 20 plan items, 0 unresolved, 0 suppressed;
7 applied, 13 rejected. Rules fired: 3, 4, 13 ×9, 19 ×2, 23, 24 ×2,
25 ×2, 34.

| File | Verdict |
|---|---|
| `lib/net_mosq.c` | ✅ `#define _QNX_SOURCE` before includes (rule 13); `MSG_NOSIGNAL` stub (rule 19); `linux/in.h`/`linux/in6.h` now wrapped (rule 25, fix #2 visible). Cosmetic: the new `#ifdef __linux__` nests inside `#ifdef __ANDROID__` — dead on QNX either way, harmless. |
| `lib/net_mosq.h` | ✅ `MSG_NOSIGNAL` stub before `<sys/socket.h>`. |
| `lib/thread_mosq.c` | ✅ rule-24 `#elif defined(__QNX__)` after `#if defined(__linux__)` `_GNU_SOURCE` block. |
| `libcommon/random_common.c` | ✅ `getrandom()` → `/dev/urandom` statement-expression (rule 13). Note: the site sits in `#elif defined(HAVE_GETRANDOM)` — unreachable under a QNX-generated `config.h`, so the patch is inert there but correct where reachable. |

## Rejections (13)

- `no getrandom() call sites found` ×8: mention-vs-call harvester
  artifact (see libuv.md); patcher correctly refuses non-call sites.
- `-lrt`/`-ldl not present in any target_link_libraries()` ×3:
  remove-flag correctly no-ops when the flag is absent (this trial's
  build files don't link them).
- `already the two-argument QNX form` ×1 (rule 34): site already in
  QNX form; probe declines. Correct.
- `no __linux__ conditional block…` ×1: rule-24 shape refusal
  (same class as Abseil).

## False negatives (source grep)

`epoll_create` ×1 mention — Mosquitto is poll()-based by design, so
the absence of rule 5 is *correct*, not a gap. `syslog` ×33: no rule;
QNX provides syslog — candidate pattern, recorded for an SDP-host
failure sample. `pthread_setname_np` ×3 covered by rule 34.

## Report quality (Stage-5 read)

This trial earned its keep: three real porter bugs found and fixed
(header-only detection, guard probe, CMake dedupe), each now pinned
by a Tier 0 test. The report's detection line (header_only=false,
90%) now tells the truth.
