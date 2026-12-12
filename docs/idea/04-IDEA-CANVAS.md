# Idea Canvas — QNX Foundry (Locked 12 Dec 2026)

## Basics

- Project name: **QNX Foundry** (`qnx-foundry` bin `foundry`; verify free on GitHub/Devpost)
- One-sentence pitch: "For QNX developers new to QNX 8.0, Foundry checks the setup, starts a project, moves a Linux library to QNX, and proves it with tests in QEMU, using qcc and QEMU."
- Category (exactly one): [ ] Robotics & Medical  [ ] Automotive & Mobility  [ ] Low-level Software  [x] **Developer Tooling & Host Tools (4)**  [ ] Open-Source Contribution & Ports
- Project type: [x] Host tool for QNX 8.0  [x] Small QNX target code (templates, libqnxcompat, proof port)
- Target: [x] QEMU x86_64/aarch64  [ ] Raspberry Pi 5 (roadmap only, not claimed until tested)
- Team + Representative: ______________________ (Devpost submitter TBD)

## Problem and user

- User: Software engineer moving Linux C/C++ code to QNX 8.0, or new QNX developer.
- Problem in plain words: Setup, project start, library porting, 7.x→8.0 migration, buildfile/log checks, and QEMU test runs are separate manual jobs. Each single-purpose tool does one job.
- Cost today: Repeated build-fix cycles, slow first success, no QEMU test proof, no upstream-ready patches.
- Market QNX serves: Developer tools for automotive, medical, robotics, industrial (QNX Everywhere growth). Do not claim safety certification.

## Why QNX 8.0 is needed

- Real-time need: `trace` wrapper shows kernel timing summary from tracelogger (evidence only, not a full analyzer).
- Safety/reliability need: Tests must pass on QNX target in QEMU before patches are called good.
- QNX-specific mechanisms truly used: `qcc` cross-build, `mkqnximage` QEMU boot, SSH deploy/test on QNX, `tracelogger`/`traceprinter`, resource-manager template (`resmgr_attach`), slog2 logs, mkifs buildfiles.
- What breaks without QNX: Nothing proves the port works on QNX. Host gcc success proves nothing for QNX.

## Core flow (3 steps only)

1. Input / trigger: `foundry doctor` then `foundry port <library-url>` (or scaffold a new app).
2. QNX processing: `qcc` build → match errors to tested fix rules → apply patch → rebuild → QEMU boot → deploy → run upstream tests on QNX.
3. Visible output/result: Test pass/fail on QNX + Markdown/HTML/JSON report + clean git patches for upstream.

## Modules (full vision; demo only finished parts)

- `doctor`: host/SDP/QEMU/licence checks, `--json` for CI.
- `scaffold`: app / service / resmgr / port / bsp templates with qcc Makefile + CMake toolchain + QEMU script.
- `port` ⭐: clone → detect build system → QNX toolchain → qcc build/fix loop (12–15 tested rules first, grow with tests) → QEMU tests → patches + report + PR draft.
- `migrate`: scan 7.x code/buildfiles for io-pkt→io-sock, devnp changes, QNET, removed utilities, APS. Report only.
- `analyze`: mkifs `.build` linter + slog2 log summary (Rust parser). Pick working order by time.
- `qemu`: boot/deploy/test/shell/status/stop.
- `trace`: thin tracelogger wrapper + one-line summary. NOT a standalone analyzer (lane saturated).
- `dashboard`: TUI overview. Vision only, last priority; terminal/HTML reports are v1 demo.
- `libqnxcompat` (C): missing pieces only with QNX tests (timerfd/signalfd/memfd-style). QNX already ships `-lepoll`/`-leventfd` — do not rebuild them.

## Demo plan (under 3 minutes)

| Time | Screen/action | Narration/caption |
|---|---|---|
| 0:00–0:20 | Title + problem | "Moving Linux code to QNX breaks the same way every time." |
| 0:20–0:40 | `foundry doctor` pass | Setup checked in seconds. |
| 0:40–1:00 | `foundry scaffold app` (stretch: only if fast) + `foundry qemu boot` | QNX boots in QEMU. |
| 1:00–2:10 | `foundry port <proof-library>` live: errors → fixes → rebuild | Real qcc loop on QNX 8.0. |
| 2:10–2:40 | QEMU deploy + upstream tests pass; show report + patches | Proof: tests pass on QNX, patches ready for upstream. |
| 2:40–3:00 | Roadmap flash (migrate/analyze/trace marked roadmap if unfinished) + repo | "One CLI. Full workflow. Works today: doctor, port, qemu + proof port." |

