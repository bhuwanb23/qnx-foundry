# Phase 9 Audit: `foundry trace` (§9.0–§9.9)

Scope implemented: `docs/plan/phase_9.md` §9.0–§9.9 — `trace capture` (tracelogger over
SSH/SCP from QEMU instances or an explicit `--host`), `trace summary` (traceprinter-fed
statistics, optional `--log-file` combined slog2 report per §9.8), and `trace check`
(anomaly checks TC-001..TC-006 with verdict aggregation, JSON output, CI exit codes,
GitHub annotations, and the §9.8 verdict cache written for the Phase 10 dashboard).
§9.9 polish (50MB advisory, traceprinter throughput progress proxy) is included.
Remaining deviations: `capture --also-collect-logs` (spec: Phase 17 stretch),
`--detach` (undefined in §9.0), `.kev` magic bytes (no SDP host to derive them).

Architecture: all logic lives in a new `foundry-core` module
(`crates/foundry-core/src/trace.rs`) over the existing `Runner`/`SshExecutor` seams —
target resolution, capture stages, traceprinter resolution/invocation, the streaming
line parser, the summary builder, the six checks, and the verdict cache are
pure/testable with fake runners and synthetic traceprinter output (Phase 8
guest-module precedent). `crates/foundry-cli/src/commands/trace.rs` owns clap shape,
indicatif progress, rendering (terminal/markdown/JSON), exit codes, CI annotations,
and the combined-report assembly (via `foundry_analyze::analyze_logs` +
`log_output` renderers, §7.4 library entry).

## Coverage by spec section

