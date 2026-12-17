# Phase 10 Audit — `foundry dashboard` Live TUI (§10.0–§10.13)

Implements [docs/plan/phase_10.md](../plan/phase_10.md) in full: the
ratatui/crossterm dashboard (2×2 panel grid + action bar,
single-writer async render loop over five channels, four
background pollers, freshness indicators), all four panels, the
keyboard action map with suspend-resume subprocess launching,
action modals, themes, and the §10.13 module integrations —
including the §10.6/§10.7 producer side in `foundry port`
(job/build state files), which did not exist before this phase.

Host constraints for this audit (same as Phases 5–9): Windows, no
C compiler, no QNX SDP 8.0, no `qcc`, no real QEMU, and **no TTY** —
so everything visual/interactive is verified headlessly through
`TestBackend` frame/buffer assertions and state-transition unit
tests, and is marked NOT VERIFIED where a real terminal is
required. Honesty policy unchanged: nothing here claims QNX or
real-terminal verification that did not happen.

## What was built

| File | Contents |
|---|---|
| `crates/foundry-dashboard/src/lib.rs` | `DashboardOptions`, activity log (`--log` JSONL), the live render loop (§10.2): five channels, dirty-flag coalescing + refresh floor, poller triggers, outcome execution (suspend-resume, background launch, abort), TTY guard |
| `…/terminal.rs` | `TerminalGuard` (raw mode + alternate screen, Drop restore), panic hook, blocking key-reader thread (EventStream equivalent) |
| `…/theme.rs` | §10.10 `Theme` slots; dark/light/mono; `NO_COLOR` → mono |
| `…/layout.rs` | Pure `layout()` (§10.1): 50/50 grid, 3-row action bar, <80×24 too-small rect |
| `…/freshness.rs` | §10.3 FRESH/STALE/DEAD/PENDING, ago text, DEAD pulse, PENDING spinner |
| `…/state.rs` | `AppState` (single-writer owner), panel titles, full-frame `draw`, text width/truncation helpers, action-bar rendering with §10.8 row-2 strings |
| `…/health.rs` | Panel 1 (§10.4): doctor subprocess poller (30 s), verdict/groups/failures rendering, height condensation |
| `…/qemu_panel.rs` | Panel 2 (§10.5): direct state reads (2 s), PID liveness + dead-READY→STOPPED with state-file update, TCP SSH probe (10 s), table/condensed/selection rendering |
| `…/port_panel.rs` | Panel 3 (§10.6): jobs watcher (1 s), gauges with spec color bands, RUNNING/COMPLETE/FAILED layouts, condensation |
| `…/build_panel.rs` | Panel 4 (§10.7): builds watcher (2 s), latest/top-errors/history/trend, trace-verdict line (§10.13) |
| `…/actions.rs` | §10.8 key map, `KeyOutcome` execution types, Boot/Port/Scaffold/Help modals with validation (§10.9), render-latency and mono tests |
| `crates/foundry-port/src/jobstate.rs` | §10.6/§10.7 **producers**: job-state writer (atomic, per stage/iteration) + build-result writer (IN_PROGRESS → PASS/FAIL), best-effort |
| `crates/foundry-port/src/pipeline.rs` | Producer hooks: stage-change emits, per-iteration emits, post-rebuild recounts, build begin/finish around initial build + rebuilds (incl. revert-rebuild) |
| `crates/foundry-cli/src/commands/dashboard.rs` | `DashboardArgs` (§10.0 flags, refresh-ms/theme validation → exit 2), config defaults into the Boot modal |

New dependencies (user decision): `ratatui` 0.29 + `crossterm`
0.28 (`event-stream`) from crates.io — the only new unfetched
crates. Everything else (§10.2 channels, §10.3 dot styling,
Ctrl+C, activity log) is hand-rolled on the existing tokio
workspace pin; see Deviations.

## §10.0–§10.13 coverage

- **§10.0 CLI** — `foundry dashboard` with `--refresh-ms`
  (default 500, validated 100–5000 → exit 2), `--instance`,
  `--port-job`, `--no-doctor`, `--theme dark|light|mono`, `--log`,
  plus hidden `--test-panic`. Manual check: `--refresh-ms 50`
  exits 2 with the spec message. `NO_COLOR` forces mono.
- **§10.1 Layout** — pure `compute_layout`: at 120×40, panels are
  (0,0,60,18), (60,0,60,18), (0,18,60,19), (60,18,60,19), action
  bar rows 37–39 (DoD coordinates, unit-tested). Below 80×24 a
  single centered message: "Terminal too small. Resize to at
  least 80×24 to use the dashboard." Rounded borders; focused
  panel gets the theme focused border + bold title. Panels
  condense with "… and N more" instead of clipping.
