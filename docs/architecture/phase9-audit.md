# Phase 9 Audit: `foundry trace` (§9.0–§9.7)

Scope implemented: `docs/plan/phase_9.md` §9.0–§9.7 — `trace capture` (tracelogger over
SSH/SCP from QEMU instances or an explicit `--host`), `trace summary` (traceprinter-fed
statistics), and `trace check` (anomaly checks TC-001..TC-006 with verdict aggregation,
JSON output, CI exit codes, and GitHub annotations). §9.8 stretch items (`--log-file`
combined report, dashboard verdict cache, `capture --also-collect-logs`) and §9.9 polish
(50MB advisory, traceprinter throughput proxy) are deferred per the approved plan.

Architecture: all logic lives in a new `foundry-core` module
(`crates/foundry-core/src/trace.rs`) over the existing `Runner`/`SshExecutor` seams —
target resolution, capture stages, traceprinter resolution/invocation, the streaming
line parser, the summary builder, and the six checks are pure/testable with fake runners
and synthetic traceprinter output (Phase 8 guest-module precedent).
`crates/foundry-cli/src/commands/trace.rs` owns clap shape, indicatif progress,
rendering (terminal/markdown/JSON), exit codes, and CI annotations.

## Coverage by spec section

| Spec | Implemented | Notes |
|---|---|---|
| §9.0 subcommands/flags | Yes | `capture [name]`, `summary <kev>`, `check <kev>`; bare `foundry trace` prints help + example, exit 0. All spec flags present; `capture --format terminal\|json` added (see deviations). |
| §9.1 traceprinter resolution | Yes | `--traceprinter-path` > `QNX_TRACEPRINTER` > `$QNX_HOST/usr/bin/traceprinter` > PATH; pure function + env wrapper; executable check. |
| §9.2 capture stages | Yes (core) | Stage 1 connectivity (`echo foundry-trace-ready`, 5 s) + §8.12 not-running preflight; Stage 2 `ls /proc/boot/tracelogger` capability error + non-instrumented `pidin` warning; Stage 3 tracelogger command (`-f`, `-s max(512, dur*128)`, `-E` class flags, `-S dur*1000`, host timeout `dur+15`); Stage 4 `ls -la` size pre-check (0 bytes → empty-file error, >100MB warning), SCP download, header verify, remote cleanup; Stage 5 text block / JSON (`CaptureReport`). Filename `trace-<instance>-<YYYYMMDD-HHMMSS>.kev` from capture-start UTC. CLI countdown bar is purely time-based; >1MB transfer bar deferred to §9.9 (see deviations). |
| §9.3 parser | Yes | `traceprinter -l <kev>` streamed line-by-line via `Runner::run_streaming_tagged`, stderr captured for error tails. IN_HEADER/IN_EVENTS state machine (`# start/end/cpus/version`), blank/separator/`#` skip, <4 fields or bad timestamp/cpu → malformed, >5% malformed → `ParseWarning`; unknown type in a known class → `UNKNOWN_IN_<CLASS>`; session start/end fall back to first/last event timestamps. Class aliases SCHED/INTR/PROC/SYS/KER(KERNEL) mapped. KEV header validated by `validate_kev_header` (see deviations). |
| §9.4 summary | Yes | (class,type) counts + top-N (default 10), per-CPU counts, 10 timeline buckets (ceil width, clamped index), metadata (human duration, events/sec, malformed stats, classes seen). Terminal table with bars + sparkline, `--format markdown`, JSON with the §9.4 field set. Top-N is type-indexed (counts + pct of total). |
| §9.5 checks TC-001..TC-006 | Yes | TC-001 KER error types with payloads in detail; TC-002 per-CPU HANDLER_ENTER/EXIT balance (truncated-aware: header-end ANOMALY, truncated WARNING, extra-exits WARNING); TC-003 RUNNING-share imbalance (≥5 WARNING, ≥10 ANOMALY, skipped with <2 CPUs having RUNNING events); TC-004 context-switch rate (>50k WARNING, >200k ANOMALY; zero RUNNING over >2 s WARNING); TC-005 interrupt rate (>100k WARNING, >1M ANOMALY; zero = INFO note); TC-006 `duration=<ns>` payload parse on HANDLER_EXIT (unparseable → passed note "data unavailable"; >1ms WARNING, max >10ms ANOMALY, p99 at ceil(0.99·n)). |
| §9.6 aggregation | Yes | Verdict = max severity over findings (NORMAL < WARNING < ANOMALY); INFO-level notes surface as passed-check details. |
| §9.7 check report | Yes | Terminal layout (verdict, findings with TC ids + threshold/observed, TC-001 event payload lines + `run: foundry analyze buildfile` cross-reference, passed-checks list), JSON per §9.7, `--ci` forces JSON + exit codes, `CI=true` emits `::warning`/`::error` annotations on stderr. |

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
| CLI exit codes (check 0/1/2/3, summary 0/1/2, capture 0/1/2) | Verified (unit + manual) | In-file CLI tests; manual matrix below. |
| CI annotations (`::warning`/`::error`) under `--ci` + `CI=true` | Verified (unit + manual) | Annotation helper tests; manual run emitted `::error title=[TC-001] …` on stderr. |
| Manual end-to-end with fake traceprinter via `--traceprinter-path` | Verified (manual) | See validation section. |
| Wrong-magic `.kev` rejection | **NOT VERIFIED** | Blocked on real magic bytes (see deviations); `KEV_MAGIC` const is `None`, validation is non-empty/≥4 bytes until an SDP host supplies values. |
| Capture progress demo (§9.2 countdown/bar) | **NOT VERIFIED** | Indicatif countdown implemented and unit-adjacent (no TTY in test env); live demo needs a running QEMU instance. |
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
   undefined in §9.0; capture is synchronous with progress.