| Spec | Implemented | Notes |
|---|---|---|
| §9.0 subcommands/flags | Yes | `capture [name]`, `summary <kev>`, `check <kev>`; bare `foundry trace` prints help + example, exit 0. All spec flags present; `capture --format terminal\|json` added (see deviations); `summary --log-file` added per §9.8. |
| §9.1 traceprinter resolution | Yes | `--traceprinter-path` > `QNX_TRACEPRINTER` > `$QNX_HOST/usr/bin/traceprinter` > PATH; pure function + env wrapper; executable check. |
| §9.2 capture stages | Yes (core) | Stage 1 connectivity (`echo foundry-trace-ready`, 5 s) + §8.12 not-running preflight; Stage 2 `ls /proc/boot/tracelogger` capability error + non-instrumented `pidin` warning; Stage 3 tracelogger command (`-f`, `-s max(512, dur*128)`, `-E` class flags, `-S dur*1000`, host timeout `dur+15`); Stage 4 `ls -la` size pre-check (0 bytes → empty-file error, >100MB warning), SCP download, header verify, remote cleanup; Stage 5 text block / JSON (`CaptureReport`). Filename `trace-<instance>-<YYYYMMDD-HHMMSS>.kev` from capture-start UTC. CLI countdown bar is purely time-based (100ms ticker via pure `countdown_tick` mapping); an SCP byte-progress bar for >1MB retrievals is not implemented — retrieval time is reported after the fact. |
| §9.3 parser | Yes | `traceprinter -l <kev>` streamed line-by-line via `Runner::run_streaming_tagged`, stderr captured for error tails. IN_HEADER/IN_EVENTS state machine (`# start/end/cpus/version`), blank/separator/`#` skip, <4 fields or bad timestamp/cpu → malformed, >5% malformed → `ParseWarning`; unknown type in a known class → `UNKNOWN_IN_<CLASS>`; session start/end fall back to first/last event timestamps. Class aliases SCHED/INTR/PROC/SYS/KER(KERNEL) mapped. KEV header validated by `validate_kev_header` (see deviations). |
| §9.4 summary | Yes | (class,type) counts + top-N (default 10), per-CPU counts, 10 timeline buckets (ceil width, clamped index), metadata (human duration, events/sec, malformed stats, classes seen). Terminal table with bars + sparkline, `--format markdown`, JSON with the §9.4 field set. Top-N is type-indexed (counts + pct of total). |
| §9.5 checks TC-001..TC-006 | Yes | TC-001 KER error types with payloads in detail; TC-002 per-CPU HANDLER_ENTER/EXIT balance (truncated-aware: header-end ANOMALY, truncated WARNING, extra-exits WARNING); TC-003 RUNNING-share imbalance (≥5 WARNING, ≥10 ANOMALY, skipped with <2 CPUs having RUNNING events); TC-004 context-switch rate (>50k WARNING, >200k ANOMALY; zero RUNNING over >2 s WARNING); TC-005 interrupt rate (>100k WARNING, >1M ANOMALY; zero = INFO note); TC-006 `duration=<ns>` payload parse on HANDLER_EXIT (unparseable → passed note "data unavailable"; >1ms WARNING, max >10ms ANOMALY, p99 at ceil(0.99·n)). |
| §9.6 aggregation | Yes | Verdict = max severity over findings (NORMAL < WARNING < ANOMALY); INFO-level notes surface as passed-check details. |
| §9.7 check report | Yes | Terminal layout (verdict, findings with TC ids + threshold/observed, TC-001 event payload lines + `run: foundry analyze buildfile` cross-reference, passed-checks list), JSON per §9.7, `--ci` forces JSON + exit codes, `CI=true` emits `::warning`/`::error` annotations on stderr. |
| §9.8 `foundry qemu` integration | Yes | Capture reads the Phase 8 state file directly (`READY` + `ssh_port`), same SSH flag set as Phase 8; no `qemu` subprocess layering. `foundry_state_dir()` now shared between instance state and the verdict cache. |
| §9.8 `foundry analyze logs` integration | Yes (`--log-file`) | `trace summary --log-file <path>` produces a combined report: trace summary sections plus the full slog2 analysis (`analyze_logs` + `log_output` renderers reused verbatim) in terminal/markdown; JSON embeds it as `log_analysis`. Directional (trace does not shell out to `analyze`). `--also-collect-logs` not implemented (see deviations). |
| §9.8 `foundry dashboard` (Phase 10) | Write side yes | Every successful `trace check` (all verdicts) overwrites `trace-verdict.json` in the foundry state dir (beside `instances/`) with kev file, verdict, UTC timestamp, and WARNING/ANOMALY counts — best-effort (write failure warns on stderr, exit code unaffected; `--quiet` suppresses the warning only). The dashboard panel that reads it is Phase 10 work. |
| §9.9 scale | Yes, with noted approximation | Parser streams line-by-line (no full-text buffering). Events are retained in a `Vec` for the checks (bounded by capture volume; default 10s ≈ 250k events) rather than the zero-retention streaming aggregates §9.9 describes — see deviations. Throughput progress proxy: for keV files >10MB on a TTY, an indicatif bar sized to the `.kev` byte length advances by traceprinter stdout bytes (`len+1` per line, approximate). >50MB advisory emitted on stderr by summary/check with the spec message (suppressed by `--quiet`). |

## Definition-of-done mapping

