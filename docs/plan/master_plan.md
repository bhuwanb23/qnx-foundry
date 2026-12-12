# QNX Foundry — Feature-Driven Master Plan

---

## PHASE 0 — Project Bootstrap & Infrastructure
> Get the project skeleton, tooling, and environment ready before any feature work begins.

- Set up the public GitHub repository with license and basic readme
- Set up the Rust workspace and all crate skeletons (empty, just names)
- Set up the C project skeleton for the compatibility library
- Set up the CI/CD pipeline (auto-build + auto-test on every push)
- Lock and verify all third-party dependencies compile cleanly
- Document the developer environment setup (what you need installed to work on this project)
- Add repo badges, contributing guide, and code of conduct

---

## PHASE 1 — Core Infrastructure & Shared Services
> Build the internal engine that every feature depends on. Nothing user-facing yet.

- Configuration system (how the tool reads/stores user settings)
- QNX compiler wrapper (how the tool invokes the QNX compiler internally)
- QEMU process manager (how the tool controls virtual machines internally)
- SSH/SCP remote executor (how the tool talks to running QNX instances)
- Git integration (how the tool clones, branches, commits, and generates patches)
- Report renderer (how the tool produces Markdown, HTML, and JSON output)

---

## PHASE 2 — `foundry doctor` (Environment Health Checker)
> First user-facing feature. Fast to build, high value for demos and judges.

- Check that QNX SDP 8.0 is properly installed on the host
- Check that all required environment variables are set correctly
- Check that the QNX compiler is accessible and working
- Check that QEMU is installed for both x86 and ARM targets
- Check that all required host tools are present (SSH, SCP, mkifs, etc.)
- Check disk space and network reachability to QNX license server
- Check that Rust QNX cross-compilation targets are installed
- Produce a colored checklist output with an overall READY / PARTIAL / NOT READY verdict
- Support JSON output mode for use inside CI pipelines

---

## PHASE 3 — `foundry scaffold` (Project Generator)
> Let developers instantly create new QNX projects with the right structure.

- Generate a basic QNX application project from a template
- Generate a QNX resource manager project from a template
- Generate a QNX background service project from a template
- Generate a Linux-to-QNX porting project scaffold from a template
- All generated projects must build with the QNX compiler out of the box
- Each generated project includes a QEMU boot script and a README

---

## PHASE 4 — `libqnxcompat` (Linux API Compatibility Library)
> The reusable C library that makes Linux software compile on QNX. This is a standalone deliverable and a key technical differentiator.

- Emulate Linux `epoll` API on top of QNX native I/O notification
- Emulate Linux `eventfd` API on top of QNX pipes
- Emulate Linux `timerfd` API on top of QNX native timers
- Emulate Linux `memfd_create` on top of QNX shared memory
- Emulate Linux `getrandom`, `accept4`, `pipe2`, `MSG_NOSIGNAL`
- Emulate Linux `sched_setaffinity` on top of QNX thread control
- Provide clean public headers so any project can include and use it
- Build as both a static library and a shared library targeting QNX 8.0

---

## PHASE 5 — `foundry port` (Automated Linux→QNX Porter) ⭐ STAR FEATURE
> The centerpiece of the entire platform. Automatically ports Linux C/C++ projects to QNX 8.0.

- Detect the build system of any given Linux project (CMake, Autotools, Meson, Make)
- Generate the correct QNX cross-compilation toolchain configuration automatically
- Attempt the first build and capture all compiler errors
- Match every compiler error against the 37-rule fix database
- Apply AST-aware source code patches (not regex — surgical tree-level edits)
- Support two fix strategies: patch mode (rewrite source) or shim mode (link against libqnxcompat)
- Automatically rebuild after each patch batch and iterate until success or timeout
- After a successful build, deploy to a running QEMU instance and run a smoke test
- Generate a full porting report (what was broken, what was fixed, how many iterations)
- Generate an upstream-ready git patch set and PR description so fixes can be contributed back
- Handle the full 37-rule database covering linker issues, missing headers, missing APIs, preprocessor defines, socket options, and build system misconfigurations

