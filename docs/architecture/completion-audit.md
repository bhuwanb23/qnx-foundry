# Completion Audit — Full Project vs Master Plan (Phases 0–17)

End-to-end audit of QNX Foundry against
[docs/plan/master_plan.md](../plan/master_plan.md), performed
after Phase 12 Part 1: every command smoked against its phase
spec, a fresh full-suite test run, docs-drift checks, and
remediation of everything fixable on the development host.
Phase 12 Part 2 (§12.6–§12.11), two code fixes, and the Phase 13
documentation set were completed in the same pass.

Host constraints (unchanged): Windows, **no C compiler, no `qcc`,
no QNX SDP 8.0, no real QEMU, no TTY** in the harness shell. Items
that fundamentally need those are NOT VERIFIED below and have a
one-pass procedure in
[docs/testing/sdp-verification-runbook.md](../testing/sdp-verification-runbook.md).
Nothing claims verification that did not happen.

## Phase-by-phase status

| Phase | Deliverable | Status | Evidence |
|---|---|---|---|
| 0 | Bootstrap & infrastructure | **Done** | Workspace, Apache-2.0, CI (`.github/workflows/ci.yml`), contributor templates. Per-phase audit trail starts at Phase 1 |
| 1 | Core infrastructure | **Done** | Config, qcc wrapper, QEMU manager, SSH/SCP, git, reports — `phase1-audit.md` |
| 2 | `foundry doctor` | **Done** | 39 checks/9 groups; mock-verified all three verdicts (Phase 12 Part 1); real-SDP run = runbook §0 |
| 3 | `foundry scaffold` | **Done except SDP-gated** | 4 templates + wizard TTY-gating pinned; `qcc` compile gate + interactive wizard = runbook §5 |
| 4 | `libqnxcompat` | **Done except SDP-gated** | Headers + C sources + tests in `libqnxcompat/`; never compiled here — runbook §4 |
| 5 | `foundry port` | **Done except SDP-gated** | 37-rule DB, matcher/patcher/convergence offline-verified; binary pipeline = runbook §1 |
| 6 | `foundry migrate` | **Done** | 59 patterns, bands, `--ci`/`--watch`/`--checklist` — all binary-tested offline |
| 7 | `foundry analyze` | **Done** | Buildfile + log verdicts binary-tested (§12.6) |
| 8 | `foundry qemu` | **Done except live boot** | Lifecycle logic + offline error paths tested; real boot = runbook §2 |
| 9 | `foundry trace` | **Done except live capture** | Offline paths + stub-traceprinter aggregation tested; live capture = runbook §3 |
| 10 | `foundry dashboard` | **Done except real-TTY items** | Non-TTY refusal/validation binary-tested; frame/q-keypress/min-size/panic-restore in-process + runbook §6 |
| 11 | Demo workloads | **Done except SDP-gated** | Sources + buildfile structurally verified; compile/run = runbook §4 |
| 12 | Integration testing | **Done** | Parts 1+2: harness, fixtures+checksums, doctor mocks, 37-rule coverage, analyze/qemu/trace/dashboard suites, scenarios A–C, registry+drift guard. Online legs gated (§12.7/§12.8) |
| 13 | Documentation | **Done** | Professional-docs pass (2026-12-17): spec-shaped README with generated command reference + hero GIF, new `ARCHITECTURE.md`, expanded `RULES.md` (37 before/after) and 7-step `CODELAB.md`, living-docs generator + drift guards. See closure section below |
| 14 | Demo video & assets | **Done** | Launch film + poster exist (`assets/video/`); hero GIF `assets/gif/demo.gif` rendered from real CLI output (`scripts/make-demo-gif.py`). Optional: re-record on a real terminal/SDP host later |
| 15 | Devpost submission | **Done (per author)** | Author confirmed the Devpost submission was completed (2026-12-17). Drafts remain in `docs/submission/` as the record; the submission itself lives outside the repo |
| 16 | Post-submission hardening | **Done except SDP/TTY-gated** | Offline halves complete (2026-12-17): 5-library porter trials + 8 misfire repairs, libqnxcompat runtime suite authored, dashboard lifecycle polish, §16.4 edge hardening, §16.5 baselines (`docs/PERFORMANCE.md`), §16.6 README/GIF pass. qcc/QEMU stages, runtime execution, TTY/perf measurements, real-macOS behaviour = runbook §§8–10. See closure section below |
| 17 | Stretch goals | **Future** | Library registry, batch porting, VS Code extension, community rules, standalone libqnxcompat distribution |

## What the completion pass changed

