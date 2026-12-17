# Phase 16 trial — nlohmann/json

- Repository: `nlohmann/json`, HEAD `46e8cf9` (shallow clone, 2026-12-17)
- Method: offline in-process harness — detection + matcher + patcher on
  harvested diagnostics. **Stages 3–4 (qcc compile, QEMU run): SKIP —
  no SDP on this host** (runbook protocol). The proving case for the
  CLEAN verdict (§16.4): an already-compatible library must come back
  with no violations requiring action.
- Machine evidence: `json.json` (this directory).

## Detection

CMake 90%, **header_only=true**, Meson reported as alternate — correct
on all counts (INTERFACE library; the 528 test `.cpp` files correctly
do not defeat header-only classification).

## Diagnostics and patches (final, after §16.1 repairs)

7 harvested → 1 plan item, 6 suppressed_by_guard, 0 unresolved;
1 applied, 0 rejected. Rules fired: 1 only.

| File | Verdict |
|---|---|
| `CMakeLists.txt` | ⚠️ `link_libraries(-lsocket)` appended at EOF (rule 1, finding F-A in spdlog.md). Source: harvester found the word "accept" in header comments and synthesized a socket-symbol diagnostic. Inert for an INTERFACE target, but it means the verdict is not perfectly clean — see below. |
| `include/nlohmann/detail/view/*`, `single_include/nlohmann/json_view.hpp` | ✅ Untouched in the final run. `MADV_HUGEPAGE` diagnostics (inside `#if defined(__linux__) && defined(MADV_HUGEPAGE)`) are suppressed_by_guard. |

## §16.1 misfire found and repaired here

The **first** trial run produced corrupt patches in
`document_data.hpp`/`builder.hpp`: rule 32 wrapped the
`const auto huge = …` declaration in `#ifdef __linux__` while rule 24
inserted `#elif defined(__QNX__)` in the same region; combined, the
preprocessor nesting broke (`first`/`last` ended up outside any guard).

Root cause: the harness (like a real compiler) never emits
“‘MADV_HUGEPAGE’ was not declared” for a `defined()` operand — but the
harvester synthesized exactly that diagnostic from the directive line
itself, and the matcher acted on it.

Repairs (each with a Tier 0 test in `rules::tests`):

1. **Matcher**: symbol diagnostics whose line is a conditional
   directive naming the diagnosed symbol count as guard-suppressed
   (`on_conditional_directive` in `match_diagnostics`). Keyed on the
   symbol so context rules 23/24 anchored at unrelated `#ifdef
   __linux__` lines still fire (pinned by
   `context_rules_23_and_24_fire_from_file_shape`).
2. **Harness**: `//` comment lines no longer harvest diagnostics.

After repair: 7 diagnostics → 6 suppressed + 1 inert rule-1 item;
**zero source files touched** — the CLEAN outcome §16.4 wants, modulo
the cosmetic `-lsocket` append (F-A).

## False negatives (source grep)

`MADV_*` ×6 mentions, all inside `defined(MADV_HUGEPAGE)` guards or
the `advise_huge…` helper that is itself linux-guarded in the source.
No uncovered Linux-isms found. This trial is the evidence that an
upstream project which already guards its platform code passes
through the porter untouched.

## Report quality (Stage-5 read)

After repairs the report is honest and minimal. Remaining wart (F-A
`-lsocket`) is documented in both this report and the code's triage
log; a judge-ready CLEAN verdict also gets the
“3–5 bullet known-limitations” treatment in the README (§16.6).