- **§10.2 Async loop** — `AppState` owned only by the render
  loop (no mutex); five mpsc(10) channels (crossterm events +
  health/qemu/port/build) selected in one loop; dirty-flag
  coalescing with the refresh-ms floor; keypresses render
  immediately once the floor passes; 100 ms tick keeps
  freshness text/pulse/clock alive (burst test:
  `render_due_coalesces_bursts_but_keys_are_immediate`). Four
  poller tasks cancelled via a `tokio::sync::watch` shutdown
  flag. Crossterm events arrive via a blocking reader thread →
  tokio channel (see Deviations).
- **§10.3 Freshness** — FRESH ≤2× interval, STALE ≤5×, DEAD
  beyond, PENDING before first data; title shows the colored
  dot + "Ns ago"/"Nm ago"/"just now"; DEAD pulse alternates on
  the 500 ms cycle. DoD boundaries tested with injected
  timestamps (30 s interval: 60 s FRESH, 65 s STALE, 150 s
  STALE, 180 s DEAD).
- **§10.4 Panel 1 (Health)** — subprocess poller runs
  `foundry doctor --json` every 30 s (immediate on `d`/`r`);
  nonzero exit with JSON on stdout still parses (doctor exits
  1/2 for PARTIAL/NOT_READY by design); empty/bad output →
  `POLLER_ERROR` with detail, panel shows "Doctor check
  failed: … / Press d to retry." Renders the verdict line,
  per-group pass/total + █░ bar + icon, and the failures
  section with overflow note; ≤12-row panels condense to a
  one-line group summary + ≤2 failure lines. `--no-doctor`
  shows last-known data plus a disabled note. Tests: mock
  8-check doctor JSON frame, height-10 condensation.
- **§10.5 Panel 2 (QEMU)** — direct `InstanceStore` reads every
  2 s; liveness via core `SystemBackend::is_running`; dead
  READY/STARTING PID → display STOPPED **and the state file is
  updated** (save of the corrected record, `qemu_dead_pid_*`
  log events); TCP SSH probe every 10 s cached as
  `ssh_verified` (yellow port when unverified); uptime from
  `boot_time_utc` (Ready only). Renders the full table
  (name truncation, arch, emoji+code status, port or `—`,
  humanized uptime, KVM ✅/❌/`—`), status row colors,
  reversed-video selection, compressed rows under 6 inner
  rows, and the empty state. Tests: `collect` over a temp
  store with alive/dead/stopped/error instances (dead PID →
  STOPPED + queued state update), all-status frame.
- **§10.6 Panel 3 (Port)** — watcher polls `jobs/*.json` every
  1 s (atomic-write temp files skipped); most-recent active
  job wins, `--port-job` pins. Computed progress/iteration/
  stage percentages; three Gauges with the spec color bands
  (errors >50% green / 20–50 yellow / <20 red; iterations
  <50 green / 50–80 yellow / >80 red; stage steady). RUNNING /
  COMPLETE ("100% all clear", smoke, report path) / FAILED
  ("stalled", remaining, convergence-vs-last-error reason,
  log path) layouts; <8-row single-line condensation;
  `Build: "<last_error_summary>"` bottom line. **Producer**
  (`jobstate.rs`): full §10.6 schema written atomically at
  creation, every stage change, after every iteration
  (counts, cumulative distinct files patched, `R<n>: <name>`
  rules, error summary, last-5-lines build tail), post-rebuild
  recounts, and a final COMPLETE/FAILED emission with the
  smoke verdict. All failures warn-only — a producer failure
  can never fail a port run.
- **§10.7 Panel 4 (Build)** — watcher polls `builds/*.json`
  every 2 s, latest 10 kept; header with verdict/duration/
  counts (IN_PROGRESS shows spinner + "(last: N err)"), top-3
  errors with `·`, history ≤5 rows, trend from the last three
  same-project builds (strictly decreasing → `📉 error count
  decreasing`, increasing → `📈 …`, mixed → none), plus the
  §10.13 trace-verdict line. **Producer**: provisional
  IN_PROGRESS file at build start, overwritten with the final
  PASS/FAIL record (error/warning counts + top-3 summaries
  from the same diagnostic parser the loop uses) for the
  initial build and every rebuild. Tests: trend cases
  [68,61,47] / reverse / mixed, full frame, and an end-to-end
  fixture run asserting both files' contents.
- **§10.8 Action bar + keys** — three rows: primary actions;
  per-focus context hints with the DoD strings verbatim
  (QEMU: `[Enter] Shell into instance  [s] Stop instance
  [l] View logs`; Port: `[Enter] View full report  [a] Abort
  job`); status row (version, selected/focused instance,
  clock, `Focused: …`). Global keys q/Q/Ctrl+C, `?`, Tab /
  Shift+Tab, `1`–`4`, `r`; actions `d`, `b`, `p`, `s`, `x`,
  `S`, `A`; panel keys (arrows with wrap — tested, Enter,
  `s`/`l` on QEMU, `a` on Port). Suspend-resume helper:
  flush → restore terminal → foreground child → resume →
  full redraw. **Headless guard**: without a TTY the command
  exits 1 immediately with "requires an interactive terminal"
  (pinned by `run_dashboard_requires_tty`; verified manually —
  previously this path hung in the console reader).