- **Phase 12 Part 2 (§12.6–§12.11)**: analyze binary tests (6),
  qemu offline+online-gated tests (4), trace offline/stub/gated
  tests (3+1 Unix), dashboard smoke (3), scenarios A–C (3),
  fixture checksum integrity (IT-FIXTURE-001) + fixture changelog,
  registry restructured to implemented Parts 1+2 with the drift
  guard extended. Closure appended to `phase12-audit.md`.
- **IT-PORT-010 guard suppression (code fix)**: diagnostics inside
  `__linux__`-only preprocessor branches are now suppressed by
  the matcher (`FixPlan.suppressed_by_guard`), accumulated by the
  pipeline into `PortState`, and surfaced in the JSON report
  (`suppressed_by_guard`) and Markdown report. Feature guards
  still patch. Regression tests at unit, in-process, binary
  (gated) and scenario level. The Part 1 audit's deviation #7 is
  thereby retired.
- **Watch flake root-caused and fixed**: the migrate watch test
  slept a fixed 200 ms before editing; under full-suite load the
  initial scan could lose that race (cycle 0 then saw the edited
  file). The test now synchronizes on the baseline event.
- **Hermeticity fix from the sweep**: `FOUNDRY_STATE_DIR` env
  override in `foundry_state_dir()` (precedent:
  `FOUNDRY_MOCK_ENV`) so qemu/trace state stays in test temp
  dirs — previously binary tests would have touched the real
  per-user state dir on Windows (where `dirs::data_dir` ignores
  `XDG_DATA_HOME`).
- **Docs (Phase 13)**: README rewritten against the real CLI
  (it previously described six working commands as stubs);
  `docs/RULES.md`; `docs/CODELAB.md`;
  `docs/testing/sdp-verification-runbook.md`; CHANGELOG brought
  current through Phase 13; `docs/README.md` state line corrected.
- **Harness**: doctor mock materializer factored into
  `tests/common` (shared with scenarios); `serial_test` and
  `sha2` dev-dependencies added (pure-Rust policy kept).

Validation at close: `cargo test --workspace` **737 passed,
0 failed, 1 ignored** in 51.6 s wall (offline suite well under
the DoD <5 min budget, port/qemu/trace online legs gated);
`cargo clippy --workspace --all-targets` clean; registry drift
guard + fixture checksum test green.

## Deviations found by the audit (consolidated)

1. **Dashboard `--json` is boilerplate**: the global flag exists
   on `foundry dashboard --help` but the TUI ignores it — on a
   pipe the command exits 1 with the TTY-required message (the
   honest behavior for a TUI). Known cosmetic limitation; not
   changed blind.
2. **Trace exit-code asymmetry is by design**: missing `.kev`
   → summary 2 / check 3; no traceprinter → summary 1 / check 3.
   Pinned by tests (`trace_missing_kev_exit_codes`,
   `trace_traceprinter_absent_exit_codes`).
3. **Analyze `--ci` for UNSAFE is 1, not the spec's 2** (2 =
   parser failure); fixture C trips BF-SEC-002, not BF-SEC-001.
   Pinned in IT-ANALYZE-BF-003.
4. **Analyze tests run SDP-less** (`QNX_TARGET` unset): with the
   harness's empty temp `QNX_TARGET`, BF-STR-003 warns on every
   binary and the CLEAN demo buildfile becomes WARNINGS. The
   spec verdicts are the CI condition; STR-003's SDP-present
   path is unit-covered. Documented in `tests/analyze.rs`.
5. **QEMU status word is `READY`** (spec said `running`);
   stale-state recovery reports `STOPPED` (spec said `DEAD` —
   no such enum variant). IT-QEMU-004 runs fully offline, better
   than the spec's online-only classification.
6. **Scenario B timestamps**: only the migrate report emits a
   timestamp; buildfile/port reports carry none. Asserted:
   well-formed JSON everywhere + RFC 3339 parse where present.
7. **Spec flag shapes drift** (recorded per-test): `qemu boot`
   takes a positional name (not `--name`); `trace capture` takes
   a positional instance (not `--instance`); no `--no-interactive`
   scaffold flag exists (TTY-gated wizard); doctor JSON is under
   global `--json` with `verdict/checks/timestamp/summary` keys.

## NOT VERIFIED master list (all gated → runbook)

