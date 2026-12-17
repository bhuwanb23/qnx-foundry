# GIF shot-lists — SDP/TTY-gated recordings (§16.6.2)

Two of the four planned post-hardening GIFs need host facilities
this machine does not have (QNX SDP + QEMU image for the libuv
port; a real TTY with live data for the dashboard). Per the
Phase 16 honesty rules they are **not faked**: below are precise
shot-lists for whoever records them on an SDP host, following the
same capture discipline as `scripts/make-demo-gif.py` and
`scripts/make-watch-gif.py` (real binary output only, disclosed
transformations only, palette-optimised, ≤15 fps, < 3 MB).

The other two GIFs are done: the hero demo (`assets/gif/demo.gif`,
Phase 13, remains primary) and the migration watch-mode GIF
(`assets/gif/watch.gif`, captured live by
`scripts/make-watch-gif.py`).

## GIF 2 — libuv port (the impressive one)

- **Host:** SDP 8.0 host with `qcc` on PATH, `foundry doctor`
  READY, QEMU instance `demo` booted (`foundry qemu boot demo`).
- **Duration:** ~45 s at 12 fps (≈540 frames), ≤ 3 MB.
- **Capture:** real terminal recording (or the PIL pipeline of
  `make-demo-gif.py` fed with the captured transcript — the
  transcript must be the binary's verbatim stdout/stderr; the
  per-iteration sections are long, so elide with `…` between
  iterations and disclose the elision in the caption).
- **Shots:**
  1. Title card: `foundry port https://github.com/libuv/libuv`
     + "the stress test: epoll, eventfd, timerfd, inotify".
  2. Command typed and run with `--qemu-instance demo`.
  3. Stage banners as they appear (clone → detection → toolchain
     → first build errors → iteration loop). Keep the iteration
     counters and per-iteration applied/rejected counts visible —
     convergence over 3–4 iterations is the story.
  4. Mid-loop: one rejected-fix moment if it occurs naturally
     (honesty beats a clean run); do not stage one.
  5. Final verdict block (FULLY PORTED / PARTIAL as achieved),
     report path, and the `git format-patch` hint line.
  6. End card: link to [libuv.md](libuv.md) (offline trial) and
     the runbook SDP protocol.
- **Caption (required honesty line):** "Recorded on an SDP 8.0
  host; iterations elided for length, all lines verbatim."
- **File:** `assets/gif/libuv-port.gif`; embed in README Path 3
  next to the libuv callout only once recorded.

## GIF 4 — Dashboard with live data

- **Host:** any TTY host (≥ 120×36 terminal), QEMU instance
  `demo` READY, one `foundry port` job running or completed in
  the same state dir, `foundry doctor` READY or PARTIAL.
- **Duration:** ~30 s at 12 fps, ≤ 3 MB.
- **Capture:** real TTY recording is required — the dashboard
  refuses non-TTY output by design (exit 1), and frame-accurate
  behaviour (same-tick resize, poller staggering) is part of
  what the GIF must show. A scripted PTY harness that records
  the cell-diff stream is an acceptable substitute if it drives
  the real binary; synthetic frames are not.
- **Shots:**
  1. Launch `foundry dashboard` (+ `--perf` after ~10 s to show
     the frame-time readout in the action bar).
  2. All four panels live: doctor READY, QEMU panel with SSH
     port/uptime, port panel with a running job's progress,
     build panel.
  3. Keypresses: `Tab` across panels, `s` to the scaffold modal,
     type an invalid character to show inline validation, then
     `Esc` to dismiss; `?` help overlay; `q` quit.
  4. One terminal resize mid-shot (window drag) — no blank frame,
     modal state preserved if open.
  5. End card: "four pollers, staggered · lifecycle freshness ·
     `--perf` frame stats".
- **Caption (required honesty line):** "Recorded on a real TTY;
  `--perf` shows measured frame times."
- **File:** `assets/gif/dashboard-live.gif`; embed in README's
  dashboard section only once recorded.

## Standing rules for both

- Reel only what the binary printed; transformations limited to
  glyph-font mapping and path shortening, each disclosed in the
  caption (the demo/watch scripts are the reference).
- If a run FAILs, record the failure honestly or re-record a
  clean run — never splice a success verdict onto a failed run.
- Palette-optimise (`palettegen`/`paletteuse` as in
  `make-demo-gif.py`); verify < 3 MB before committing.
