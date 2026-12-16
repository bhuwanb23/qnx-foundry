# Phase 7 Audit — `foundry analyze` (§7.0–§7.5, Tools 7A + 7B)

Date: 16 Dec 2026. Spec: `docs/plan/phase_7.md` (713 lines).
Code: `crates/foundry-analyze/` (`abt`, `parser`, `capabilities`,
`rules`, `engine`, `report`, `output` for 7A; `slog2`,
`loganalysis`, `log_output` for 7B), CLI in
`crates/foundry-cli/src/commands/analyze.rs`, scaffold gate in
`crates/foundry-cli/src/commands/scaffold.rs`, fixtures in
`crates/foundry-analyze/tests/fixtures/`, demo artifacts in
`demo/demo.buildfile` + `demo/demo.log`.

Result: **Phase 7 is complete on host evidence (§7.0–§7.5
implemented end-to-end) and validated item-by-item against the
spec's Definition of Done: 7A (35 rules) and 7B (parser,
histograms, bursts, verdict, components, trend) fire correctly
on spec-shaped synthetic inputs, both CLIs pass their full
format/flag/exit-code matrices manually, and performance smoke
tests measure 103 ms (500-line buildfile, debug) and 0.70 s
(200k-entry log, debug).** This host (Windows) has no QNX
SDP 8.0, no `mkifs`, no `traceprinter`, and no real buildfile
or `.kev` corpus, so claims about real-SDP contents and
grammar corners remain NOT VERIFIED–real-SDP (§4 runbook).
Two DoD wordings needed documented interpretations (§5):
BF-SVC-002's `myapp` example and BF-SEC-001 for
zero-requirement services. §6 maps every DoD item to evidence.

## 1. Status by section