| Item | Where it is gated | Runbook |
|---|---|---|
| Port binary pipeline IT-PORT-001..010 end-to-end | `tests/port.rs` (gcc+cmake+qcc+git) | §1 |
| QEMU boot/deploy/test lifecycle | `tests/qemu.rs` online legs (`FOUNDRY_QEMU_TEST=1`) | §2 |
| Trace capture→summary→check on a live guest | `tests/trace.rs` online leg | §3 |
| libqnxcompat compile + tests; demo workloads compile/run; `mkifs` image | — | §4 |
| Scaffold `qcc` compile gate; interactive wizard on a TTY | — | §5 |
| Dashboard TTY items (120×40 frame, `q` exit, min-size, panic restore) | in-process Phase 10 tests cover logic | §6 |
| `foundry doctor` against a real SDP install | mock seam covers logic offline | §0 |
| §16.1 porter trials stages 3–4 (qcc compile + QEMU smoke, 5 libraries) | offline stages 1–2 committed in `docs/validation/` | §8 |
| §16.2 libqnxcompat runtime suite execution on QNX 8.0 | authored + inspection-checked; all outcomes SKIP-not-run | §9 |
| §16.3 dashboard TTY behaviours + §16.5.5 TTF/p99 frame targets | in-process tests cover logic; `--perf` instrumentation in place | §10 |
| macOS real-hardware behaviour (HVF probe, qemu, port env) | HVF probe logic unit-tested via mock seam; CI macos job + codesigned release are YAML-only until first run/tag | §10 + workflows |

## Manual tasks remaining

- **README GIFs (Phase 14)**: DONE via rendered terminal GIF
  (`assets/gif/demo.gif`, reproducible with
  `python scripts/make-demo-gif.py`). Optional upgrade: re-record
  the same four segments in a real terminal on an SDP host (doctor
  READY, live port) and drop the file in at the same path.
- **Devpost status**: DONE per author (2026-12-17) — see Phase 15
  row. No repo action remains.
- **Social preview image**: upload `assets/social-preview.png`
  (1280×672) via GitHub repo Settings → Social preview (cannot be
  set from repo files).
- **First release tag**: push a `v*.*.*` tag to exercise
  `.github/workflows/release.yml` once (asset names match the
  README's Track A instructions; workflow itself is untested until
  that first tag).
- **SDP pass**: run the runbook once on a licensed host and flip
  the NOT VERIFIED rows per its §7 recording protocol.

## Phase 13 professional-docs closure (2026-12-17)

Delivered against `docs/plan/phase_13.md` at GitHub-trending
presentation standard, with every claim grounded in the built
binary or source (no spec fiction carried over):

- **README** (§13.1): hero with six badges and the exact elevator
  pitch, "Why QNX Foundry Exists", capability→problem feature
  matrix, three-path quick start with bash/text block separation
  (all outputs captured from real runs), collapsible *generated*
  command reference (9 commands + all nested subcommands, flags
  parsed from `--help`, curated exit-code contracts), Mermaid
  `graph LR` architecture, honest tech-stack rationale
  (token-aware patcher and git CLI explained as decided, not
  tree-sitter/libgit2), Track A/B build instructions, contributing
  and licence/acknowledgements.
- **`docs/ARCHITECTURE.md`** (§13.2): seven sections — overview
  Mermaid, per-module breakdown (incl. libqnxcompat timerfd
  bridge), three sequence-diagram data flows (port pipeline,
  dashboard pollers, QEMU lifecycle), cross-cutting concerns
  (generated config key table; logging reality: config/`-v`
  levels, `RUST_LOG` intentionally not consulted; per-module
  output-format reality table), ten design decisions adapted to
  the implemented system (fingerprint-set convergence with
  revert, not a numeric threshold), four extension points, and
  honest known limitations.
- **`docs/RULES.md`** (§13.3, renamed from `rules-database.md`):
  rule anatomy, patch-vs-shim strategy philosophy, execution
  order (pre-build, confidence ranking, cascade + guard
  suppression), per-category narratives with before/after diffs
  for all 37 rules quoted from the planted fixture, epoll deep
  dive, generated summary + coverage matrix (all TESTED).
- **`docs/CODELAB.md`** (§13.4, renamed from `codelab.md`):
  self-contained prerequisites, 7 steps with real syntax
  (positional QEMU instance names; real `--timeout` flag), SDP
  steps labeled with abridged expected output, real report
  artifact names (`report/port-report.*`, `pr-description.md`),
  and the four-mode troubleshooting appendix.
- **Living documentation** (§13.0.2): `scripts/generate-docs.py`
  (stdlib Python, `--check` mode) regenerates README reference,
  rules tables, and config keys into marker-delimited blocks;
  `docs_drift` tests in foundry-cli/foundry-port assert every
  subcommand/flag/rule is documented; CI gains a `living-docs`
  job. Deviation from §13.1.5 wording: the reference renders the
  *complete* parsed flag set per command (inside the collapsible
  section) rather than a curated subset — completeness is what
  the drift guard can actually enforce.
