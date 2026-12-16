# Phase 6 Audit — `foundry migrate` Scanner Core (§6.1–§6.5)

Date: 16 Dec 2026. Spec: `docs/plan/phase_6.md`.
Code: `crates/foundry-migrate/` (`types`, `discovery`, `regions`,
`engine_a`, `engine_b`, `patterns`, `dedup`, `scan`, `output`),
CLI in `crates/foundry-cli/src/commands/migrate.rs`.

Result: **§6.1–§6.5 are implemented end-to-end and host-verified
against a synthetic QNX 7.x fixture tree plus per-pattern spec
samples. No real QNX 7.x codebase has been scanned anywhere yet.**
This host (Windows) has no QNX SDP 8.0 and no real 7.x tree to scan
against, so every precision/recall claim on real code is
NOT VERIFIED–real-codebase below, with the runbook to verify it.
§6.6 confidence modifiers, §6.7/§6.10 full renderers, §6.8 CI mode,
and §6.9 watch mode are **deferred to a follow-up plan** (recorded
in §1 and §4), per the scope decision for this pass. A pattern
"counts" only after firing correctly on real 7.x code (crate
policy) — §6.3's 59 patterns are encoded and sample-tested, none
is yet proven against a real codebase. §6 maps every spec
definition-of-done item honestly.

## 1. Status by section