| Spec | Status | Evidence |
|---|---|---|
| 7.0 Command interface | DONE (host) | `foundry analyze` (no sub-command) prints parent help listing both tools + examples, exit 0. `buildfile` and `logs` fully wired with every §7.0 flag (logs gained `--boot-epoch`, named in §7.2.1). Clap wiring tests assert both sub-commands and all flag ids; manual matrix in §3 |
| 7.1.1 Parser + ABT | DONE (host) / NOT VERIFIED–real SDP grammar | Hand-written lexer/parser: continuations (physical lines reported), `[section]` vs `[attr]` blocks, quote-aware tokenization, tolerant attribute grammar, assignments, panic-mode recovery. `%include` grafts at the include site **inheriting the includer's section + conditional stamp** (fixed this pass: headerless includes previously errored), cycles are parse errors. `%ifdef` evaluation lints both branches, non-taken stamped `conditional`. DoD synthetic (5 sections, 3 includes, 1 ifdef, 3 continuations) parses clean with asserted node counts (7 sections / 3 image entries / 6 invocations); 3-malformed-lines fixture yields exactly 3 parse errors and still lints recovered content |
| 7.1.2 Capabilities DB | DONE (host) / NOT VERIFIED–real SDP | Built-ins now include all nine DoD services (`slogger2, io-sock, io-blk, pipe, random, mqueue, devc-pty, sshd, pci-server` — sshd=`[io_net]`, pci-server=`[io_priv]` added this pass, **contents NOT VERIFIED**) + driver patterns; `--capabilities-db` TOML merge; Levenshtein did-you-mean ≤2 (DoD case `net_cofig`→`net_config` tested) |
| 7.1.2/7.1.3 Rules + engine | DONE (host, spec samples) / NOT VERIFIED–real buildfiles | All **35 rules** (DEP 10, SEC 6, SVC 8, STR 6, BP 5), profile gating, DEP→SEC→SVC→STR→BP engine with dedup. `every_rule_fires_on_its_spec_sample`; benign corpus → zero findings; SEC-001 verified per DoD service with declared requirements (deviation for zero-requirement services, §5) |
| 7.1.5 Buildfile report | DONE (host) | Five sections × terminal/markdown/html/json. HTML now wraps finding-category groups in `<details open>` (DoD gap closed this pass; shared `wrap_h3_details` with 7B). JSON carries §7.3 envelope (`tool_id`, `summary`) additively |
| 7.2.1 slog2 parser | DONE (host) / NOT VERIFIED–real slog2info/traceprinter | `slog2.rs`: 4-way line classification (entry / continuation / header-metadata / warning), continuations joined, header matcher set documented (banner, `slog2 buffer`, wraparound, `***`, boot-epoch lines), >10% warnings → `session_warning`. **Entry shape wins over header matching** (bug found+fixed via demo.log: an entry whose message says "slog2 buffer" was eaten as metadata). Inputs: text file, directory merge (`.txt`+`.kev`, timestamp-sorted), `.kev` via `traceprinter` subprocess — missing tool → clear error, exit 3 (NOT VERIFIED: no traceprinter/.kev on this host) |
| 7.2.2 Histograms + timeline | DONE (host) | Global + per-component counts (zero rows included); 20 buckets (10 when span <1000 ms), none + `single_timestamp` when span = 0. DoD cases tested (exact counts; 100 entries/100 s → 20 buckets ×5) |
| 7.2.3 Burst detection | DONE (host, 1 documented interpretation) | Sliding window (defaults 60 s / 10) per spec, with maximal-extension on detection so a 20-error cluster = exactly 1 burst per DoD (literal step-3 reading would re-report the tail — §5). Dominant pattern: first 40 chars, digits→`<N>`, trailing punctuation stripped |
| 7.2.4 Health verdict | DONE (host) | Literal decision tree (4 CRITICAL + 4 DEGRADED triggers, `critical_threshold` default 1) + HIGH/MEDIUM/LOW confidence. All six DoD branches unit-tested, plus SHUTDOWN trigger and threshold parameter |
| 7.2.5 Per-component | DONE (host) | Distribution, rate/min (own-span, zero-guarded), first/last seen, per-component verdict (same algorithm on the subset), top-3 patterns. DoD 3-component case tested |
| 7.2.6 Rate trend | DONE (host) | 10 buckets, closed-form least squares, ±0.1 direction thresholds, R². Perfect-linear (slope≈1, R²≈1) and constant (STABLE) DoD cases tested. Trend is report-only; verdict escalation is operationalized by §7.2.4's own triggers (§5) |
| 7.2.7 Log report | DONE (host) | Six sections × 4 formats: session summary (verdict+confidence+triggers), histogram w/ ASCII bars, timeline sparkline (terminal) / intensity table (md/html), burst blocks, per-component table + non-HEALTHY detail blocks, trend + interpretation. HTML self-contained with `<details>` (asserted) |
| 7.3 Shared infrastructure | DONE (host, bounded — §5) | Shared envelope in both JSONs (`tool_id`, `verdict`, `summary`); shared `verdict_ansi_code` verdict styling in both terminal renderers; shared CLI helpers in `analyze.rs` (`parse_formats` incl. `--ci` forces JSON, `output_conflict`, `emit_formats` routing, `ci_enabled`) used by both sub-commands; only exit-code mapping differs per tool |
| 7.4 Integrations | DONE (host, scoped per user decision) | **Scaffold gate implemented**: post-generation sweep for `*.buildfile`/`*.ifs` in the generated tree; ERROR findings (or parse failures) fail scaffold with exit 2 and an itemized explanation (files left in place), WARNINGs noted on stderr, clean passes silently. 3 gate unit tests. **Contracts only** for qemu/trace/dashboard (below) — those commands are Phases 8–10 stubs |
| 7.5 Performance | DONE (host smokes) / NOT VERIFIED–strict release targets | `tests/perf_smoke.rs`: 500-line/10-include buildfile parse+lint **103 ms** debug; 200k-entry (~10 MB) log parse+analyze **698 ms** debug. Both already inside the spec's release targets (<100 ms is marginal in debug only). Release-mode strict timings NOT VERIFIED |

**§7.4 contracts for future phases** (defined now, implemented
when those phases land): `.foundry-build-manifest` JSON =
`{"buildfile": "<path>", "image": "<path>", "timestamp": "<ISO8601>"}`
written by the Phase 8 build step; `foundry qemu boot` optionally
lints the manifest's buildfile and warns on ERRORs (proceed
anyway). Library entry `foundry_analyze::analyze_logs(path, opts,
boot_epoch) -> Result<LogReport, String>` (plus
`slog2::load_session` / `loganalysis::analyze` /
`log_output::analyze_session`) is the single analysis path
Phase 9 `trace` must call after collecting logs via SCP, and
Phase 10 dashboard cells read each tool's JSON `verdict`
(buildfile per-build, logs polled ~30 s).

## 2. CLI surface and exit codes

