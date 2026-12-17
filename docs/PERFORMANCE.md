# Performance baselines and Phase 16 tuning notes (§16.5)

Measured 17 Dec 2026 on the development host below, with the
methodology in §16.5.1 of the Phase 16 spec. Every target that can
be measured without a QNX SDP, QEMU image, C compiler, or TTY is
met with a wide margin **in the debug profile**; release binaries
will be faster still. Items that need those host facilities are
listed as gated at the end, not estimated.

## Host and methodology

- **Host:** Intel Core Ultra 7 265K (20 logical CPUs), 31.5 GB RAM,
  Windows 11 (build 26300), Rust `foundry` **debug** profile.
- **Harness:** `scripts/bench_perf.py` (committed). Each benchmark
  runs 5 times back-to-back, the first run is discarded as
  warm-up, and the median of the remaining 4 is reported — the
  spec's cold-cache variant (`drop_caches`) is Linux-only and was
  not available; runs here are warm-cache, which makes these
  numbers optimistic for cold starts but consistent for
  before/after comparison on this host.
- **Porter proxy:** the full `foundry port` pipeline needs
  qcc/QEMU (SDP-gated). The measurable proxy is the §16.1
  `validate_library` harness wall time: local clone + build-system
  detection + diagnostic matching + patching, qcc/QEMU stages
  SKIPPED. 3 runs per library, median of the last 2. Library
  clones: spdlog `c8143c8`, libuv `3d2c5a5` (depth-1).
- **Synthetic corpora:** migrate = 250 files × 200 lines of C with
  pattern-bearing lines sprinkled in (50,000 lines);
  logs = 49,000 ordinary slog2 lines + a 1,000-error burst
  (50,000 lines).

## Results vs targets

Medians in seconds. "Before" = tree at §16.5 entry (after §16.4);
"after" = two samples after the §16.5 changes below.

| Benchmark | Target | Before | After | Verdict |
|---|---|---|---|---|
| `doctor --json --offline` | < 5 s | 0.485 | 0.477 / 0.482 | ✅ ~10× margin |
| `migrate` QNX 7 fixture | — | 0.164 | 0.162 / 0.161 | ✅ |
| `migrate` synth 50k lines | < 10 s | 0.237 | 0.223 / 0.224 | ✅ ~45× margin |
| `migrate` libuv tree | — | 0.307 | 0.299 / 0.296 | ✅ |
| `analyze logs` Log B (2k lines) | — | 0.021 | 0.021 / 0.021 | ✅ |
| `analyze logs` synth 50k lines | < 2 s | 0.108 | 0.115 / 0.116 | ✅ ~17× margin |
| porter proxy, spdlog | < 180 s (full pipeline, SDP-gated) | 0.751 | 1.236 / 1.148 | ✅ proxy only |
| porter proxy, libuv | < 480 s (full pipeline, SDP-gated) | 1.878 | 2.858 / 2.556 | ✅ proxy only |
| dashboard time-to-first-frame | < 0.5 s | — | — | ⏭ TTY-gated (SKIP) |
| dashboard p99 frame time | < 10 ms | — | — | ⏭ TTY-gated (SKIP) |

Porter-proxy note: the exact same `validate_library` binary
(built once, before the baseline) produced both batches, and no
`foundry-port` code changed during §16.5. The batch-to-batch
delta (~+50%) is host-environment variance (background load /
file-system scanning of freshly written trees), visible as tight
within-batch spreads. Reported as a range; neither batch is
"the" number. Even the slowest sample is two orders of magnitude
inside the full-pipeline targets, which remain SDP-gated
measurements (see the runbook), not extrapolations.

Dashboard rows: frame instrumentation exists (`foundry dashboard
--perf`, §16.3) and render strings are precomputed by the pollers,
but time-to-first-frame and p99 frame time need a real TTY, which
this host does not provide. Recorded SKIP here; the runbook's
dashboard TTY checklist owns the measurement.

## What §16.5 changed (measured-fix discipline)

The plan only approves a fix where its baseline shows need. The
baselines above showed large margins everywhere measurable, so
the changes are the spec's *scaling-bound* items (memory and
worst-case cost), not wall-clock rescues:

1. **Streaming slog2 parse** (`foundry-analyze/src/slog2.rs`):
   text logs are now parsed line-by-line through a `BufReader`
   instead of `read_to_string` whole-file. Peak memory no longer
   includes the raw file text; the parsed `LogSession` entries
   are retained by design (the verdict/component analyses operate
   on them). Mid-stream IO errors become parse warnings. Wall
   time at 50k lines is unchanged within noise (0.108 → 0.115 s).
2. **Burst dominant-pattern cap** (`loganalysis.rs`,
   `MAX_DOMINANT_EVENTS = 10_000`, spec §16.4.4): dominant-pattern
   computation over a burst window is capped at 10,000 events;
   burst count and span stay exact. Pinned by
   `mega_burst_dominant_capped_but_count_exact`. (The timeline
   sparkline already uses fixed 10/20 buckets — O(1) in the
   bucket count — so no reservoir sampling was needed.)
3. **Engine B pattern pre-filter** (`foundry-migrate/src/engine_b.rs`,
   spec §16.5.3): each file's identifier spellings are collected
   once; patterns whose required literal is absent skip their
   token scan (`query_plausible` mirrors each arm's necessary
   condition, so it cannot skip a true positive). Effect at
   baseline scale is small (synth 50k: 0.237 → 0.223 s median,
   within batch noise); the win grows with pattern count and
   clean-file share, and it caps worst-case per-file cost.

## Already in place (verified, no change needed)

- **Parallel patching** (spec §16.5.2): the porter already
  processes independent source files on scoped worker threads
  and merges results in plan order; the iteration commit happens
  after collection, so atomicity is preserved
  (`crates/foundry-port/src/patch.rs`, `apply()`).
- **Parse/lex cache** (spec §16.5.2): the patcher reuses one
  `LexCache` across iterations; unchanged files are not re-lexed.
- **Detection once per run** (spec §16.5.2): the pipeline runs
  build-system detection a single time (Stage 3) and reuses the
  report across loop iterations.
- **Parallel migrate scan** (spec §16.5.3): files are processed
  on scoped threads with deterministic merge (the §5.16
  std-threads precedent, kept deliberately — see rayon note).
- **Watch-mode incremental scan** (spec §16.5.3): stamp diffs
  gate re-scanning to changed/added files only; unchanged files
  serve findings from the per-file cache
  (`crates/foundry-migrate/src/watch.rs`).
- **Dashboard** (spec §16.5.5, done in §16.3): `--perf` frame
  stats with a 1,000-frame rolling window, poller-precomputed
  render strings, and `interval/4` poller staggering.

## Rayon decision

The plan approves rayon "if its baseline shows the need". It
does not: patching and scanning are already thread-parallel with
deterministic merges, and every measurable target is met by
10–45× in the debug profile. Swapping std threads for rayon
would add a dependency for no measured gain, so rayon was **not**
adopted. If a future baseline (larger corpora, release-profile
regression, or SDP-host measurements) shows patch/scan stages
dominating, rayon is the approved next step.

## Gated / not measured here

- `foundry port` end-to-end totals (spdlog < 3 min, libuv < 8 min):
  need qcc rebuild loops and QEMU smoke stages — SDP runbook.
- Dashboard time-to-first-frame and p99 frame time: need a TTY —
  runbook dashboard checklist (`--perf`).
- Cold-filesystem-cache numbers: Linux `drop_caches` protocol —
  runbook; warm-cache medians above are the comparable baseline
  for this host.