| Spec | Status | Evidence |
|---|---|---|
| 6.0 Command interface | DONE (host, subset) | `foundry migrate <path>` with `--format terminal\|json` (repeatable), `--output`, `--severity breaking\|warning\|info\|all`, `--category` ×10 (§6.0 names, validated). Default format: terminal (JSON under the global `--json`). Manual CLI checks 16 Dec: fixture terminal scan, JSON to stdout/file, dual format, `--severity breaking` (18 vs 19), `--category logging` (8), bad category/format exit 2, unreadable root exit 3. **Deferred from §6.0:** `--ci`, `--fix-hints`, `--include-comments`, `--watch`, `--checklist`, markdown/HTML formats |
| 6.1 Discovery & classification | DONE (host) / NOT VERIFIED–real tree | `discovery.rs`: `ignore`-crate walk (`.gitignore`/`.ignore`/`.foundryignore`), canonical-path dedup (symlink-loop safe), binary skip (NUL in first 512 B), 5-way classification (Source/Header/BuildSystem/QnxBuildfile/Script; `.buildfile`/`.ifs` or `[image]`/`[virtual]` sniff; `.json` only when QNX keys sniffed in first 512 B), quoted-include graph with suffix resolution, reverse includer counts, discovery stats. 6 tests incl. temp-tree gitignore/.foundryignore/binary/classification and transitive includer count |
| 6.2 Engine A | DONE (host) | `regions.rs` single-pass comment/string/char state machine (escapes, `//` continuations incl. `??/` trigraph); `engine_a.rs`: per-FileClass compiled RegexSets, per-line hit index + per-pattern extraction, scope filtering via region map, context-confirmation (incl. NET-007 file-wide `io-pkt` radius), comment matches suppressed by default (internal `include_comments` option wired through `ScanOptions`; CLI flag deferred with §6.0). 6+6 tests |
| 6.2 Engine B | DONE (host, deviation) / NOT VERIFIED–real tree-sitter parity | `AstEngine` trait + `PureRustAstEngine`: tokenizer over the region map (comments/directives excluded, strings as StrLit tokens), call/include/identifier/macro queries with the §6.2 node-kind labels, declaration filter, preprocessor guard map (`__QNX__`/`__linux__`/version/`#if 0`) recorded per line. 11 tests over every query shape. **Deviation:** tree-sitter deferred — this host has no C compiler (see §5) |
| 6.3 Ten categories | DONE (host, spec samples) / NOT VERIFIED–real codebase | `patterns.rs`: all **59 patterns** transcribed (NET 7, INT 5, QNET 6, UTIL 6, LIBC 5, PROC 6, LOG 8, AUD 3, DRV 6, MISC 7) with exact severities/engines/scopes and spec impact/replacement text. `every_pattern_fires_on_its_spec_sample` asserts all 59 fire on §6.3-derived samples and a benign corpus (incl. `procnto-smp-instr`, `slogger2`, `libc.so.6` look-alikes) fires nothing |
| 6.4 Pattern record | DONE (host) | `types.rs` `Pattern`: id (`MIGRATE-<CAT>-NNN`, const-table IDs), engine A/B/AB, scope, file categories, optional `context_confirmation(id, radius)`, `ast_node_kinds` via `AstQuery`, severity, base confidence, description/impact/replacement, before/after examples, `deprecated_since`. Count/DoD-minimum and ID-uniqueness/format tests |
| 6.5 Dedup & ranking | DONE (host) | `dedup.rs`: (1) root-relative `/`-normalized locations; (2) intra-location preference Engine B > severity > lowest pattern number, losers → `co_located_patterns`; (3) header-cascade annotation from the §6.1 graph (transitive Source-class includers; 0 for non-headers); (4) cross-category retained, same-category absorbed unless distinct node kinds on the line. 7 tests incl. the 10-patterns-one-line DoD case and header-included-by-5 cascade |
| 6.6 Confidence scoring | **DEFERRED** (recorded only) | Base confidences from §6.6's by-method table are stamped on findings. Runtime modifiers are **not** applied: `guard_context` is recorded (incl. `#if 0` → `IfZero`) but no upgrade/downgrade/suppression happens yet. Consequences stated plainly in §6: findings under `#ifndef __QNX__` and inside `#if 0` are still reported at base confidence this phase |
| 6.7 Report structure | **DEFERRED** (basic terminal renderer instead) | `output.rs::render_terminal`: counts header, per-category breakdown, severity sections with matched/impact/replacement, cascade note, co-located list. No executive-summary/effort-band/checklist sections yet |
| 6.8 CI mode | **DEFERRED** | JSON is emitted (schema finalized here as a precursor, §2) but there is no `--ci` mode, no GitHub Actions annotations, and exit codes are the §2 interim set — findings do not gate |
| 6.9 Watch mode | **DEFERRED** | No `--watch`; `scan()` is one-shot |
| 6.10 Renderers | PARTIAL (terminal + JSON basic) | Terminal (plain text; colored/emoji §6.7 polish deferred) and JSON. Markdown/HTML deferred |
| 6.11 Performance | DONE (architecture) / NOT VERIFIED–targets | Parallel per-file scan via `std::thread::scope` with indexed deterministic merge (no Rayon dep, §5.16 precedent); per-class RegexSets compiled once per scan. The 100k-lines-<5 s targets are NOT VERIFIED — no large tree timed yet (see runbook) |

## 2. CLI surface and exit codes (this phase)

- `foundry migrate <path>` scans the tree and prints the terminal
  report (default), JSON (`--format json` or global `--json`), or
  both (`--format terminal --format json`: terminal → stdout,
  JSON → `--output` file or `./migration-report.json` with a
  stderr note).
- `--severity breaking|warning|info|all` (default `all`) and
  repeatable `--category <§6.0 name>` filter the **rendered**
  findings; counts in both renderers reflect the filtered set.
  Category filtering also prunes patterns before scanning.
- Exit codes: **0** = scan ran (findings do not affect it yet),
  **2** = bad arguments (unknown `--format`/`--severity`/
  `--category`), **3** = unreadable scan root or report-write
  failure. Findings-based 0/1/2 gating and `CI=true` annotations
  are §6.8 deferred work.
- JSON shape (precursor to the §6.8 schema): `scan_metadata`
  (root, duration, estimated ms, per-class file counts, line
  count), `summary` (breaking/warning/info/total + per-category
  counts), `findings[]` (id, category code, severity
  `BREAKING|WARNING|INFO`, confidence, engine, file, line, col,
  matched_text, description, impact, replacement, node_kind,
  guard_context, co_located_patterns, header_cascade_count).