---

## PHASE 6 — `foundry migrate` (QNX 7.x → 8.0 Migration Scanner)
> Help existing QNX developers upgrade their codebase from QNX 7 to QNX 8.

- Scan an entire codebase for all known QNX 7→8 breaking changes
- Detect deprecated networking stack references (`io-pkt` → `io-sock`)
- Detect removed interrupt API usage (`InterruptAttach` → `InterruptAttachEvent`)
- Detect removed features: QNET, qtalk, legacy drivers, legacy audio
- Detect library ABI changes (libc version, procnto replacement)
- Detect slogger1 → slogger2 migration requirements
- Output a full migration report grouped by severity: 🔴 BREAKING / 🟡 WARNING / 🟢 INFO
- Include file locations, matched code, and suggested replacement for every finding

---

## PHASE 7 — `foundry analyze` (Static Analysis Tools)
> Two analysis tools targeting QNX-specific artifacts that no generic tool understands.

- **Buildfile Linter:** Parse and lint QNX image buildfiles, flag deprecated components, audit for missing security ability declarations, warn about missing required system services
- **Log Analyzer:** Parse slog2 log output, build a severity histogram, detect error burst events, produce a system health verdict (HEALTHY / DEGRADED / CRITICAL) with JSON output for CI

---

## PHASE 8 — `foundry qemu` (QEMU Lifecycle Manager)
> Give developers a simple interface to boot, use, and control QNX virtual machines.

- Boot a QNX 8.0 QEMU instance with one command (x86 or ARM)
- Deploy a compiled binary to the running instance
- Run a binary remotely and capture pass/fail + output
- Open an interactive shell into the running instance
- Check the status of any running instance
- Cleanly stop any running instance

---

## PHASE 9 — `foundry trace` (Tracelogger Integration)
> Lightweight QNX tracelogger wrapper — just enough to qualify for the QNX-specific tech bonus prize without competing in the saturated trace-analyzer lane.

- Capture a trace from a running QNX target for a configurable number of seconds
- Produce a quick summary of the captured trace (event counts, duration, top event types)
- Run a basic anomaly check and return NORMAL / WARNING / ANOMALY verdict

---

## PHASE 10 — `foundry dashboard` (Live TUI Dashboard)
> A beautiful, real-time terminal UI that ties all features together into one unified view.

- Live environment health panel (doctor status)
- Live QEMU instances panel (running VMs, their status, SSH port, uptime)
- Live port job panel (active porting job progress, iteration count, files patched)
- Live build results panel (last build: pass/fail, error count, duration)
- Keyboard-driven quick action bar (launch doctor, scaffold, port, quit — without leaving the dashboard)

---

## PHASE 11 — QNX Demo Workloads
> Real C programs that run on QNX 8.0 and are used in demos and testing.

- A minimal "Hello QNX 8.0" program using the slogger2 API
- A full resource manager demo (proving the scaffold resmgr template works end-to-end)
- A tracelogger workload program (generates events for the foundry trace demo)

---

## PHASE 12 — Integration Testing
> End-to-end tests that prove the whole system works together.

- Test `foundry doctor` with mocked environments (all pass, partial pass, all fail)
- Test `foundry scaffold` for all 4 templates (verify correct output structure)
- Test `foundry port` pipeline against a real broken Linux fixture project (verify all 37 rules fire and fix correctly)
- Test `foundry qemu` lifecycle (boot → deploy → test → stop)
- Build and maintain a fixture library (intentionally broken Linux project, sample buildfile, sample slog2 logs)

---

## PHASE 13 — Documentation
> Everything judges, users, and future contributors need to understand the project.

- **README** — Hero section, problem statement, feature overview, quick start, full command reference, architecture diagram, tech stack, build instructions
- **Architecture Doc** — How the whole system fits together, data flows, design decisions
- **Rules Database Doc** — All 37 rules explained with examples, how to add new rules
- **Codelab** ← *Best Codelab Bonus Prize* — Step-by-step tutorial: "Port spdlog to QNX 8.0 in 5 Minutes with QNX Foundry" (every step with expected output)