- **Supplementary** (§13.5): CONTRIBUTING.md de-staled (removed
  skeleton/libgit2/YAML claims; real tiers + regeneration step),
  `CODE_OF_CONDUCT.md` verified and linked, docs index refreshed,
  `libqnxcompat/README.md` verified already complete (quick
  start, API matrix, semantic differences), hero GIF + renderer
  script, release workflow, social-preview asset.
- Verification: full `cargo test --workspace` green (incl. both
  new drift guards), clippy `-D warnings` clean, generator
  idempotent + `--check` green, all relative doc links resolve,
  GIF probed at 27.8 s / 0.18 MB.

## Phase 16 hardening closure (2026-12-17)

Delivered against `docs/plan/phase_16.md` on a Windows host with
no SDP/`qcc`/QEMU/TTY, under the honesty rule that anything
needing those is authored precisely, gated loudly, and never
faked. Evidence index: `docs/validation/README.md`.

- **§16.0 triage**: `docs/validation/triage.md` — Tier A/B/C
  ordering + regression contract (every misfire fix with a Tier 0
  test; suite 739 → **779 passed**, 0 failed, 1 ignored).
- **§16.1 porter trials**: all 5 libraries through the offline
  harness (detection + matcher/patcher on harvested diagnostics,
  patch inspection per file, false-negative greps). Eight
  misfire repairs, each test-pinned; rule DB stable at 37 (no new
  rules — syslog/linux-errqueue candidates documented as needing
  SDP failure samples). Committed: `docs/validation/<lib>.md/.json`
  ×5. One documented deferred finding (F-A: rule 1 appends
  `-lsocket` inside platform-guarded CMake blocks — inert on QNX).
  Stages 3–4 → runbook §8.
- **§16.2 runtime suite**: `libqnxcompat/tests-runtime/` (6
  programs, 78 assertion sites, PASS/FAIL/SKIP protocol, Makefile
  `test-runtime` target). Inspection found no shim defects; three
  spec divergences encoded + documented. Execution → runbook §9.
- **§16.3 dashboard**: lifecycle freshness (Idle/Polling/Fresh/
  Stale/Dead — no false STALE), poller staggering, same-tick
  resize, modal hardening (inline validation, Esc/Enter-on-Cancel,
  Tab-to-buttons, resize-preserved values), precomputed render
  strings, `--perf` frame stats. TTY visuals → runbook §10.
- **§16.4 edge hardening**: `--build-system` override + `--local`,
  multi-system JSON reporting, Meson cross-file (pre-existing,
  verified), pregenerated-`configure` handling (test-pinned),
  `#ifndef __QNX__` exemption, clean-verdict messaging,
  libqnxcompat injection skip, clone backoff with
  transient/permanent split, corrupt-state → DEAD (QEMU store +
  dashboard jobs), SCP size verification + bounded retry (auth
  never retried), migrate binary heuristic + `--follow-links`
  (default off), macOS HVF doctor probe + CI macos job +
  ad-hoc-codesigned release matrix (YAML-only). Deviations: the
  header-only compile-check path (pre-existing) satisfies the
  spec's minimal-CMake intent; Meson *wrap* handling and
  multi-system *injection-to-all* remain limitations; macOS
  port env re-sourcing is covered by explicit `BuildEnvironment`
  application per spawn (verified in `build.rs`).
- **§16.5 performance**: `docs/PERFORMANCE.md` baselines via
  `scripts/bench_perf.py` — doctor 0.48 s (<5 s), migrate 50k
  0.22 s (<10 s), logs 50k 0.11 s (<2 s), all debug-profile with
  10–45× margins. Fixes shipped for scaling bounds (streaming
  slog2 parse, 10k burst cap, Engine B pre-filter); rayon
  assessed and **not** adopted — patching/scanning were already
  thread-parallel and no baseline showed need (the plan's
  measured-fix rule). Dashboard TTF/p99 → runbook §10.
- **§16.6 README/GIFs**: PARTIAL-doctor expected-output block
  (captured from the Mock B harness), known-limitations
  collapsible, libuv trial callout, copy-safety sweep clean,
  rule count verified at 37. Watch GIF captured live
  (`assets/gif/watch.gif`, 12.8 s, 0.04 MB,
  `scripts/make-watch-gif.py`); libuv/dashboard GIFs are
  shot-lists (`docs/validation/gif-shotlists.md`).
- Verification: `cargo test --workspace` **779 passed / 0 failed /
  1 ignored** (29 suites), clippy `--workspace --all-targets
  -D warnings` clean, generator `--check` green. Gated remainders
  are itemised in the NOT VERIFIED list above (runbook §§8–10).