## 3. What the tests do and do not prove

The pattern suite proves every one of the 59 encoded patterns
fires on its §6.3-derived sample line and that a hand-built benign
corpus produces zero findings; the fixture integration test
(`tests/qnx7_sample.rs`) proves the full pipeline over a synthetic
7.x tree: io-pkt buildfile detection incl. NET-007's file-wide
context confirmation, `InterruptAttach`/`pci_attach`/`slogf`
calls, QNET-003 `/net/` string-literal scope, LIBC-005 dlopen
co-located with the LIBC-001 regex hit, header cascade count 2
(`include/sys/slog.h` quoted-included by two sources),
`#ifdef __QNX__` guard recording on INT-005, and comment-mention
suppression (no INT-001 from a comment).

It does **not** prove precision or recall on any real codebase:
no real 7.x tree, no SDP include roots (angle-bracket includes
resolve only against discovered in-tree headers), and no
tree-sitter to cross-check Engine B's node kinds against. Known
honest gaps to close on a real tree:

- **Guard semantics**: modifiers (§6.6) are unimplemented, so
  `#if 0` and `#ifndef __QNX__` findings are reported, not
  suppressed/downgraded. The spec's "no false BREAKING under
  `#ifndef __QNX__`" DoD item is therefore **not met yet** — see
  the runbook.
- **Include resolution**: quoted includes only, resolved by
  unique root-relative suffix. Angle includes with in-tree targets
  (`<sys/slog.h>` where the tree carries `sys/slog.h`) are
  detected as patterns (LOG-001 etc.) but do not join the cascade
  graph. Ambiguous suffixes resolve to no edge (conservative).
- **Engine B approximations**: declaration-vs-call uses the token
  heuristic (preceding non-keyword identifier ⇒ declaration);
  INT-002 is gated on file-level `InterruptAttach` presence plus
  `initializer_pair` labelling rather than true designated-
  initializer parsing; INT-003/INT-004 co-location gates are
  file-level; `type_specifier` queries are approximated by
  identifier tokens. Function-like macros split across lines and
  token-pasting (`##`) are not modelled.
- **Region machine simplifications**: C++ raw strings
  (`R"(...)"`) are not recognised (contents scanned as code);
  digit separators (`1'000'000`) can misread as char literals;
  trigraph handling is limited to the `??/` line continuation.
- **AB-engine confidence**: NET-005's Engine A hits are capped at
  MEDIUM (the B half carries the HIGH base); a documented interim
  rule until §6.6 lands.

## 4. Real-codebase runbook (NOT VERIFIED lines)

Everything below needs a real QNX 7.x tree (and ideally an SDP 8.0
install for cross-checking replacements). Until it runs, the
corresponding spec claims are NOT VERIFIED–real-codebase:

1. **Representative-tree scan (DoD "tested against representative
   patterns")**: clone or copy a real 7.x product tree;
   `foundry migrate <tree>`; hand-audit a sample of findings per
   category for precision, and grep the tree for known 7.x idioms
   (`io-pkt`, `InterruptAttach(`, `slogf(`, `pci_attach(`,
   `/net/`) to measure recall. Record false-positive idioms
   (e.g. local shim headers named like removed ones) as pattern
   refinements.
2. **Guard behaviour**: plant (or find) the same pattern inside
   `#ifdef __QNX__`, `#ifndef __QNX__`, and `#if 0` blocks. Today
   all three report at base confidence with the guard recorded in
   JSON (`guard_context`). Implementing §6.6 must flip this:
   upgrade under `#ifdef __QNX__`, downgrade under
   `#ifndef __QNX__`, suppress under `#if 0` — then re-run this
   audit's §6 items.
3. **Cascade on real includes**: verify header counts against
   `grep -r '#include "legacy.h"'`. Decide whether angle-bracket
   in-tree includes should join the graph (needs a policy for
   SDP-rooted paths) before §6.7's "included by N source files"
   wording ships in all formats.
4. **Performance (DoD targets)**: generate or copy trees at
   100k/500k/1M lines; time `foundry migrate` on an 8+-core host.
   Targets: <5 s / <10 s / <20 s. The current std-thread parallel
   scan has no published numbers.
5. **Demo (`./demo/qnx7-app`)**: the spec's demo tree does not
   exist in this repo; the §7 fixture (`tests/fixtures/qnx7-sample`)
   is the stand-in for now (19 findings: 18 BREAKING + 1 WARNING
   across 6 categories). Build the demo tree from the fixture
   shape when the demo script is scheduled.

## 5. Deviations and decisions

- **Engine B deviation (recorded):** §6.2 specifies tree-sitter
  AST queries. This host has no C compiler to build tree-sitter's
  C runtime, so Engine B ships as a pure-Rust tokenizer/query
  engine behind the `AstEngine` trait (same precedent as the
  Phase 5 patcher deviation). Patterns, dedup, and CLI only see
  the trait + `Finding`, so a tree-sitter engine can replace
  `PureRustAstEngine` later on an SDP/Linux host without touching
  them. Node-kind labels follow §6.2's vocabulary; parity with
  real tree-sitter node kinds is NOT VERIFIED.
- **Patterns stay Rust data (§6.4):** the 59 records are compiled
  in, not a community data file. The gate equivalent is the
  per-pattern spec-sample test table; `deprecated_since` is in
  the record but all current patterns are undeprecated.
- **Comment-confidence interim rule:** Engine A comment-region
  matches (only possible with the internal `include_comments`
  option; CLI flag deferred) are downgraded Breaking→Warning and
  set to VERY_LOW instead of the §6.6 table's suppression
  semantics — kept visible-but-demoted for library use until
  §6.6 defines the final treatment.
- **NET-007 context radius:** the spec's `io-pkt` context
  confirmation is implemented as a file-wide check (radius
  sentinel), since io-pkt startup and ifconfig live in different
  buildfile stanzas with no meaningful line radius.
- **AUD-003 approximation:** the legacy-flag context regex
  (`dev|card|rate|channels=`) within ±5 lines is a documented
  stand-in for the spec's configuration-block check.
- **Parallelism without Rayon:** per-file work runs on scoped
  std threads and merges by sorted path, so output order is
  deterministic (same decision as §5.16).
- **Exit-code interim set:** 0/2/3 as in §2. The §6.8
  findings-gated 0/1/2 semantics (clean→0, warnings-only→1,
  breaking→2) are deliberately not half-implemented.
- **Severity/confidence strings:** JSON uses the uppercase
  §6.8-style tokens (`BREAKING`, `MEDIUM_HIGH`, `IFDEF_QNX`) so
  the deferred schema finalization is a widening, not a rename.

## 6. Definition-of-done checklist (honest mapping)

Each spec DoD item, mapped to host evidence or an explicit
NOT VERIFIED / DEFERRED. "DONE (host)" means proven against spec
samples and the synthetic fixture on this machine — it does not
mean proven against a real 7.x codebase.

**Pattern coverage**

- ✅ All ten categories implemented; NET/INT/LOG/DRV ≥ 5 patterns,
  others ≥ 3; total ≥ 45 — **DONE (host)**: 59 patterns
  (7/5/6/6/5/6/8/3/6/7), count test asserts the minimums.

**Dual engine operational**

- ✅ Both engines functional; file category routes files to the
  right engine(s) — **DONE (host)**: per-class RegexSets, Engine B
  restricted to Source/Header.
- ⚠️ "Engine B successfully parses valid C files and returns
  tree-sitter AST query results with correct node kind labels" —
  **DEVIATION**: no tree-sitter this phase (§5); our node-kind
  labels and locations are fixture-proven, tree-sitter parity
  NOT VERIFIED.

**Confidence scoring**

- ❌ Guard-upgrade synthetic case (`#ifdef __QNX__` upgraded,
  unguarded at base) — **DEFERRED to §6.6**: guard is recorded,
  modifier not applied.
- ❌ `#if 0` suppression — **DEFERRED to §6.6**: `IfZero` is
  recorded; the finding still appears.

**Deduplication correct**

- ✅ 10 patterns at one line → 1 retained + 9 in
  `co_located_patterns` — **DONE (host)**: dedup test reproduces
  the spec case exactly.

**Header cascade annotation**

- ✅ Header included by exactly 5 sources annotated with the
  count — **DONE (host)**: dedup test (real `discover()` fixture,
  count 5) + integration fixture (count 2). The "in all output
  formats" wording is PARTIAL: terminal and JSON carry it;
  markdown/HTML deferred with §6.10.

**All four output formats**

- ⚠️ Terminal + JSON — **DONE (host)** (JSON parses; no ANSI
  codes — plain `serde_json` output). Markdown/HTML —
  **DEFERRED** (§6.10). "Correctly colored" terminal polish is
  part of the deferred §6.7 renderer work.

**CI mode**

- ❌ Exit codes 0/1/2 by findings + unreadable-root 3 —
  **PARTIAL**: unreadable root → 3 DONE (host, manual check);
  findings-gated 0/1/2 DEFERRED to §6.8.
- ❌ GitHub Actions `::error`/`::warning` annotations under
  `CI=true` — **DEFERRED** (§6.8).

**Migration checklist**

- ❌ 47 `InterruptAttach(` findings → exactly one checklist item
  — **DEFERRED** (§6.7 checklist section; no checklist exists
  yet).

**Severity and category filters**

- ✅ `--severity breaking` shows only BREAKING — **DONE (host)**:
  manual check 18/19 with WARNING hidden; unit-tested renderer.
- ✅ `--category logging` shows only logging — **DONE (host)**:
  manual check (8 LOG findings).
- ✅ Combined filters — **DONE (host)**: both filters compose in
  `visible()`; `--severity warning --category logging` on a
  warnings-only tree is the same code path (no WARNING LOG
  patterns exist in the DB, so the spec's example yields 0 —
  correct by construction, worth a fixture when §6.6 lands).

**Watch mode**

- ❌ Re-scan within 1 s, delta report, session progress —
  **DEFERRED** (§6.9).

**Performance target**

- ❌ 100k lines < 5 s on 8+ cores — **NOT VERIFIED**: no large
  tree timed (§4 runbook item 4).

**Effort score and band**

- ❌ `(BREAKING × 5) + (WARNING × 2)` with CLEAN…MAJOR bands —
  **DEFERRED** (§6.7 executive summary; no score computed yet).

**Tested against representative patterns**

- ✅ io-pkt startup in buildfile, `InterruptAttach()` in driver,
  `<sys/slog.h>` + `slogf()`, `pci_attach()`, `/net/remotenode/`
  string — **DONE (host)**: all five detected at spec severity in
  `tests/fixtures/qnx7-sample` (NET-001 BREAKING, INT-001
  BREAKING, LOG-001/LOG-002 BREAKING, DRV-001 BREAKING,
  QNET-003 BREAKING).
- ❌ "No false BREAKING findings for code inside
  `#ifndef __QNX__` guards" — **NOT MET this phase**: guard is
  recorded but §6.6 suppression/downgrade is deferred (§3, §4).

**Demo-ready**

- ❌ `foundry migrate ./demo/qnx7-app` < 3 s demo segment —
  **NOT VERIFIED**: no demo tree in-repo yet; the fixture
  stand-in produces 18 BREAKING + 1 WARNING across 6 categories
  and scans in well under 1 s on this host (§4 runbook item 5).

**Bottom line:** §6.1–§6.5 are code-complete on host evidence
(59 patterns, dual engines, 4-step dedup, CLI with terminal/JSON).
The unchecked items are exactly the deferred §6.6–§6.11 follow-up
plus the §4 real-codebase runbook; until that runs on a real 7.x
tree, the spec's DoD list reads "implemented, NOT
VERIFIED–real-codebase" for precision/recall claims.