| DoD item | Status | Evidence |
|---|---|---|
| Summary counts ranking, top-N, per-CPU 60/40, 10 buckets (±1) | Verified (unit) | `trace::tests` synthetic replays (counts [100,50,10,10,1], buckets 10×10, 60/40 CPUs). |
| TC-001 ANOMALY with payload + analyze cross-reference | Verified (unit + manual) | Unit test (`code=EPERM`); manual matrix anomaly mode shows payload line and cross-reference. |
| TC-002 matched / unmatched / truncated cases | Verified (unit) | Matched passes; unmatched+header-end ANOMALY; unmatched+truncated WARNING. |
| TC-003 ratio 9.0 WARNING vs 1.5 pass | Verified (unit) | Synthetic RUNNING shares. |
| TC-004 60k/s WARNING vs 10k/s pass | Verified (unit) | 600k/100k generated events over 10 s. |
| TC-005 110k/s WARNING vs 842/s pass | Verified (unit + manual) | Unit synthetic; manual `warn` mode → WARNING, exit 1. |
| TC-006 `duration=1500000` WARNING; `42000` pass (`42µs`) | Verified (unit + manual) | Unit synthetic; manual normal mode shows Max/P99 `42µs`. |
| Aggregation precedence (max severity) | Verified (unit) | WARNING+ANOMALY → ANOMALY; WARNING-only → WARNING. |
| Malformed >5% warns, ≤5% doesn't; header/blank handling; all-class parse (100 events) | Verified (unit) | Parser tests both sides of the 5% threshold. |
| traceprinter resolution order (flag > env > QNX_HOST > PATH) | Verified (unit) | Pure-function tests with temp fake executables. |
| Capture command shape (`-f`, buffer, `-E sched -E intr -E ker`, `-S 10000`), filename, preflight/capability/empty/size errors, `--host` spec shape | Verified (unit, fake runner) | `capture_*` fake-runner tests; scripted modes happy/no-capability/empty/non-instrumented. |
| Capture progress display (countdown updates ≥ every 500ms, reaches duration at exit) | Verified (unit + manual, timing) | Pure `countdown_tick` mapping unit-tested (100ms ticker cadence in code, position clamps at duration, message flips to SCP stage); manual run against a fake ssh whose tracelogger sleeps 10s: wall-clock 13.5s incl. startup, capture completes and retrieves. **Visual bar rendering NOT VERIFIED** — no TTY in the test harness. |
| CLI exit codes (check 0/1/2/3, summary 0/1/2, capture 0/1/2) | Verified (unit + manual) | In-file CLI tests; manual matrix below. |
| CI annotations (`::warning`/`::error`) under `--ci` + `CI=true` | Verified (unit + manual) | Annotation helper tests; manual run emitted `::error title=[TC-001] …` on stderr. |
| QEMU state-file integration (`ssh_port` from state file drives SSH/SCP) | Verified (unit) | Capture tests build executor from synthetic state (Phase 8 store). |
| Manual end-to-end with fake traceprinter via `--traceprinter-path` | Verified (manual) | See validation section. |
| `summary --log-file` combined report (§9.8) | Verified (unit + manual) | Combined terminal/markdown/JSON unit helpers; manual run shows trace summary + full slog2 section, JSON `log_analysis` embedded. Missing log → exit 2, unparseable → exit 1 (both unit + manual). |
| Verdict cache write (§9.8) | Verified (unit + manual) | Core temp-dir round-trip test; manual check wrote `%APPDATA%\qnx-foundry\trace-verdict.json` with verdict/counts/UTC timestamp (artifact removed after inspection). |
| >50MB advisory (§9.9) | Verified (unit + manual) | Boundary unit test (50MB exactly: none; +1 byte: message); manual 51MB sparse kev printed advisory, small kev did not. |
| Traceprinter throughput proxy (§9.9) | Verified (unit, counting) | Fake-runner test asserts cumulative byte callback (68 bytes over 4 known lines, monotonic). **Visual bar NOT VERIFIED** (no TTY); bar only engages >10MB on a TTY. |
| Wrong-magic `.kev` rejection | **NOT VERIFIED** | Blocked on real magic bytes (see deviations); `KEV_MAGIC` const is `None`, validation is non-empty/≥4 bytes until an SDP host supplies values. |
| Demo-ready timings (§9.8 demo line) | **NOT VERIFIED** | Needs SDP host + demo images; also references undefined `--detach` (see deviations). |

## Deviations from spec

1. **`.kev` magic bytes deferred.** §9.3 asserts a "known sequence" but the spec never
   states the values and no sample `.kev` exists in the repo. Validation is a single
   `KEV_MAGIC: Option<[u8;4]>` const (currently `None`) behind `validate_kev_header`:
   files are checked readable and ≥4 bytes, and `traceprinter` remains the real
   validator. Setting the const later enables strictness in one place.
2. **`--host` bypasses `SshExecutor`.** The executor refuses non-localhost hosts by
   design (Phase 8 safety rule, kept untouched with its test). Explicit targets build
   equivalent ssh/scp `CommandSpec`s directly on the `Runner` inside the trace module
   (same `-o` options, `ConnectTimeout=5`, `-p`/`-P` ports; IPv6-bracket-aware
   `user@host[:port]` parsing).