- **§10.9 Modals** — centered 60% width, rounded border +
  title, `[Enter] Confirm  [Esc] Cancel`, inline red
  validation. Boot: name rule with the exact message "Name
  must be alphanumeric, hyphens, underscores only.", arch
  cycle (Tab/Shift+Tab or ←/→ on the dropdown; ↑/↓ always
  moves fields), image prefilled from `qemu.image`, memory
  ≥256; confirm suspends + `qemu boot … --detach`. Port:
  URL/instance/max-iterations; confirm launches background
  (no suspend). Scaffold: template cycle, name, directory;
  confirm suspends with a press-Enter gate. Help: scrollable
  bindings (↑/↓), Esc/`?` closes. All field editing and
  validation paths are unit-tested as state transitions.
- **§10.10 Themes** — all specified slots on one `Theme`
  struct; dark (cyan focused border, green/yellow/red
  verdicts), light (white bg, black text, RGB verdicts),
  mono (all Reset + bold/dim/reversed only — buffer-inspected
  in `mono_theme_frame_uses_no_colors`). `NO_COLOR` (any
  value) forces mono over `--theme`.
- **§10.11 Terminal** — alternate screen + raw mode via
  `TerminalGuard` with Drop restore; panic hook restores then
  re-raises; `--test-panic` hidden flag; Unix SIGTERM
  graceful; Resize events redraw (ratatui re-queries size).
  Headless `--test-panic` exits 1 via the TTY guard before
  the guard is entered (see NOT VERIFIED for the interactive
  restore path).
- **§10.12 Performance** — ratatui's differential rendering
  does the cell diffing; the loop does no I/O on the render
  path. `render_latency_p99_under_5ms_at_120x40`: 1,000 draws
  of a fully populated dashboard at 120×40, p99 < 5 ms —
  passes in this debug build (~1.7 s for 1,000 draws incl.
  harness overhead).
- **§10.13 Integrations** — Panel 2 reads state files directly
  (no subprocess); Panel 1 uses the doctor subprocess; Panels
  3/4 consume producer files; the trace verdict is parsed
  from `trace-verdict.json` into a dashboard-local struct
  (file contract, not core types) and shown in Panel 4; `A`
  runs `foundry analyze buildfile` suspended with an output
  gate (the result is read in the suspended terminal — see
  Deviations). Migrate is not integrated (spec-optional).

## DoD mapping (summary)

| DoD item | Status |
|---|---|
| 120×40 panel rects; <80×24 warning | VERIFIED (layout unit tests) |
| Burst of updates → single frame; refresh floor | VERIFIED (`render_due` tests) |
| `--test-panic` restores terminal | NOT VERIFIED visually (no TTY here); hook + Drop ordering code-reviewed, headless invocation exits cleanly via TTY guard |
| Health mock frame (NOT_READY, failures, bars) | VERIFIED (TestBackend frame test) |
| Height-10 health condensation | VERIFIED (frame test) |
| QEMU 4-status frame; dead PID → STOPPED ≤2 cycles + state file updated | VERIFIED (`collect` temp-store test) |
| Selection wrap (Tab focus, ↓↓↓) | VERIFIED (wrap unit test) |
| Port RUNNING 52/40/58 bars; color bands 70/40/15; COMPLETE/FAILED frames | VERIFIED (frame + band unit tests) |
| Build trends decreasing/increasing/mixed | VERIFIED (unit tests) |
| Producer schema round-trip (job + build, via fixture pipeline run) | VERIFIED (`dashboard_producers_write_job_and_build_files`) |
| Quit/focus-cycle colors/`r` freshness | VERIFIED (key-transition tests; colors via theme/frame tests) |
| Boot modal validation + suspend launch argv | VERIFIED argv/validation by unit test; suspend *execution* NOT VERIFIED (needs TTY) |
| Port modal background launch detected ≤2 s | Launch code unit-tested (argv shape); live detection NOT VERIFIED (needs TTY + a real port run) |
| SSH suspend/resume | NOT VERIFIED (needs TTY); argv construction unit-tested |
| Themes dark/light/mono + NO_COLOR | VERIFIED (buffer style inspection) |
| Freshness 65 s STALE / 180 s DEAD; PENDING spinner | VERIFIED (injected-timestamp tests) |
| Action-bar row-2 strings | VERIFIED (exact-string tests) |
| Render p99 < 5 ms @120×40, 1,000 draws | VERIFIED (latency test) |
| Headless smoke: piped stdin fails gracefully, no hang | VERIFIED (manual + `run_dashboard_requires_tty`) |
| Demo-ready visual segment | NOT VERIFIED (no TTY/SDP on this host) |

