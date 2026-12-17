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
| 13 | Documentation | **Done** | README rewritten (9 real commands), rules-database doc, codelab, runbook, this audit. README GIFs = manual task below |
| 14 | Demo video & assets | **Partial** | Launch film + poster exist (`assets/video/`); 3 README GIFs not captured — manual task below |
| 15 | Devpost submission | **Recorded as-is** | Drafts in `docs/submission/`; the plan's Dec 15 2026 deadline has passed. Submission state is not verifiable from the repo and no claim is made |
| 16 | Post-submission hardening | **Deferred** | Porter trials on 5+ real libraries, macOS host, performance tuning — post-judging scope, needs SDP host/time |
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
  `docs/rules-database.md`; `docs/codelab.md`;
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

## Manual tasks remaining

- **README GIFs (Phase 14)**: capture three short terminal clips
  (doctor output, migrate scan, scaffold) with ffmpeg's desktop
  grab, e.g.
  `ffmpeg -f gdigrab -framerate 12 -i title="Windows PowerShell" -t 8 doctor.gif`
  in a sized PowerShell window; trim to the interesting seconds.
  Not done here: this environment has no interactive desktop to
  record from.
- **Devpost status**: confirm/repair the actual submission state
  outside the repo (drafts in `docs/submission/`).
- **SDP pass**: run the runbook once on a licensed host and flip
  the NOT VERIFIED rows per its §7 recording protocol.