3. **`--detach` not implemented.** It appears only in the §9.8 demo-ready line and is
   undefined in §9.0; capture is synchronous with progress. (Deferred again in the
   §9.8/§9.9 completion pass by scope decision.)
4. **`capture --also-collect-logs` not implemented.** §9.8 itself defers this to
   Phase 17 stretch goals; the target-side slog2 source path/semantics are undefined.
   The supported integration is `summary --log-file` with a previously collected log.
5. **`capture --format terminal|json` added.** §9.2 Stage 5 references JSON output but
   §9.0 lists no capture `--format`; the flag (plus global `--json`) selects it.
6. **Exit codes applied without `--ci`.** The spec defines check codes only under
   `--ci`; we apply NORMAL 0 / WARNING 1 / ANOMALY 2 / parse-failure 3 always, and
   `--ci` additionally forces JSON and (with `CI=true`) GitHub annotations. Summary:
   0 / 2 usage / 1 runtime (incl. missing traceprinter, unparseable `--log-file`).
   Capture: 0 / 1 runtime / 2 usage+preflight.
7. **Summary JSON `timeline_buckets` contains heights**, matching the spec's §9.4
   example (bucket *counts* remain available in terminal/markdown rendering). The
   JSON also carries `parse_warning` beyond the spec's listed fields.