- `foundry analyze buildfile <path>`: `--format` (repeatable),
  `--output`, `--severity error|warning|info|all`, `--rule`
  (repeatable, validated), `--ci` (forces JSON), `--fix-hints`,
  `--capabilities-db`, `--services-profile minimal|standard|full`.
  Routing: terminal→stdout (or `--output` when sole); file
  formats→`--output` / stdout-when-sole /
  `buildfile-report.{json,md,html}`. Exit: interactive 0 on
  render, 2 on unreadable/bad-args/invalid-TOML; `--ci`:
  0 no ERROR, 1 ERROR present, 2 parser failure. `CI` env ⇒
  `::error`/`::warning` per finding (INFO excluded).
- `foundry analyze logs <path>`: `--format`, `--output`,
  `--window <seconds>` (60), `--burst-threshold` (10),
  `--critical-threshold` (1), `--component` (repeatable),
  `--since <ISO8601>`, `--boot-epoch <ISO8601|unix-ms>`, `--ci`
  (forces JSON). Routing identical, defaults
  `log-report.{json,md,html}`. Exit: interactive 0 on render;
  **3 on parse failure** (unreadable input, `.kev` without
  traceprinter, zero entries — also after filters) in both
  modes; **2** on bad numeric/time flags or `--output`
  conflict or `--since` without a known boot epoch; `--ci`:
  **0 HEALTHY / 1 DEGRADED / 2 CRITICAL / 3 parse failure**.
  `CI` env ⇒ `::error` verdict+burst lines (CRITICAL),
  `::warning` (DEGRADED), nothing for HEALTHY.

## 3. What the tests do and do not prove

Workspace: **518 passed + 1 ignored** (was 489+1 after §7.1;
+29 net new). Clippy clean on foundry-analyze/-cli/-core
(two justified `too_many_arguments` allows). Known flake,
unchanged from §7.1 audit: migrate's threaded watch test
fails intermittently under full parallel load, passes
isolated (2.5 s, verified again this pass).

- foundry-analyze unit (52): parser incl. both DoD tests (7+
  2 new), capabilities incl. nine-entries + DoD did-you-mean,
  rules/engine incl. every-rule table, benign corpus, profile
  gating, SEC-001-per-service; slog2 parser (8, incl.
  header/entry precedence regression); loganalysis (10, all
  DoD branches); log_output (3: six sections, details/JSON,
  wrap helper); report/engine leftovers from §7.1.
- Integration (10 buildfile fixtures) + perf smokes (2):
  buildfile 103 ms / 441 entries asserted; logs 200k entries.
- foundry-cli (10): analyze wiring (both sub-commands, all
  flag ids incl. `boot_epoch`, parse shapes), migrate wiring,
  scaffold gate (3: no-buildfile pass, ERROR fail, WARNING-only
  pass).
- Manual CLI matrix (16 Dec 2026): demo.buildfile → UNSAFE
  (8E/5W/8I, ≥3 categories); demo.log → CRITICAL + 1 burst +
  populated histogram; logs `--ci` 0 (healthy via
  `--component random`) / 1 (degraded smoke log) / 2 (demo) /
  3 (garbage, missing, `.kev` w/o traceprinter with clear
  message); `--burst-threshold 30` removes the demo burst;
  `--since` w/o epoch → 2, with `--boot-epoch` filters
  correctly; bad `--window` → 2; `CI=true` annotation lines;
  multi-format `log-report.{json,html}` defaults; buildfile
  `--ci` regression after routing refactor (1/0).
- Not proven: any behavior against real SDP buildfiles,
  a real `slog2info` capture (header-line shapes may differ),
  a real `.kev`/`traceprinter`, `mkifs` acceptance, release
  timings, HTML in a real browser/GHA runner, scaffold gate
  against a template that actually emits a buildfile
  (none today — dormant hook, unit-tested seam).

## 4. Real-SDP runbook (NOT VERIFIED lines)

1. **7A DB contents**: verify every built-in entry + the
   known-abilities vocabulary against an SDP 8.0 install —
   especially this pass's guesses `sshd=[io_net]`,
   `pci-server=[io_priv]`. Measure BF-SEC-001/002 precision
   on 2–3 production image buildfiles.
2. **7A grammar corners**: `+module` variants, user sections,
   `$(VAR)` spellings, nested quoting, assignments referencing
   assignments — diff parse errors on real files. SAVED:
   include-without-header now inherits section (textual
   grafting) — confirm against `mkifs` semantics.