## Deviations from the spec text

1. **Doctor invocation**: spec says `foundry doctor --format
   json --no-color`; our doctor exposes the global `--json`
   flag (no `--format`). The poller runs `doctor --json` and
   parses stdout even on nonzero exit (doctor exits 1/2 for
   PARTIAL/NOT_READY with valid JSON). Verified manually:
   `doctor --json` exits 2 on this host with parseable JSON.
2. **Crossterm `EventStream` → blocking reader thread**: the
   channel contract is identical, but no `futures` dependency
   was added. Key releases/repeats are filtered to Press in
   the loop.
3. **Hand-rolled equivalents** (per the Phase 10 dependency
   decision): `tokio-util` cancellation → `tokio::sync::watch`;
   `owo-colors` → ratatui `Span` styles; `ctrlc` → crossterm
   Ctrl+C key event in raw mode. Windows CTRL_CLOSE_EVENT is
   not caught (Drop/panic-hook restore covers normal exits);
   Unix SIGTERM is handled.
4. **§10.13 "never import other modules' Rust code" vs §10.5**:
   Panel 2 uses core `InstanceStore`/`SystemBackend` per
   §10.5's own direct-read mandate (crate dependency already
   existed). The trace verdict, by contrast, is parsed from
   the JSON file into a dashboard-local mirror struct.
5. **Action bar has no border box** (spec draws the surrounding
   frame): a bordered 3-row bar would halve usable rows; rows
   render borderless with the focused-panel border + status
   row carrying focus indication. Row contents are verbatim.
6. **mpsc(10) sends block instead of drop-oldest**: pollers
   `send().await` rather than discarding stale frames; with
   1–30 s poll cadence vs. a 100–5000 ms render floor the
   buffer never fills in practice.
7. **Producer `files_compiled` is 0**: the build stage does
   not count compiled files; the schema field exists and is
   written honestly as 0 rather than invented.
8. **ABORTED is never emitted by the producer**: the pipeline
   has no abort signal path; `a` in Panel 3 kills the tracked
   child only when the dashboard launched the job (externally
   launched jobs have no tracked PID in the schema).
9. **`A` key**: runs `analyze buildfile` suspended with a
   press-Enter gate; the result is read in the suspended
   terminal instead of a post-resume overlay.
10. **Panel 2 `l`** opens `<instances>/<name>.log` (the
    conventional serial-log location); **Panel 4 Enter** opens
    the build-result JSON (no separate build-log file is
    tracked by the schema).
11. **Emoji/width approximation**: `str_width` treats wide
    emoji/CJK ranges as 2 cells (variation selectors 0);
    exact grapheme widths would need a unicode-width dep.
12. **Activity log** is hand-rolled JSONL (no
    `tracing-appender`); verified manually via `--log`.

## Validation performed

- Workspace tests green: core 307 passed / 1 ignored,
  dashboard 46, port 153 (incl. 6 new producer tests + the
  end-to-end producer fixture test), cli 33 unit tests,
  analyze/migrate green except the known pre-existing flake
  `watch_reports_resolved_finding_after_edit` (Phase 6/9:
  fails only under full parallel load; passes isolated in
  ~2.4 s — re-verified this phase).
- `cargo clippy --workspace --all-targets`: clean (two
  documented allows: panel-render argument counts, detached
  background children).
- Manual headless matrix: piped-stdin dashboard exits 1
  instantly with the TTY message (after fixing an initial
  hang in the console reader — see §10.8); `--test-panic`
  headless exits 1 via the same guard; `--log` writes its
  JSONL start line even on the guarded exit; `--refresh-ms
  50` exits 2; `doctor --json` contract re-verified.
- No commits were made (per standing instruction).

## NOT VERIFIED (needs a real terminal / SDP host)

- Visual polish and the demo-ready segment; focused-border
  appearance, pulse/spinner *appearance* (logic is tested).
- Interactive suspend/resume flows end-to-end: Boot modal →
  live `qemu boot`, SSH shell (`Enter`/`S`), `less` viewers,
  Scaffold gate, `A`-key analyze — argv construction is
  unit-tested, execution needs a TTY.
- `--test-panic` terminal restore on a real console.
- Port modal background launch detected by Panel 3 within
  2 s against a live port run.
- Windows Terminal-specific behavior; CTRL_CLOSE_EVENT.
- Live QEMU instances in Panel 2 (state-file format tested
  against temp stores; PID liveness uses the core backend
  proven since Phase 8).