8. **TC-005 zero-interrupts and TC-006 unparseable durations** are emitted as
   passed-check details (the spec's INFO notes) rather than severity-INFO findings,
   so they never affect the verdict.
9. **--traceprinter-path is exclusive.** An explicit flag that does not resolve to an
   executable disables fallthrough (no silent PATH fallback), so a typo'd path fails
   loudly with the §9.3 not-found message. Capture accepts the flag for symmetry but
   does not need traceprinter.
10. **Text-only output** (house style): no emoji in trace-owned terminal reports.
    (The reused slog2 renderer keeps its Phase 7 glyphs.) The spec's not-found
    message text is reproduced verbatim minus its emoji markers.
11. **7.1 tracelogger fallback** is unspecified in the spec: core probes `uname -r`
    when parseable and warns, then uses the SDP 8.0 flag mapping.
12. **Bug found and fixed in shared streaming code (§9.0–9.7 pass).** Manual
    validation exposed a pre-existing defect in `stream_child`
    (`crates/foundry-core/src/proc.rs`): the select loop broke on `child.wait()`
    without draining the line channel, silently dropping streamed lines still queued
    at child exit (observed: 1,129–1,201 of 1,784 events across runs, 0 malformed).
    Fixed to drain until the reader tasks close the channel after exit, with a
    15,000-line regression test (`streaming_delivers_all_lines_past_child_exit`).
    Post-fix manual runs parse exactly 1,784 events. This affects all
    `run_streaming*` consumers, not just trace.
13. **§9.9 memory model.** §9.9 describes processing with only the current event plus
    per-CPU/duration state retained. The parser does stream line-by-line (no
    full-text buffering), but `ParsedTrace` retains all events because the summary
    and checks (top-N ranking, TC-002 matching, TC-006 p99) run over the full set.
    Retention is bounded by capture volume (≈250k events for the 10s default).
14. **`--log-file` analysis order and `boot_epoch`.** The log is validated and
    analyzed before traceprinter runs (missing → exit 2, unparseable → exit 1,
    fail-fast). `boot_epoch` is `None`: trace session timestamps are QNX monotonic
    nanoseconds, not unix epoch, so they cannot seed slog2 wall-clock conversion.
15. **Progress-proxy approximation.** The §9.9 bar counts `line.len() + 1` per
    stdout line (newlines approximated, `\r` not reconstructed) against the binary
    `.kev` size as the total — a throughput proxy, not a percentage. It engages only
    above 10MB on a TTY; the >50MB advisory is the always-visible signal. No SCP
    transfer bar is shown during capture retrieval (countdown covers the capture
    window; retrieval duration is reported afterwards).

## NOT VERIFIED (needs an SDP 8.0 host / QEMU / TTY)

- Real `tracelogger` flag spellings and buffer semantics vs SDP 8.0 (and the 7.1
  fallback mapping); capture start/stop timing behavior.
- Real `traceprinter -l` output shapes: header spellings, class/type tokens, payload
  formats (in particular whether handler durations ride on HANDLER_EXIT as
  `duration=<ns>`), and separator lines.
- Live capture end-to-end against a real QEMU/SDP target (stage logic is verified
  against fake ssh/scp binaries and fake runners, not hardware).
- `.kev` magic bytes (see deviation 1) and the DoD wrong-magic case.
- Capture countdown and throughput bar *visual rendering* (logic/timing verified;
  no TTY available in the harness), and demo-ready timings.
- The Phase 10 dashboard panel reading `trace-verdict.json` (write side verified;
  panel does not exist yet).
- Windows path handling for `--traceprinter-path` pointing at `.bat`/`.cmd` shims
  (spawn through `cmd` semantics are runner-dependent; `.exe` verified manually).

## Validation evidence

- `cargo test --workspace`: **green except the known Phase 6 migrate flake** —
  `watch_reports_resolved_finding_after_edit` failed once under full parallel load
  and passed isolated in 2.49s (documented pre-existing flake). Counts:
  foundry-core 307 passed / 1 ignored (24 trace tests: 21 from §9.0–9.7 plus
  advisory boundary, stdout-byte progress, verdict-cache round-trip; plus the
  proc streaming regression test), foundry-cli all green (8 trace tests, incl.
  combined-report and countdown-tick), foundry-port 146, foundry-migrate 65
  (flake passes isolated), foundry-analyze/dashboard green, doc-tests pass.
  One qemu dry-run test flaked once in a module-only parallel run (port
  allocation race in the test harness) and passed isolated and in the full run;
  unrelated to this pass.
- `cargo clippy --workspace --all-targets`: **clean**.
- Manual matrix on this host (no SDP; fake `traceprinter.exe`/`ssh.exe`/`scp.exe`
  compiled from tiny Rust programs in a temp dir, removed afterwards; dummy keV +
  synthetic slog2 log):
  - `summary` terminal/JSON/markdown → exit 0; JSON counts exact (1,784 events).
  - `summary --log-file <slog2>` terminal → trace summary + full slog2 analysis
    section, exit 0; `--format json` embeds `log_analysis` (verdict/summary parsed
    back into the document). Missing log → exit 2 before traceprinter work;
    garbage log → exit 1 with the parse error.
  - 51MB sparse `.kev` → `warning: Large trace file detected (51.0 MB)…` on stderr,
    exit 0; 8-byte kev → no advisory.
  - `check` normal → `NORMAL`, exit 0; warn mode (110k interrupts/s) → `WARNING`
    [TC-005], exit 1; anomaly mode (KER ERROR `code=EPERM`) → `ANOMALY` [TC-001]
    with payload line + analyze cross-reference, exit 2, and wrote
    `trace-verdict.json` (`ANOMALY`, anomaly_count 1, UTC timestamp) into the real
    state dir (inspected, then removed). `--ci` with `CI=true` → JSON on stdout,
    `::error title=[TC-001] …` on stderr. Failing traceprinter → exit 3.
  - Missing traceprinter → exit 1 + verbatim spec message; missing `.kev` →
    summary exit 2 / check exit 3.
  - `capture` against fake ssh/scp on PATH (`--host root@127.0.0.1:22 --duration 10`,
    fake tracelogger sleeps 10s): exit 0 in 13.5s wall (incl. cargo startup),
    retrieved `trace-127.0.0.1-<UTC>.kev` (4,096 bytes); summarizing the retrieved
    file with the fake traceprinter parses 1,784 events — capture→summary loop
    closed. Error paths: unknown instance → §8.12 message, exit 2; `--duration 0` /
    `301` → exit 2; bad `--host` / `--events` → exit 2; dead explicit host
    (`root@127.0.0.1:1`, real ssh) → spec connectivity message, exit 1.
  - Bare `trace` → help + examples, exit 0.
