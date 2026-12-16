# Phase 7 Audit — `foundry analyze buildfile` Linter (§7.0–§7.1, Tool 7A)

Date: 16 Dec 2026. Spec: `docs/plan/phase_7.md` (§7.0 at line 22,
§7.1 at line 91, §7.2 at line 321, §7.3 at line 589).
Code: `crates/foundry-analyze/` (`abt`, `parser`, `capabilities`,
`rules`, `engine`, `report`, `output`), CLI in
`crates/foundry-cli/src/commands/analyze.rs`, fixtures in
`crates/foundry-analyze/tests/fixtures/`.

Result: **§7.0 (command interface) and §7.1 (Tool 7A buildfile
linter) are complete on host evidence and verified against
hand-built fixtures, per-rule spec samples (all 35 rules), a
benign modern-image corpus, and manual CLI checks across every
format/flag/exit code. §7.2 (log analyzer) is declared and wired
to an explicit not-implemented stub; §7.3 (shared-infra
unification) is not started.** This host (Windows) has no QNX
SDP 8.0, no `mkifs`, and no real buildfile corpus, so every
claim about real-buildfile grammar corners, capabilities-DB
contents, and `mkifs` acceptance is NOT VERIFIED–real-SDP
below, with the runbook to verify it (§4). A rule "counts" only
after firing correctly on a real SDP 8.0 buildfile (crate
policy) — §7.1.2's 35 rules are encoded and sample-tested, none
is yet proven against a real image build. §6 maps the
spec/plan definition-of-done honestly.

## 1. Status by section

