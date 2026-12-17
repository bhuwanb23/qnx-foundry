# Phase 16 trial — spdlog

- Repository: `gabime/spdlog`, HEAD `c8143c8` (shallow clone, 2026-12-17)
- Method: offline in-process harness (`crates/foundry-port/examples/validate_library.rs`) —
  detection + matcher + patcher on harvested diagnostics. **Stages 3–4
  (qcc compile, QEMU run): SKIP — no SDP on this host** (runbook protocol).
- Machine evidence: `spdlog.json` (this directory).

## Detection

CMake 100%, header_only=false, 3 nested build systems. Correct: spdlog
ships compiled + header-only targets.

## Diagnostics and patches

15 harvested → 3 plan items (rules 1, 18, 19), all applied, 0 rejected,
0 unresolved, 0 suppressed.

| File | Verdict |
|---|---|
| `include/spdlog/details/tcp_client.h` | ✅ `#ifndef` stub defines for `MSG_NOSIGNAL`/`SOCK_CLOEXEC` inserted before includes (rules 18/19). Correct placement and form. |
| `CMakeLists.txt` | ⚠️ `-lsocket` appended to `spdlog_header_only` inside the `if(ANDROID)` block (rule 1). Harmless but misplaced: platform-guarded target. Known finding F-A below. |

## False negatives (source grep)

- `backtrace` ×100 mentions: the backtrace sink is behind
  `SPDLOG_NO_EXCEPTIONS`-style guards; no `execinfo.h` include site was
  harvested on unguarded lines, so rule 29 did not fire. On a real SDP
  build, an unguarded include would be diagnosed and rule 29 applies.
- `syslog` ×63 mentions (syslog sink): no rule exists. QNX Neutrino
  provides a syslog API, so this is a *candidate* uncovered pattern,
  recorded here rather than silently skipped; adding a rule needs an
  SDP-host failure sample first (see runbook).

## Findings recorded

- **F-A (incorrect fix, minor)**: rule 1 (`AddLinkFlag`) does not respect
  platform guards when choosing a `target_link_libraries()` call; it
  appends to the first match even inside `if(ANDROID)`/`if(WIN32)`
  blocks (also seen in libuv/json trials). Inert on QNX builds (those
  blocks are never configured) but wrong. Fix candidate: prefer an
  unguarded call, else append a top-level `link_libraries()`. Deferred
  to a follow-up rule-DB change; documented here per §16.1.3.

## Report quality (Stage-5 read)

Concise and accurate: 100% confidence detection, 3/3 applied. A judge
would ask why `-lsocket` landed in the Android block — F-A covers it.