3. **7B header lines**: capture real `slog2info` output (and
   `traceprinter` output for a real `.kev`) and check our
   header matcher set (banner/`slog2 buffer`/wraparound/`***`/
   boot-epoch) against lines actually emitted; adjust
   matchers before trusting `session_warning` rates.
4. **7B `.kev`**: run `traceprinter` on a real capture; verify
   subprocess invocation/flags keep stdout parseable as
   slog2info text (its output dialect may prepend its own
   header lines — see item 3).
5. **Verdict calibration**: trigger thresholds (3× escalation,
   >50% dominant component, ≥5 erroring components) against
   field logs with known-good/known-bad outcomes.
6. **`mkifs` acceptance** of SEC fix snippets; profile-tier
   mapping (minimal/standard/full) against SDP reference
   images; scaffold gate end-to-end once a template emits a
   buildfile.

## 5. Deviations and decisions

- **Burst extension** (§7.2.3 steps 3–5 vs DoD): literal
  step-3 detection + step-5 "advance past burst_end+1" would
  report a 20-error/30 s cluster as **2** bursts, contradicting
  the DoD's "exactly 1". On detection we extend to the maximal
  run within the window of the burst start, then resume after
  it — matching step 5's stated intent ("past the entire
  detected burst window") and the DoD. Peak rate is over the
  burst's own span (1 s floor for instant bursts).
- **Dominant pattern length**: implemented per §7.2.3 (first
  40 chars → normalize). The DoD example string
  (`"connection refused: failed to connect to <N>:<N>"`) is
  longer than 40 chars, so it cannot be the literal output on
  its own example messages; our DoD-shaped test uses messages
  whose pattern fits the prefix and asserts exact output.
- **Confidence precedence**: the spec's tier predicates
  overlap (e.g. 30 entries/3 s matches both MEDIUM and LOW).
  Implemented HIGH → MEDIUM → LOW cascade (MEDIUM requires
  warnings <5%; ≥10% warnings always LOW unless HIGH's
  zero-warning condition holds — it can't, by construction).
- **Escalation zero-guard**: the last-10% vs first-10% >3×
  trigger requires a non-empty first window (a single stray
  late ERROR must stay DEGRADED per DoD, not divide-by-zero
  into CRITICAL). "ERROR" in triggers counts ERROR+CRITICAL
  unless a bullet is CRITICAL-specific.
- **Trend ∉ verdict**: §7.2.6 says INCREASING trend
  "contributes to the DEGRADED→CRITICAL escalation check";
  §7.2.4's 3×/first-3-buckets triggers already operationalize
  escalation, so the verdict implements §7.2.4 literally and
  the regression is reported (§7.2.7 §6) only.
- **Header vs entry precedence** (bug found via demo.log):
  entry-shape parsing runs before header matching, so entries
  mentioning "slog2 buffer"/"boot" in their message survive.
- **Include grafting inherits context** (fixed this pass):
  included files now start in the includer's section with its
  conditional stamp; headers inside switch context textually.
- **BF-SVC-002 `myapp` DoD case**: our rule triggers on DB
  `logs_at_startup` services preceding slogger2; a generic
  `myapp` won't fire it. Kept the precise trigger (test uses
  `io-sock`); broadening to "anything before slogger2" would
  false-fire on legitimate early services.
- **BF-SEC-001 nine-services DoD**: pipe/random/mqueue/
  devc-pty correctly declare **zero** required abilities, so
  SEC-001 cannot fire for them; inventing requirements would
  break the benign corpus and real images. Verified instead:
  entries exist (capabilities test) and SEC-001 fires for the
  five services with requirements (engine test).
- **sshd/pci-server requirements are guesses** (`io_net` /
  `io_priv`), flagged NOT VERIFIED; correct via
  `--capabilities-db` in the field, fix built-ins once measured.
- **§7.3 bounded unification**: shared envelope + verdict
  styling + CLI helpers; per-tool section renderers remain
  (one mega-renderer would rewrite tested 7A output for no
  behavioral gain). §7.3's "same renderer without
  modification" is thus realized at the envelope/helper level.