| Spec | Status | Evidence |
|---|---|---|
| 7.0 Command interface | DONE (host) | `foundry analyze` with no sub-command prints parent help (both tools + examples, exit 0, manually verified). `buildfile` sub-command complete (below). `logs` parses its full §7.0 flag set but dispatches to an explicit "built in Phase 7.2" error, exit 2 (§5). Clap wiring tests assert both sub-commands and every flag id |
| 7.1.1 Parser + ABT | DONE (host) / NOT VERIFIED–real SDP grammar | `parser.rs` hand-written lexer/parser: `\`-continuations joined to logical lines with physical lines always reported; section headers vs inline attribute blocks distinguished; quote-aware tokenization; tolerant attribute grammar (`key=value`, `+setuid`, `abilities=a,b`, `+abilities=a b`); `NAME=VALUE` assignments; panic-mode recovery (skip to next blank/section/directive, parsing continues — proven by the broken fixture recovering to lint later lines). `%include` grafting relative to the including file (then CWD), nodes keep true source file/line/depth, cycles are parse errors. `%define`/`%ifdef`/`%ifndef`/`%else`/`%endif` evaluated in order with **both branches always parsed**; non-taken-branch nodes stamped `conditional = true`. 7 parser tests + fixture tests |
| 7.1.2 Capabilities DB | DONE (host) / NOT VERIFIED–real SDP | `capabilities.rs`: built-in entries (io-sock, slogger2, io-blk, io-pkt legacy, pipe/random/mqueue/devc-pty, `devn-*`/`devnp-*`/`deva-*`/`devc-*` patterns) with required/recommended abilities and `logs_at_startup` flags; ~47-name known-abilities vocabulary. `--capabilities-db <toml>` merges `[[services]]` entries over built-ins (invalid TOML → exit 2). §7.1.4 did-you-mean: two-row DP Levenshtein, case-insensitive, suggests iff distance ≤ 2. **DB contents are NOT VERIFIED against a real SDP 8.0 install** (§4) |
| 7.1.2/7.1.3 Rule database + engine | DONE (host, spec samples) / NOT VERIFIED–real buildfiles | `rules.rs`: all **35 rules** (DEP 10, SEC 6, SVC 8, STR 6, BP 5) at spec severities via a dedicated `LintSeverity` (error/warning/info), services-profile gating (minimal drops SVC-003/004 and downgrades SVC-001 to WARNING). `engine.rs` runs DEP→SEC→SVC→STR→BP and dedups by (rule, file, physical line, node kind, matched text). `every_rule_fires_on_its_spec_sample` asserts all 35 fire on §7.1.2-derived samples; a benign modern-image corpus produces **zero** findings at the standard profile |
| 7.1.5 Report | DONE (host) | `report.rs` + `output.rs`: the five §7.1.5 sections in terminal/markdown/html/json — summary (verdict INVALID > UNSAFE > WARNINGS > CLEAN), parse errors, findings by category with ±3 context windows and optional fix before/after, capability summary table (✅/🔴/⚪), numbered startup order with SVC-002/SVC-005/STR-006 positions flagged. HTML is a self-contained pulldown-cmark wrap (tables enabled, zero external refs — asserted). JSON carries every §7.1.3 finding field plus verdict/counts/capabilities/startup order |
| 7.2 Log analyzer (Tool 7B) | STUB (by design) | `analyze logs <path> --window/--burst-threshold/--critical-threshold/--component/--since/--ci` parses per §7.0 and exits 2 with the explicit Phase 7.2 message (manually verified). Implementation is the next pass |
| 7.3 Shared infra unification | NOT STARTED | migrate/port/analyze still carry parallel output machinery (intentionally — §7.3 is its own pass; see §6 runbook) |

Implementation notes worth recording:

- **Merged executable nodes.** Real buildfiles declare
  abilities/perms on the `[image]` FileEntry line while
  `+script` merely starts the binary. SEC/BP-001 therefore
  evaluate a merged view (`ExecNode` in `rules.rs`): a FileEntry
  and a same-basename script invocation combine into one node,
  so `[abilities=…]` on the image line satisfies the started
  service. The capability table (§7.1.5 §4) covers **started**
  (+script) executables, per spec wording.
- **SEC mutual exclusion.** SEC-001 (per missing ability) and
  SEC-002 (known service, zero declarations) never double-fire
  on one node, and SEC-003 is gated to executables with **no**
  DB entry — otherwise one missing declaration produced up to
  three findings for one root cause.
- **`waitfor` is not a program.** BP-001/SEC skip `waitfor`
  pseudo-invocations; STR-006 treats a following `waitfor` as
  the synchronization point.

## 2. CLI surface and exit codes

- `foundry analyze buildfile <path>` lints one buildfile (any
  extension). `--format terminal|markdown|html|json`
  (repeatable; default terminal, JSON under global `--json`).
  Routing mirrors migrate: terminal → stdout (or `--output`
  when sole format); file formats → `--output` when given,
  else stdout when sole format, else `buildfile-report.{json,md,html}`
  in cwd with a stderr note. `--output` with multiple file
  formats is a bad-argument error (exit 2).
- `--severity error|warning|info|all` (default `all`) and
  repeatable `--rule <BF-id>` (validated against the 35 ids)
  filter the **finding set** before reporting; parse errors
  are always shown, and counts/verdict (hence `--ci` gating)
  reflect the filtered set. `--fix-hints` adds the
  before/after from each finding's `fix_snippet`.
- `--capabilities-db <path>` merges a TOML override over the
  built-in DB (invalid TOML or unreadable file → exit 2 with a
  clear message). `--services-profile minimal|standard|full`
  (default standard; invalid → exit 2). Global `--arch` feeds
  BF-STR-004; `QNX_TARGET` env feeds BF-STR-003 (inert when
  unset).
- Exit codes: **0** interactively on a rendered report;
  **2** on unreadable buildfile, unknown
  `--format`/`--severity`/`--rule`/`--services-profile`,
  invalid capabilities DB, or `--output` with multiple file
  formats. **With `--ci`** (§7.0): output is **forced to
  JSON** regardless of `--format`; 0 = no ERROR findings,
  1 = ERROR findings present, 2 = parser failure (any parse
  error, or unreadable file). Manually verified matrix on the
  fixtures: bad → 1, good → 0, broken → 2, missing → 2.
- GitHub annotations: whenever the `CI` environment variable
  is set and non-empty, `::error` lines (ERROR findings and
  parse errors) and `::warning` lines (WARNING findings) go
  to stderr in `file=…,line=…` form (manually verified).
  INFO findings are not annotated.
- `foundry analyze logs <path> …` exits 2 with "not
  implemented yet; it is built in Phase 7.2".

## 3. What the tests do and do not prove

Workspace totals after this pass: **489 passed, 1 ignored**
(Phase 6 ended at 451+1; +38 net new, all in
foundry-analyze/foundry-cli). Clippy is clean on
`foundry-analyze`, `foundry-cli`, `foundry-core` (one
justified `#[allow(clippy::too_many_arguments)]` on the
finding constructor).

- foundry-analyze unit tests (27): parser grammar/recovery/
  includes/conditionals (7), ABT basics (2), capabilities DB +
  TOML merge + Levenshtein (5), verdict precedence + capability
  rows + ordering flags (3), every-rule-fires table (35 rules,
  incl. STR-003/004/005 environment-driven samples) + benign
  corpus + profile gating + SEC-001 fix snippet (5), renderer
  shapes for all four formats incl. ANSI gating and HTML
  self-containment (4).
- foundry-analyze integration tests (10, `tests/buildfile_lint.rs`):
  the four fixture families end-to-end — bad (UNSAFE + 12 named
  rules), good (CLEAN, zero findings, capability rows OK/⚪ as
  designed), broken (INVALID, ≥2 parse errors, still lints
  recovered content), includes (3-file chain with true source
  files; cyclic pair is a parse error, not a hang; 7-deep chain
  trips BF-STR-005), conditional (non-taken branch stamped and
  rendered with the qualifier), startup-order highlighting,
  `--rule` filtering semantics, minimal-profile downgrade.