4. **`capture --format terminal|json` added.** §9.2 Stage 5 references JSON output but
   §9.0 lists no capture `--format`; the flag (plus global `--json`) selects it.
5. **Exit codes applied without `--ci`.** The spec defines check codes only under
   `--ci`; we apply NORMAL 0 / WARNING 1 / ANOMALY 2 / parse-failure 3 always, and
   `--ci` additionally forces JSON and (with `CI=true`) GitHub annotations. Summary:
   0 / 2 usage / 1 runtime (incl. missing traceprinter). Capture: 0 / 1 runtime /
   2 usage+preflight.
6. **Summary JSON `timeline_buckets` contains heights**, matching the spec's §9.4
   example (bucket *counts* remain available in terminal/markdown rendering). The
   JSON also carries `parse_warning` beyond the spec's listed fields.
7. **TC-005 zero-interrupts and TC-006 unparseable durations** are emitted as
   passed-check details (the spec's INFO notes) rather than severity-INFO findings,
   so they never affect the verdict.
8. **--traceprinter-path is exclusive.** An explicit flag that does not resolve to an
   executable disables fallthrough (no silent PATH fallback), so a typo'd path fails
   loudly with the §9.3 not-found message. Capture accepts the flag for symmetry but
   does not need traceprinter.
9. **Text-only output** (house style): no emoji in terminal reports. The spec's
   not-found message text is reproduced verbatim minus its emoji markers.
10. **7.1 tracelogger fallback** is unspecified in the spec: core probes `uname -r`
    when parseable and warns, then uses the SDP 8.0 flag mapping.
11. **Bug found and fixed in shared streaming code.** Manual validation exposed a
    pre-existing defect in `stream_child` (`crates/foundry-core/src/proc.rs`): the
    select loop broke on `child.wait()` without draining the line channel, silently
    dropping streamed lines still queued at child exit (observed: 1,129–1,201 of
    1,784 events across runs, 0 malformed). Fixed to drain until the reader tasks
    close the channel after exit, with a 15,000-line regression test
    (`streaming_delivers_all_lines_past_child_exit`). Post-fix manual runs parse
    exactly 1,784 events. This affects all `run_streaming*` consumers, not just trace.

## NOT VERIFIED (needs an SDP 8.0 host / QEMU)

- Real `tracelogger` flag spellings and buffer semantics vs SDP 8.0 (and the 7.1
  fallback mapping); capture start/stop timing behavior.
- Real `traceprinter -l` output shapes: header spellings, class/type tokens, payload
  formats (in particular whether handler durations ride on HANDLER_EXIT as
  `duration=<ns>`), and separator lines.
- Live capture end-to-end: SSH probe, capability check, SCP retrieval of a real
  `.kev`, header verification, remote cleanup.
- `.kev` magic bytes (see deviation 1) and the DoD wrong-magic case.
- Capture progress display and demo-ready timings in a real terminal session.
- Windows path handling for `--traceprinter-path` pointing at `.bat`/`.cmd` shims
  (spawn through `cmd` semantics are runner-dependent; `.exe` verified manually).

## Validation evidence

- `cargo test --workspace`: **green** — foundry-core 304 passed / 1 ignored
  (21 trace tests + 1 streaming regression test new this phase), foundry-cli 52
  (6 trace tests new), foundry-port 146, foundry-migrate 65, foundry-analyze 30,
  foundry-dashboard 10, doc-tests pass.
- `cargo clippy --workspace --all-targets`: **clean**.
- Manual matrix on this host (no SDP; fake `traceprinter.exe` compiled from a tiny
  Rust program printing canned `-l` output, mode selected by env var; dummy 8-byte
  `.kev`; driven via `--traceprinter-path`; fakes removed afterwards):
  - `summary` terminal/JSON/markdown → exit 0; JSON counts exact (1,784 events =
    100 RUNNING + 842 ENTER + 842 EXIT; the pre-fix streaming bug showed here first).
  - `check` normal → `NORMAL`, exit 0; warn mode (110k interrupts/s) → `WARNING`
    [TC-005], exit 1; anomaly mode (KER ERROR `code=EPERM`) → `ANOMALY` [TC-001]
    with payload line + analyze cross-reference, exit 2; `--ci` with `CI=true` →
    JSON on stdout, `::error title=[TC-001] …` on stderr, exit 2; failing
    traceprinter → exit 3 with stderr tail.
  - Missing traceprinter → exit 1 + verbatim spec message; missing `.kev` →
    summary exit 2 / check exit 3.
  - `capture` errors: unknown instance → §8.12 message, exit 2; `--duration 0` and
    `--duration 301` → exit 2; bad `--host` / bad `--events` → exit 2; dead explicit
    host (`root@127.0.0.1:1`) → spec connectivity message, exit 1, no hang.
  - Bare `trace` → help + examples, exit 0.