---

## PHASE 14 — Demo Video & Visual Assets
> The submission's face. Judges watch the video before reading anything else.

- Write a shot-by-shot script (3 minutes, all 8 features shown)
- Set up a clean, professional recording environment (font, theme, resolution)
- Record each segment (doctor → scaffold → qemu → port → dashboard → flash of remaining modules)
- Edit: add title card, module name captions, closing GitHub URL card
- Export and upload to YouTube
- Produce 3 short GIFs for the README (doctor output, port auto-fix loop, dashboard TUI)

---

## PHASE 15 — Devpost Submission
> The official entry. Submit early so the idea is locked in; code can keep improving after.

- Fill in all submission form fields (name, tagline, category, description)
- Select all applicable bonus prize categories (Best QNX-specific Tech, Best Codelab, Community Choice)
- Attach GitHub repo URL
- Attach YouTube demo video URL
- Attach Codelab URL
- Write the full project description (problem → solution → differentiators → impact → tech stack)
- Submit before **December 15, 2026 2:00 PM ET**

---

## PHASE 16 — Post-Submission Hardening
> Code keeps improving after the Dec 15 submit. Judges evaluate in January.

- Test the porter against 5+ real popular Linux libraries and fix any misfiring rules
- Validate the compatibility library on a real QNX 8.0 target or QEMU
- Polish the dashboard (smooth refresh, clean resize handling)
- Harden all edge cases (missing build system, project already QNX-compatible, macOS host)
- Performance tuning (port loop speed, migration scan speed, dashboard render speed)
- Final README polish, add more GIFs, improve quick start section

---

## PHASE 17 — Stretch Goals (Post-Judging)
> Future directions if the project gains traction.

- **Ported Library Registry** — A searchable database of pre-ported QNX 8.0 libraries with porting status and notes
- **Batch Porting Mode** — Port multiple repos from a list file, generate an aggregate report
- **VS Code Extension** — Wrap doctor, migrate, and analyze as VS Code commands with inline diagnostics
- **Community Rule Contributions** — Accept PRs for new fix rules with a versioned rules database
- **Standalone libqnxcompat Distribution** — Publish the compatibility library as an independently installable package

---

## Master Phase Summary

| Phase | Feature / Deliverable | Priority |
|-------|-----------------------|----------|
| 0 | Project Bootstrap & Infrastructure | 🔴 Must-have |
| 1 | Core Infrastructure & Shared Services | 🔴 Must-have |
| 2 | `foundry doctor` — Environment Checker | 🔴 Must-have |
| 3 | `foundry scaffold` — Project Generator | 🔴 Must-have |
| 4 | `libqnxcompat` — Compatibility Library | 🔴 Must-have |
| 5 | `foundry port` — Auto Linux→QNX Porter ⭐ | 🔴 Must-have |
| 6 | `foundry migrate` — QNX 7→8 Scanner | 🔴 Must-have |
| 7 | `foundry analyze` — Static Analysis Tools | 🟡 High value |
| 8 | `foundry qemu` — QEMU Manager | 🟡 High value |
| 9 | `foundry trace` — Tracelogger Wrapper | 🟡 Bonus prize |
| 10 | `foundry dashboard` — TUI Dashboard | 🟡 High value |
| 11 | QNX Demo Workloads | 🟡 High value |
| 12 | Integration Testing | 🟡 High value |
| 13 | Documentation + Codelab | 🔴 Must-have |
| 14 | Demo Video & Visual Assets | 🔴 Must-have |
| 15 | Devpost Submission | 🔴 **DEADLINE Dec 15** |
| 16 | Post-Submission Hardening | 🟢 Nice-to-have |
| 17 | Stretch Goals | 🟢 Future |

---

> **Critical path to Dec 15:** Phase 0 → 1 → 2 → 4 → 5 (core loop) → 13 (README + Codelab) → 15. Lock in the submission early. Everything else stacks on top during the judging window (Dec 15 → Jan 29).