- foundry-cli tests (7): analyze exposes buildfile+logs with
  all §7.0 flag ids; no-subcommand parses to the parent-help
  path; the Phase 7 stub test retargeted to `analyze logs` /
  Phase 7.2.
- Manual CLI checks (16 Dec 2026, via `cargo run`): parent
  help (exit 0); bad fixture terminal report (all five
  sections eyeballed); good fixture CLEAN; includes fixture
  chain line; `--ci` exit matrix 0/1/2/2 including
  `--format terminal` being overridden to JSON;
  `--format json --output` file contents; markdown+html
  multi-format default filenames; `--rule BF-SEC-001`;
  `--severity error`; `--services-profile minimal` (SVC-001
  WARNING 🟡); `--capabilities-db` sample TOML removing
  SEC-001 (io-sock override) and invalid TOML → exit 2;
  unknown `--rule`/`--format`/`--services-profile` → exit 2;
  `CI=true` annotations; `analyze logs` → §7.2 message, exit 2.
- **Known flake:** `foundry-migrate`'s threaded watch test
  (`watch_reports_resolved_finding_after_edit`) failed once
  under full-workspace parallel load and passes reliably in
  isolation (2.5 s). Unrelated to this pass (foundry-migrate
  untouched); recorded here so the next full-suite run isn't
  misread as a regression.
- What tests do **not** prove: that any rule fires (or stays
  silent) correctly on a real SDP 8.0 buildfile; DB contents
  against a real install; `mkifs` accepting our fix snippets;
  HTML rendering in a real browser/GHA runner; parser behavior
  on grammar corners SDP buildfiles actually use (§4).

## 4. Real-SDP runbook (NOT VERIFIED lines)

Every line below is **NOT VERIFIED** until run against a host
with QNX SDP 8.0 installed. Runbook for the verification pass:

1. **Capabilities DB contents.** Compare `CapabilitiesDb::builtin()`
   against the SDP 8.0 install: io-sock's required abilities
   (`net_config`/`net_control`/`io_net`), slogger2's
   `slog2_write`, io-blk's `diskaccess`, driver-pattern
   requirements, and the ~47-name known-abilities vocabulary
   (BF-SEC-005 false-positives hinge on this list being
   complete). Fix via `--capabilities-db` TOML in the field;
   fix built-ins in code once measured.
2. **BF-STR-003 (`${QNX_TARGET}` resolution).** Confirm
   `QNX_TARGET` points at the target sysroot the way the rule
   assumes (prefix-strip + existence check), and that SDP 8.0
   images actually spell host paths this way.
3. **BF-STR-002 host paths.** Real buildfiles mix absolute SDP
   paths, `${VAR}` expansions beyond QNX_TARGET, and relative
   paths; confirm the skip/relative-resolution rules don't
   false-fire on a production image buildfile.
4. **Heuristic rules.** BF-SVC-006 (mqueue-user name patterns),
   BF-STR-006 (dependent-service heuristic), BF-SEC-006
   (`io_priv` legitimacy substrings), BF-BP-005 (unused `.so`)
   are documented heuristics — measure precision on 2–3 real
   buildfiles and tune.
5. **Parser grammar corners.** `+module` sections, user-defined
   sections, quoted attribute values, `$(VAR)` vs `${VAR}`
   spellings inside entries, assignments referencing earlier
   assignments, `[+script]` variants SDP actually emits.
   Feed the linter real `.buildfile` files and diff parse
   errors.
6. **mkifs acceptance.** Apply SEC-001/SEC-002 fix snippets to
   a real image and run `mkifs`; confirm the `[+abilities=…]`
   blocks parse and take effect.
7. **Profile mapping.** The minimal/standard/full gating
   (SVC-001 severity, SVC-003/004 presence) is our mapping of
   the spec's profile language — confirm against SDP 8.0
   reference images (`mkifs` defaults) at each tier.

## 5. Deviations and decisions

- **`logs` stub exits 2, not via `bail!`.** The plan asked for
  "exit 2 via the existing `stub()` wording pattern". `stub()`
  bails (anyhow error → process exit 1), so the logs dispatch
  prints the same wording to stderr and returns `Ok(2)`
  instead. The shared `stub()` helper remains for
  qemu/trace/dashboard; its test now covers `analyze logs` /
  Phase 7.2.
- **`--ci` forces JSON even when `--format` is given.**
  Formats are still validated first (unknown `--format` is
  exit 2 even under `--ci`), then replaced by `[Json]`.
- **INFO-only reports verdict CLEAN.** §7.1.5's ladder
  (INVALID > UNSAFE > WARNINGS > CLEAN) has no INFO tier;
  advisories are listed but don't taint the verdict.
- **Capability table covers started executables only**
  (§7.1.5 §4: "every +script executable"). Image entries that
  are never started are still SEC-checked but get no row;
  `ksh` correctly shows ⚪ (not in the DB) on the good fixture.
- **Hand-written parser, p
...[truncated 1107 chars]