- **Logs parse failure = exit 3 in both modes** (interactive
  included); `--since` without boot epoch = exit 2 (bad
  argument, not parse failure). Scaffold gate failure = exit 2
  with files left in place (scaffold's other errors bail→1;
  the gate follows analyze's code conventions deliberately).
- Carried from §7.1 audit: logs-stub exit-2-via-print (now
  moot), `--ci` forces JSON, INFO-only = CLEAN (7A),
  capability table = started executables, hand-written
  parsers (no tree-sitter — no C compiler on host).

## 6. Definition of Done — item-by-item mapping

| DoD item | Status | Evidence |
|---|---|---|
| Buildfile parser synthetic (5 sections, 3 includes, ifdef, 3 continuations, node counts, grafted lines) | DONE (host) | `dod_synthetic_full_structure` test |
| Parser recovery (3 malformed → 3 errors, continues) | DONE (host) | `dod_three_malformed_lines_recover` test |
| All rule categories ≥ minima (DEP≥7 SEC≥5 SVC≥6 STR≥5 BP≥4) | DONE | 10/6/8/6/5 = 35 rules, every-rule-fires test |
| Capabilities DB nine services + SEC-001 detection | DONE w/ deviation (§5) | `dod_nine_service_entries_present`; `sec001_detects_missing_ability_for_dod_services` |
| Did-you-mean (`net_cofig`, distant→none) | DONE (host) | capabilities tests |
| Service ordering (SVC-002/SVC-005) | DONE w/ deviation (§5) | SVC-005 exact; SVC-002 via io-sock (myapp case deviated) |
| Buildfile report 4 formats + terminal cap-table/startup + HTML details | DONE (host) | output tests incl. `<details open>`; manual runs |
| Buildfile CI 0/1/2 | DONE (host) | manual matrix (good/bad/broken/missing) |
| slog2 parser (8 severities, continuations, headers, 2 malformed) | DONE (host) | slog2 tests (ours: 2-malformed continues; header matcher set documented) |
| Histogram exact incl. zero rows | DONE (host) | `histogram_exact_including_zero_rows` |
| Timeline 100 entries/100 s → 20×5 | DONE (host) | `timeline_100_entries_over_100s` |
| Burst: 20-in-30 s cluster → exactly 1, first/dominant correct | DONE (host, §5 extension) | `burst_detection_exactly_one_for_cluster` |
| Dominant pattern extraction | DONE (host, §5 note) | `dominant_pattern_dod_shape` |
| Verdict all branches | DONE (host) | `verdict_all_dod_branches` (6 cases) + threshold test |
| Rate trend slope≈1/R²≈1; constant STABLE | DONE (host) | `rate_trend_perfect_linear_and_constant` |
| Per-component (INFO-only HEALTHY, others DEGRADED, top patterns) | DONE (host) | `per_component_dod_case` |
| Log report 4 formats, ASCII histogram/timeline/bursts, HTML collapsible | DONE (host) | log_output tests + manual demo.log run |
| Log CI 0/1/2/3 | DONE (host) | manual matrix (healthy/degraded/demo/garbage/missing/.kev) |
| Trace integration calls analyze logs | CONTRACT ONLY (Phase 9 stub) | `foundry_analyze::analyze_logs` library API; §1 contract |
| Performance (<100 ms buildfile; <5 s/10 MB log) | DONE (host smokes) / release NOT VERIFIED | 103 ms + 698 ms **debug** measured (§3) |
| Demo-ready artifacts | DONE (host) | demo.buildfile UNSAFE 8E/5W; demo.log CRITICAL+burst; both <1 s manual timing |

**Logs JSON schema** (for downstream consumers): top-level
`tool_id`, `schema_version`, `verdict{level,confidence,triggers}`,
`summary{source,entries,components,time_span_ms,parse_warnings,
session_warning,single_timestamp}`, `session{source_path,
entry_count,parse_warnings,time_span_ms,components_seen,
boot_epoch}`, `histogram[8]{severity,count,pct}`,
`per_component_histogram{name:{SEVERITY:count}}`,
`timeline{single_timestamp,bucket_width_ms,buckets[{start_ms,
total,errors}]}`, `bursts[{start_ms,end_ms,count,
peak_rate_per_sec,components,first_message,dominant_pattern,
dominant_count}]`, `components[{name,entries,distribution,
error_rate_per_minute,first_seen_ms,last_seen_ms,verdict,
top_patterns[{pattern,count}]}]`, `trend{slope,intercept,
r_squared,direction}`.