Honesty check: Video shows real QNX on screen? [ ] Must be Yes before submit. Roadmap items labelled, never claimed done.

## Build proof

- QNX version: 8.0 (SDP 8.0)
- Toolchain/build command (exact): TBD on SDP — `qcc -Vgcc_ntox86_64` (or aarch64le) … record exact string in README.
- Run command (exact): `foundry qemu boot` / `foundry port <url>` … record exact in README.
- Evidence files in repo: `examples/proof-port/` (patches, test log, report), QEMU test output, doctor JSON sample.
- Open-source license: Apache 2.0 (Foundry + templates; proof port keeps upstream licence).

## Tech stack (see 12-TECH-STACK.md)

- Host CLI: **Rust** (Cargo workspace, clap v4, tokio, tree-sitter + regex, serde), static binary `foundry`. Dashboard: ratatui + crossterm (last priority).
- Rust QNX targets verified: `x86_64-pc-qnx`, `aarch64-unknown-qnx` for SDP 8.0+ (Tier 3 = may not work; roadmap only until tested).
- QNX target: **C** with `qcc` only (libqnxcompat missing pieces, workloads, templates, proof port).
- Build/QEMU: CMake/Meson/Autotools detect + QNX toolchain gen, `mkqnximage`, QEMU x86_64/aarch64, ssh/scp deploy/test, git format-patch, YAML rules DB.
- Performance rules: streaming logs, bounded fix loop + timeouts, parallel `-j` builds, no orphan processes, pinned versions in doctor output. Git via git CLI first; `git2` optional.

## Judging fit

- Technological Implementation evidence: real qcc builds + QEMU test runs + patches (not host gcc).
- Design: one CLI, consistent commands, `--json` everywhere, HTML/MD reports.
- Potential Impact: cuts port/setup friction for new QNX developers; matches QNX ecosystem + upstream-CI-verification priorities (verified).
- Innovation twist: unified CLI + verified loop (build→fix→QEMU test→upstream patches) in one tool. Wording must stay provable.
- Bonus fit: [ ] Best Use of QNX-specific Technologies  [x] **Best Codelab/Tutorial** ("Port a library to QNX 8.0 in 10 minutes with Foundry")  [ ] None. NOTE: max ONE bonus per project.

## Risks and cuts

- Biggest build risk: SDP/QEMU/qcc base proof fails on Day 1 → stop, fix base before any module work.
- Cut list if time runs out (in order): dashboard → trace full summary (keep wrapper only) → libqnxcompat helpers → scaffold bsp/driver extras → analyze second sub-tool. Never cut: doctor, port loop, qemu, proof tests, video.
- Fallback demo if core port fails: show doctor + qemu + scaffolded app running on QNX + honest port report (no fake pass). Still pass Stage One via real QNX run.
- Hardware risk: QEMU only for v1. Pi 5 = roadmap until tested.

## Honest labels

- Simulation? QEMU is emulation — say "QNX 8.0 on QEMU" in video/README. No real-device claim.
- Real device/medical/car claims? None. No safety-certification claim. Limits: rules only as tested; libraries needing native rewrite are reported as failed.

## Corrections locked (from pasted spec)

- Prize max: Grand/Category + ONE bonus. No $21,000 stack.
- "35+ rules" / spdlog demo = target, not claim, until tested on QNX.
- epoll/eventfd shim skipped (QNX ships compat libs).
- "OSS non-existent" corrected: ~2,500+ packages; gap = specific libs + upstream CI proof.

## Decision

- Go: **Master platform, submission core = doctor + port + qemu + 1 proof port; full 7-module vision in text/roadmap.**
- Date locked: 12 Dec 2026. Owner: TBD. Next: code architecture (file-by-file), then Day-1 base proof.
- Still open: fresh-name check, SDP/QEMU today?, proof-library shortlist (oss.qnx.com check).
