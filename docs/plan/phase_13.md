# Phase 13 — Documentation

## Overview

Documentation is not a phase you do after the code is done. For QNX Foundry, documentation *is* part of the product — and in a hackathon context, it is the product as far as judges are concerned. A judge who cannot understand what QNX Foundry does in 30 seconds, follow the quick-start in 5 minutes, and appreciate the architecture in 15 minutes will not award the grand prize regardless of code quality. The codelab is specifically worth $3,500 on its own. This phase treats each document as a deliverable with the same design rigour applied to the software itself.

There are four distinct documents in this phase, each with a different primary audience and a different reading mode. The README is skimmed by everyone. The architecture document is read slowly by technical judges and future contributors. The rules database document is consulted as a reference. The codelab is *followed* step by step, with the reader at a terminal. These different reading modes demand completely different writing strategies, and each document is designed from that audience-first perspective.

---

## Sub-Phase 13.0 — Documentation System Design

### 13.0.1 — The Single Source of Truth Principle

All documentation lives in the repository root and in a `docs/` directory. No external wikis, no Notion pages, no Google Docs that go stale. Everything that describes the project is version-controlled alongside the code. This means every pull request that changes behaviour must also update the relevant documentation — the connection is structural, not aspirational.

The README is the entry point. It does not duplicate the architecture document or the rules database — it *links* to them. The architecture document does not duplicate the codelab — it links to it. The documents form a web with the README as the hub. A reader can start anywhere and navigate to depth without getting lost or finding contradictions.

### 13.0.2 — The Living Documentation Principle

Three elements of the documentation are auto-generated or semi-auto-generated and must never be manually maintained:

The **command reference table** in the README is generated from the CLI binary itself (`foundry --help` and each subcommand's `--help`), captured during the build process and embedded. This guarantees the command reference is never stale.

The **37-rule summary table** in the rules database document is generated from the rule database's machine-readable entries. The human narrative for each rule is hand-written, but the table of ID, name, severity, strategy, and category is computed.

The **fixture-to-rule coverage matrix** in the rules database document is generated from the integration test registry (Phase 12). This proves to any reader — including judges — that every rule is tested.

### 13.0.3 — Visual Language

All four documents use a consistent visual language:

**Callout boxes:** ℹ️ INFO for context, ⚠️ WARNING for gotchas, ✅ SUCCESS for confirmation of correct state, ❌ ERROR for expected failure states in tutorials.

**Terminal blocks:** All command examples use fenced code blocks with `bash` language tag. All expected output uses fenced code blocks with `text` language tag. No command and its output are mixed in the same block — they are always in separate adjacent blocks so readers can copy commands without accidentally copying output.

**Diagrams:** Mermaid diagrams (supported natively by GitHub's Markdown renderer) for architecture flows. ASCII art for structures where Mermaid would be over-engineered. No binary image assets for diagrams that can be text — this ensures the diagrams stay in sync when the system changes.

---

## Sub-Phase 13.1 — The README

The README is the first thing every judge, user, and potential contributor sees. It must accomplish six things in order: hook the reader in the first three lines, establish the problem's reality, prove the solution's scope in one glance, get a willing reader to a working state in under 10 minutes, provide a full command reference for reference-mode readers, and convey technical credibility without being overwhelming.

### 13.1.1 — Hero Section

The hero section occupies the top of the README before any horizontal rule or section break. It contains four elements:

**The name and tagline in large heading:** "QNX Foundry — The Missing Developer Platform for QNX 8.0." The tagline is not marketing language — it is an accurate description. It explicitly says "missing" because it is true: there is no equivalent tool and the community has said so explicitly.

**The badge row:** Six badges rendered inline — build status (CI), license (Apache 2.0), Rust edition, QNX SDP 8.0 target confirmation, Devpost hackathon badge, and category badge ("Developer Tooling & Host Tools"). Badges are purely signalling devices that communicate at a glance: this is maintained, it is open source, it targets the specific QNX version judges care about.

**The elevator pitch paragraph:** Exactly the 172-character elevator pitch: "The missing developer platform for QNX 8.0 — automated Linux→QNX porter, migration scanner, scaffold generator, QEMU manager, and live TUI dashboard in one unified CLI." One sentence. No jargon beyond what is already in the QNX community vocabulary.

**The GIF demo:** A single animated GIF showing the 30-second highlight reel: `foundry doctor` running its 39 checks, then `foundry port` running against a known project and completing successfully, then the dashboard appearing. The GIF loops. It communicates the entire product in silence. Judges who do not read will watch this GIF, and it must be impressive.

### 13.1.2 — Problem Statement Section

This section is titled "Why QNX Foundry Exists" and is intentionally written in a voice that sounds like it comes from the QNX developer community — because it does. The language is drawn directly from documented community pain, the BlackBerry 10-K, and John Wall's public statements:

The opening paragraph establishes the market reality: QNX SDP 8.0 is the baseline for all new design wins, the QNX Everywhere programme has 30,000+ non-commercial licenses and 100+ academic partnerships, and QNX is expanding from automotive into robotics, medical devices, and industrial automation. The ecosystem is growing.

The second paragraph names the friction: open-source software for QNX 8.0 is essentially non-existent. QNX 8.0 broke binary compatibility with every previous QNX version, removed QNET, removed shared IRQ via InterruptAttach, changed the networking stack from io-pkt to io-sock, and migrated the logging system from slogger1 to slogger2. 35+ documented Linux-isms silently break when porting. The Momentics IDE is "heavy and slow." QNX know-how is increasingly hard to acquire.

The third paragraph frames the consequence: a developer who wants to port a modern open-source library to QNX 8.0, scaffold a correct resource manager, verify a migration from QNX 7.x, or simply check whether their host environment is configured correctly has no unified tool to do any of this. They assemble a bespoke workflow from tribal knowledge, forum posts, and manual qcc invocations — every time, for every project.

The final paragraph is the pivot: "QNX Foundry is that tool."

### 13.1.3 — Feature Overview Section

A visual feature matrix — not a bulleted list, because lists feel like marketing. Instead: a two-column table where the left column names the capability and the right column is one sentence describing *what problem it solves*. Eight rows, one per module:

| Capability | What it solves |
|---|---|
| `foundry doctor` | 39-check environment validation — know whether your host is ready before you waste an hour on a configuration problem |
| `foundry scaffold` | Correct QNX 8.0 project templates — resmgr init sequence, slogger2 integration, message passing boilerplate, all verified to compile with qcc |
| `foundry port` | Automated Linux→QNX 8.0 porter — detects and fixes 37 categories of portability violations using AST-aware patching, generates upstream PR patches |
| `foundry migrate` | QNX 7.x→8.0 migration scanner — 59 patterns across 10 breaking-change categories, CI-ready exit codes, session-baseline watch mode |
| `foundry analyze` | Buildfile and log analyzer — catches unsafe capability declarations, service ordering errors, slog2 anomalies, and burst patterns |
| `foundry qemu` | QEMU lifecycle manager — boot, deploy, test, and stop QNX images with one command, manages ports and state automatically |
| `foundry trace` | Lightweight tracelogger integration — capture, summarize, and check QNX kernel traces from the host |
| `foundry dashboard` | Live TUI dashboard — all module outputs in one full-screen view, refreshes automatically |

Beneath the table, three callouts:

**Single binary, no runtime dependencies.** One static binary. Copy it to any Linux or macOS host with a QNX SDP. No Python, no Node, no JVM, no package manager.

**QNX 8.0 native.** Not retrofitted from an older version. Built specifically for QNX SDP 8.0's target tuples, build system, and API surface.

**CI-ready from day one.** Every module has `--format json` and structured exit codes. Drop any command into a GitHub Actions step and gate on its verdict.

### 13.1.4 — Quick Start Section

The quick start has three paths. A reader picks the one that matches their situation. Each path is a numbered list with expected terminal output shown after each command.

**Path 1 — "I want to check my QNX dev environment":**
1. Download the binary for your host platform (Linux x86_64, Linux aarch64, or macOS).
2. Run `foundry doctor`. Show expected output with the check groups and a READY verdict.
3. If PARTIAL or NOT READY, run `foundry doctor --fix` and follow the guidance.

**Path 2 — "I want to scaffold a new QNX 8.0 project":**
1. Run `foundry scaffold resmgr my-driver`. Show expected directory structure output.
2. Build with the QNX toolchain (CMake command shown with the QNX toolchain file path).
3. The binary should compile. Show expected qcc success output.

**Path 3 — "I want to port a Linux C/C++ library to QNX 8.0":**
1. `foundry doctor` to confirm environment.
2. `foundry port https://github.com/gabime/spdlog` — this is the headline example. Show the pipeline stages animating in terminal output.
3. Inspect the port report. Show a snippet of the JSON report with rules applied.
4. Apply the patches. Show the git apply command.

The quick start ends with a "Next steps" callout that links to the full command reference, the architecture document, and the codelab.

### 13.1.5 — Full Command Reference Section

This section is generated from the binary's help output but formatted for human reading — not the raw `--help` dump. It is organised as a collapsible section (GitHub's `<details>` / `<summary>` HTML tags work in Markdown) so it doesn't overwhelm the README on first scroll but is available inline without navigating away.

Each command and subcommand has:
- **Syntax:** The exact invocation pattern with angle-bracket placeholders for required arguments and bracket placeholders for optional ones.
- **Purpose:** One sentence.
- **Key flags:** A table of the most important flags with descriptions. Not every flag — just the ones a first-time user needs to know.
- **Exit codes:** A small table mapping exit code numbers to their meanings. This is critical for CI users.
- **Example invocation:** One realistic example with expected output summarised in prose (not full output — that would bloat the README).

The command reference covers all 8 modules plus the top-level `foundry --version` and `foundry --help` meta-commands.

### 13.1.6 — Architecture Diagram Section

A single Mermaid diagram showing the high-level relationship between all 8 modules, the shared infrastructure layer (Core Infrastructure from Phase 1), libqnxcompat, the fixture library, and the QEMU state management system. The diagram uses the left-to-right orientation (`graph LR`) so it reads naturally in a wide browser window.

The diagram is immediately followed by a one-paragraph prose summary: "All modules share a common CLI entry point and configuration layer. `foundry port` is the most complex module and coordinates with `foundry qemu` for the deployment and smoke-test stages of the porting pipeline. `foundry dashboard` reads state files produced by other modules — it has no unique data sources of its own. `libqnxcompat` is a C library compiled by the host QNX toolchain and linked into projects being ported; it is not linked into the Foundry binary itself."

### 13.1.7 — Tech Stack Section

A clean three-column table: Technology | Role | Why chosen.

The "Why chosen" column is the value-add. It does not say "because it's good." It says things like:

- Rust + tree-sitter: "AST-accurate C/C++ patching without writing a custom parser. 3–16x faster than hand-written parsers with 100% error recovery — critical when processing compiler errors from partially-broken source."
- Ratatui: "Sub-millisecond render times, 30–40% lower memory footprint than comparable TUI frameworks, production-proven in tools like `gitui` and `bottom`."
- tokio: "Async runtime for the dashboard's four independent poller tasks and for the port pipeline's concurrent error/fix loop."
- libgit2 via git2: "Programmatic git operations — shallow clone, branch creation, commit-per-iteration — without spawning subprocess git."

This section demonstrates that every technology choice was deliberate and evidence-based, not default.

### 13.1.8 — Build Instructions Section

Two tracks:

**Track A — Use the pre-built binary:** Download URL pattern, checksum verification step, make-executable step. Three OS variants (Linux x86_64, Linux aarch64, macOS arm64). No build step. This is the path for users and judges who just want the tool.

**Track B — Build from source:** Prerequisites listed (Rust stable, C toolchain for libqnxcompat, QNX SDP 8.0 for Tier 2 build targets). The build process: clone → `cargo build --release` for the Foundry binary → optional: build libqnxcompat with `make -C libqnxcompat` using qcc. Expected output from each step. Time estimate (Rust workspace build: approximately 2–4 minutes cold, under 30 seconds warm).

A special note on the QNX SDP requirement: "The Foundry binary itself builds and runs on any host without QNX SDP. The QNX SDP is only required when you want to compile the generated scaffold projects or verify that ported code compiles."

### 13.1.9 — Contributing Section

A short section (the full contributing guide is a separate document, linked from here) with four bullets: how to run the offline test suite, how to add a new port rule (links to the rules database document), how to report a bug, and how to request a new scaffold template. GitHub issue templates are referenced for bug reports.

### 13.1.10 — License and Acknowledgements

Apache 2.0 license statement. Acknowledgements of key Rust ecosystem crates with links to their repositories. QNX trademark notice. Hackathon disclosure.

---

## Sub-Phase 13.2 — Architecture Document

The architecture document (`docs/ARCHITECTURE.md`) is the technical deep-dive. Its primary audience is judges who want to understand *how* the system works at a level beyond the README, and future contributors who need to modify or extend specific modules. It assumes the reader has read the README and understands what QNX Foundry does. It explains *how* it does it.

### 13.2.1 — Document Structure

The architecture document has seven major sections:

1. System Overview — the 50,000-foot view
2. Component Breakdown — each module's internal design
3. Data Flow Diagrams — how data moves through the system end-to-end
4. Cross-Cutting Concerns — configuration, logging, error handling, output formats
5. Key Design Decisions — the decisions that shaped the architecture, with rationale
6. Extension Points — how to add new rules, templates, patterns, checks
7. Known Limitations and Future Work — honest about what's not solved

### 13.2.2 — System Overview Section

Opens with the fundamental architectural statement: QNX Foundry is a Cargo workspace of six Rust crates plus one C library. The workspace is structured so the CLI binary crate (`foundry`) is thin — it parses arguments and delegates to the module crates. Each module crate can be used as a library by other tools. This is not a monolith with a CLI skin; it is a library collection that happens to have a CLI entrypoint.

The overview section includes the highest-level Mermaid diagram showing: the binary's entry point → config resolution → module dispatch → module-specific logic → shared output layer → stdout/stderr/state files. This diagram establishes the mental model every subsequent section builds on.

The overview also explains the offline-first architecture principle: every module that can operate without a live QNX system does so. `foundry port` does not require QEMU to patch source files. `foundry migrate` does not require qcc to scan for patterns. `foundry analyze` does not require a running QNX instance to analyze a buildfile. QEMU and QNX SDP are only required when the task genuinely demands them (compilation verification, trace capture, smoke testing). This principle drives the tier model in the integration test suite.

### 13.2.3 — Component Breakdown Section

For each of the 8 modules, one sub-section with four consistent sub-headings:

**Responsibility:** What this module owns and what it explicitly does not own.

**Internal Architecture:** The key internal structures, algorithms, and decision points. For `foundry port`, this covers the 12-stage pipeline with the convergence engine and AST patcher. For `foundry doctor`, this covers the three-layer parallel execution model. For `foundry dashboard`, this covers the render loop + 4 background poller architecture with mpsc channels.

**State Produced:** What this module writes to disk that other modules or tools can read. `foundry port` writes job state files. `foundry qemu` writes instance state files. `foundry doctor` writes nothing — it is stateless. This sub-heading makes the data contracts between modules explicit.

**Configuration Surface:** Which configuration keys this module reads from the 4-layer config system (defaults → TOML → env vars → CLI flags).

For `libqnxcompat`, a dedicated sub-section covers the six modules (epoll, eventfd, timerfd, memfd_create, misc, sched_compat), the dual static/shared output, and the transparent Linux header passthrough mechanism. The sub-section specifically explains the most technically interesting shim — the timerfd bridge — because it involves a dedicated per-timerfd background thread, QNX timer_create with pulse delivery, and a pipe as the pollable file descriptor. This is the kind of QNX-specific implementation detail that judges awarding the "Best QNX-specific Tech" prize want to see documented.

### 13.2.4 — Data Flow Diagrams Section

Three end-to-end data flow scenarios shown as Mermaid sequence diagrams:

**Flow 1 — Porting Pipeline:** From `foundry port <URL>` invocation through git clone → build system detection → initial build → error parsing → rule matching → AST patching → rebuild loop → convergence check → QEMU deploy → smoke test → report generation → patch output. Each step in the sequence diagram labels what data is passed (e.g., "raw compiler stderr text" → error parser, "parsed error records" → rule matcher, "selected rules with targets" → AST patcher).

**Flow 2 — Dashboard Data Flow:** From state file writes (produced by port, qemu, doctor, build system) through the four background poller tasks → mpsc channel → render loop → Ratatui backend → terminal screen buffer. The sequence diagram shows the temporal relationship: state files are written by external processes, pollers read them on configurable intervals, the render loop reads from channels on each tick, the dirty flag prevents redundant renders.

**Flow 3 — QEMU Lifecycle:** From `foundry qemu boot` through process spawn → SSH polling loop → state file update → `foundry qemu deploy` → SCP transfer → `foundry qemu test` → remote execution → verdict → `foundry qemu stop` → QMP powerdown → SIGTERM escalation → SIGKILL escalation → state file cleanup.

### 13.2.5 — Cross-Cutting Concerns Section

**Configuration system:** The 4-layer model with explicit precedence order and an example showing how the same key (e.g., QEMU SSH timeout) resolves differently at each layer. The TOML configuration schema is documented with every key, its type, its default, and which module reads it.

**Logging and tracing:** The `tracing` + `tracing-subscriber` pipeline. `RUST_LOG` environment variable controls verbosity. At default verbosity, only user-facing output appears on stdout/stderr. At `debug` or `trace` verbosity, internal pipeline decisions are logged (rule matches, patcher decisions, convergence engine decisions). Logging is specifically designed so that a user who hits a confusing result can re-run with `RUST_LOG=debug` and understand exactly why the system made the choices it made.

**Error handling strategy:** `anyhow` for user-facing errors (descriptive, context-chained), `thiserror` for library-level errors (typed, matchable by callers). The rule: errors that reach the user always have a human-readable message explaining what went wrong and what to do about it. Cryptic error messages (e.g., "IO error: Broken pipe") that give the user no actionable information are treated as bugs.

**Output format system:** The shared report data model. Every module that produces a report (doctor, port, migrate, analyze, trace) populates the same abstract report structure — findings list, verdict, metadata, summary statistics — and passes it to the output renderer. The renderer has four paths: terminal (colored, human-readable), Markdown (for saving to disk), HTML (for embedding in documentation), JSON (for CI tooling). Adding a new module means implementing the report-population logic; the rendering is free.

### 13.2.6 — Key Design Decisions Section

Ten numbered design decisions, each with the structure: **Decision** (what was decided), **Context** (what alternatives were considered), **Rationale** (why this decision was made), **Consequences** (what the decision makes easy and what it makes hard).

**Decision 1 — Single static binary distribution:** Every dependency compiled in. No runtime shared library dependencies. No package manager. Consequence: binary is large (~15–20 MB). Mitigation: stripped release binary with LTO. Benefit: zero installation friction for QNX developers who are already managing complex toolchain setups.

**Decision 2 — tree-sitter for C/C++ parsing (not regex):** Every source-level transformation goes through tree-sitter. Regex is only used for log parsing and simple line-level detection where structure doesn't matter. Consequence: tree-sitter grammar must be a dependency, adding to build complexity. Benefit: the patcher never corrupts valid code, correctly handles macros, multiline constructs, and string literals that contain keywords.

**Decision 3 — libgit2 over subprocess git:** All git operations go through the `git2` crate (libgit2 bindings). No `std::process::Command` git invocations. Consequence: git operations are more complex to implement. Benefit: the port pipeline can perform atomic branch creation and commit-per-iteration without depending on git being installed on the host, and git state is fully inspectable without parsing text output.

**Decision 4 — State files over in-process state:** Module state (QEMU instance state, port job state, build results) is persisted to JSON files in the XDG state directory, not held in process memory. The dashboard reads these files; it does not share memory with other modules. Consequence: modules can be run independently and their state is always observable. Benefit: the dashboard works even if other modules are running in a different terminal or a different shell session.

**Decision 5 — Ratatui over other TUI frameworks:** Chosen over Cursive and Bubbletea-equivalent Rust frameworks for sub-millisecond render times and 30–40% lower memory footprint. Consequence: Ratatui's immediate-mode API requires explicit state management (the application state struct must be maintained separately). Benefit: the render loop never blocks, and the differential rendering ensures the terminal is updated only when content changes.

**Decision 6 — The convergence engine's regression detection threshold (2×):** If a fix attempt introduces more than 2× as many new errors as it fixed, the patch is reverted. This threshold is not arbitrary — it was chosen to allow fixes that necessarily break compilation temporarily (e.g., removing `-lpthread` causes undefined-reference errors that a subsequent rule will fix) while rejecting fixes that clearly made things worse.

**Decision 7 — The 4-tier test model:** Tests are classified by dependency tier and skipped (not failed) when their tier's dependencies are absent. Consequence: CI on a machine without QNX SDP silently skips Tier 2 tests. Benefit: every contributor gets meaningful test feedback regardless of their host setup. The alternative (failing tests when QNX SDP is absent) would make the test suite useless for the majority of contributors.

**Decision 8 — Rust for the host binary, C for the QNX library:** The Foundry binary runs on the host (Linux, macOS). The libqnxcompat library runs on the QNX target. These are fundamentally different environments. Rust's QNX cross-compilation support is excellent for host-to-target builds, but the QNX community has decades of C toolchain expertise. libqnxcompat in C is more accessible to QNX developers who may want to contribute fixes.

**Decision 9 — Offline-first module design:** Every module that can operate without live QNX infrastructure does so. This was a conscious reaction to the QNX developer pain point: developer machines often don't have QEMU set up, often don't have a bootable QNX image available, and sometimes don't even have the full SDP installed (QNX Everywhere non-commercial users). Tools that require the full stack just to run a scan or generate a scaffold are hostile to exactly the developers they're meant to help.

**Decision 10 — Explicit QNX 8.0 targeting (not 7.x compatibility):** The rule database, scaffold templates, migrate patterns, and all documentation target QNX SDP 8.0 specifically. QNX 7.x support is not a goal. Consequence: some users on 7.x cannot use the tool at full capability. Rationale: all new design wins use SDP 8.0, the QNX Everywhere programme distributes 8.0, and the most significant pain points (io-pkt→io-sock, slogger1→slogger2, etc.) are specifically 7.x→8.0 migration pain. Building for the future, not the past.

### 13.2.7 — Extension Points Section

This section is specifically for contributors who want to add new functionality. It documents four extension points:

**Adding a new port rule:** The rule database entry structure, the error fingerprint pattern format, the fix strategy options (patch vs. shim), the patcher callback registration mechanism, and the fixture update requirement. Step-by-step walkthrough of everything needed to get a new rule from idea to tested. Cross-references the rules database document for the full rule anatomy.

**Adding a new scaffold template:** The Tera template structure, the required manifest fields (template name, description, variables, post-generation steps), the interactive wizard integration point, and the structural verification test requirement.

**Adding a new migrate pattern:** The pattern ID format, the dual-engine registration (regex engine and tree-sitter engine), the category assignment, the severity classification, the effort weight, and the fixture update requirement.

**Adding a new analyze rule:** Which rule category it belongs to (DEP/SEC/SVC/STR/BP for buildfile; severity classification for log analysis), the detection function signature, the finding structure, and the verdict impact calculation.

### 13.2.8 — Known Limitations Section

Honest documentation of what QNX Foundry does not solve. This builds credibility — a tool that claims to solve everything is suspicious. Four documented limitations:

1. **QNX driver development is out of scope.** The DDK requires deep kernel/driver expertise that is not encoded in the rule database. `foundry port` will correctly identify missing Linux kernel headers and add them to the ignore list, but it will not generate correct QNX driver skeleton code.

2. **The convergence engine cannot solve transitive dependency cycles.** If Project A depends on Library B, and porting A requires porting B, the porter handles A's direct violations but does not recursively port B. The report will identify unresolved symbols from B and recommend porting B first.

3. **libqnxcompat's epoll emulation is not a perfect Linux epoll clone.** Edge-triggered semantics are approximated via last-seen-state tracking. Applications that rely on specific Linux epoll edge-case behaviour (level-trigger with `EPOLLONESHOT` combined with fork()) may not work correctly.

4. **The dashboard requires a minimum 80×24 terminal.** On smaller terminals it displays an error message. Modern terminals almost always meet this requirement, but SSH sessions with restricted terminal sizes may not.

---

## Sub-Phase 13.3 — Rules Database Document

The rules database document (`docs/RULES.md`) is the reference manual for the 37 portability rules. It has two audiences: users who want to understand what the porter is doing and why, and contributors who want to add new rules. It is organised so that reference-mode reading (looking up a specific rule) and sequential reading (understanding the full scope of the problem) both work.

### 13.3.1 — Introduction Section

The introduction explains the anatomy of a rule, the two fix strategies, the priority system, and the coverage guarantee.

**Anatomy of a rule:** Each rule has eight fields:
- **Rule ID:** A unique identifier in format `QNX-PORT-NNN` (e.g., `QNX-PORT-001`).
- **Name:** Short human-readable name (e.g., "Add `-lsocket` linker flag").
- **Category:** One of: Linker, Header, API, Define, BuildSystem.
- **Severity:** BLOCKING (compilation fails without this fix) or ADVISORY (compilation may succeed but behaviour is wrong).
- **Fix Strategy:** `patch` (modify source or build files via AST rewriter) or `shim` (add libqnxcompat to the link line and include path).
- **Detection Pattern:** How the rule identifies its target — either a compiler error fingerprint pattern or a build system pattern.
- **Fix Description:** What the patcher does when this rule fires.
- **Test Coverage:** Which integration test fixture exercises this rule.

**Two fix strategies:** The document explains the philosophical distinction. `patch` strategy means the QNX-ported code no longer contains the Linux-specific construct at all — the fix is native QNX. `shim` strategy means the Linux-specific construct is preserved but redirected to a QNX-compatible implementation in libqnxcompat. `patch` is preferred where possible (produces cleaner upstream-merge-able code). `shim` is used where the Linux construct has no direct QNX equivalent and a source-level transformation would be too invasive.

**Priority system:** Rules are executed in priority order because some fixes are prerequisites for others. Linker flag rules have the highest priority (must fire first to unblock the linker stage). Header guards have the next highest priority (fixing a missing header unblocks all downstream "undeclared identifier" cascade errors). Call-site replacements have the lowest priority (should only fire after their prerequisite headers are in place).

### 13.3.2 — Rule Categories

The rules are grouped into 5 categories, each with its own section:

**Category 1 — Linker Rules (Rules 1–3):**

Rule 1 — Add `-lsocket`: On QNX 8.0, socket functions are in `libsocket`, not `libc`. Any project that calls socket(), connect(), bind(), listen(), accept(), send(), recv(), or any getaddrinfo-family function and does not explicitly link `-lsocket` will fail at link time with undefined references. This is the single most common porting error. The fix injects `-lsocket` into CMake target_link_libraries calls, Meson link_with entries, and Autotools LDFLAGS.

Rule 2A — Remove `-lpthread`: On QNX 8.0, POSIX threads are part of the core libc. `-lpthread` is not a valid library. Its presence on the linker command line causes a linker error. Automatic removal from all build system invocations.

Rule 2B — Remove `-lrt`: Same situation. POSIX real-time extensions are in core libc on QNX 8.0.

Rule 2C — Remove `-ldl`: Dynamic loading is handled differently on QNX. `libdl` as a Linux-style standalone library does not exist. Projects that use `dlopen`/`dlsym` need QNX-specific adjustment (documented as an advisory, not a blocking autofix).

For each rule, a "Before / After" block shows the specific build system construct before the fix and after the fix. This is the most readable format for this kind of transformation documentation.

**Category 2 — Header Rules (Rules 3–10):**

For each of the eight Linux-specific headers (epoll, eventfd, timerfd, signalfd, memfd, prctl, sendfile, futex), the rule document explains:
- Why the header exists on Linux (what kernel feature it exposes)
- Why it doesn't exist on QNX 8.0 (what QNX does differently)
- What the fix does (guard the include with `#ifndef __QNX__`, provide a `libqnxcompat` alternative include, or replace with the QNX-native mechanism)
- A concrete example of the before-and-after source transformation

Rule 3 (epoll) gets the most extensive treatment because epoll is used extensively in modern C/C++ networking code and the libqnxcompat epoll shim is architecturally interesting. The document explains that QNX 8.0's native mechanism for I/O event notification is ionotify, that building a compliant epoll surface on top of ionotify requires maintaining an interest list and tracking last-seen event state for edge-triggered semantics, and that the shim supports all three epoll modes (level-triggered, edge-triggered, and EPOLLONESHOT) with known limitations documented inline.

**Category 3 — API Rules (Rules 11–17):**

For each missing API (getrandom, sched_setaffinity, accept4, pipe2, SOCK_NONBLOCK, SOCK_CLOEXEC, MSG_NOSIGNAL), the rule document follows the same structure as the header rules. The API rules are interesting because some of them are `patch` strategy (MSG_NOSIGNAL is replaced with per-thread signal masking at the call site, which is a source transformation) and some are `shim` strategy (getrandom is wrapped by a libqnxcompat function that reads from `/dev/urandom`).

**Category 4 — Define Rules (Rules 18–22):**

Socket options that may not exist on QNX (TCP_FASTOPEN, TCP_INFO, SO_REUSEPORT): the fix wraps usage in `#ifdef TCP_FASTOPEN` guards. The document explains why a guard is preferred over a shim here — these socket options are performance optimizations, not correctness requirements. Code that guards against their absence will simply run without the optimization.

The `_GNU_SOURCE` / `_QNX_SOURCE` rule (Rule 21): Projects that define `_GNU_SOURCE` to unlock GNU extensions may inadvertently suppress QNX-specific API visibility. The fix adds `_QNX_SOURCE` and optionally removes `_GNU_SOURCE` depending on what it was actually enabling.

The missing `__QNX__` guard rule (Rule 22): Projects that make Linux-specific assumptions without guarding them. The fix is advisory — the porter identifies the locations but does not auto-patch, since determining what the QNX-specific alternative should be is project-specific.

**Category 5 — Build System Rules (Rules 23–37):**

The build system rules are the most heterogeneous category. They cover:
- CMake-specific rules (CMAKE_SYSTEM_NAME injection, pkg-config flag stripping)
- General patterns (linux/*.h header guards, elf.h, malloc.h, features.h, execinfo.h, sys/inotify.h)
- Miscellaneous API patterns (getauxval, madvise MADV_HUGEPAGE, CLOCK_MONOTONIC_RAW, pthread_setname_np 2-arg Linux signature, O_TMPFILE)

For each rule, the before/after format shows the exact construct being transformed.

### 13.3.3 — Adding a New Rule: Step-by-Step Guide

A walkthrough of everything required to add a new rule from scratch. The steps are:

1. Assign a Rule ID (next available number in the sequence).
2. Determine the detection pattern: what does qcc emit when this violation is encountered? Provide the exact error message format including variadic parts.
3. Determine the fix strategy: patch or shim? If shim, which libqnxcompat module does it belong to or should be created for it?
4. Implement the detection: add the error fingerprint pattern to the detection pattern set.
5. Implement the fix: for `patch` strategy, implement the AST transformation; for `shim` strategy, implement the libqnxcompat function and register the include path substitution.
6. Update the fixture: add a violation of this exact type to the fixture project, in the appropriate source file, with a comment referencing the new rule ID.
7. Add a test: add a Tier 0 unit test for the detection and a Tier 0 unit test for the fix transformation.
8. Update this document: add the rule to its category section with the full before/after example and the fixture reference.

### 13.3.4 — Rule Coverage Matrix

The final section of the rules database document is the coverage matrix — a table mapping every Rule ID to its integration test ID, the fixture file and location where the violation is planted, and the current status (TESTED, PENDING, UNTESTED). Generated from the test registry. Any rule with status UNTESTED is a documentation bug and a test gap simultaneously.

---

## Sub-Phase 13.4 — The Codelab: "Port spdlog to QNX 8.0 in 5 Minutes with QNX Foundry"

The codelab (`docs/CODELAB.md`) is competing for the Best Codelab Bonus Prize ($3,500). It is not documentation about the tool — it is a tutorial that *uses* the tool to accomplish a real, impressive, verifiable goal. The goal is porting `spdlog` — one of the most widely-used C++ logging libraries, with 20,000+ GitHub stars — to QNX 8.0.

spdlog was chosen deliberately:
- It is real, widely recognised, and genuinely used in production systems.
- It has real Linux-specific dependencies (epoll for async file sinks, thread naming, POSIX-specific compile flags) that trigger real rules.
- It has a CMake-based build system (the most common case).
- Porting it successfully demonstrates that the tool produces usable results on a real project, not just a synthetic fixture.
- The result (spdlog running on QNX 8.0) is genuinely useful to the QNX community and is a compelling demo artefact.

The codelab is structured as a series of numbered steps, each with:
- A **goal** callout at the start of each major section explaining what the step achieves.
- The **exact command** to run.
- The **expected output** shown verbatim (or with well-marked elisions where output is long).
- A **what just happened** explanation after the output, explaining what the tool did internally.
- A ⚠️ callout for any step where something might go differently and what to do.

### 13.4.1 — Codelab Prerequisites Section

Clearly lists what the reader needs before starting:
- QNX SDP 8.0 installed with `QNX_HOST` and `QNX_TARGET` set.
- QNX Foundry binary installed (link to quick-start in README).
- A QNX 8.0 bootable image for QEMU (notes that the QNX Everywhere non-commercial license includes one).
- QEMU installed (`qemu-system-x86_64` or `qemu-system-aarch64`).
- Internet access to clone the spdlog repository.

A ℹ️ callout: "If you don't have a bootable QNX image, you can still follow Steps 1–5. Step 6 (running on QNX) requires QEMU with a QNX image."

Time estimate: "5 minutes if your environment is set up. First-time setup (SDP installation, Rust QNX targets) takes longer — see the README quick start for setup guidance."

### 13.4.2 — Step 1: Verify Your Environment

```bash
foundry doctor
```

**Expected output shown:** The 39-check output with all checks passing and the READY verdict in green. The "what just happened" explanation covers the 9 check categories and notes that the parallel execution model completes all checks in under 3 seconds.

If the output shows PARTIAL or NOT READY, a ⚠️ callout links to the doctor's `--fix` flag and the README's setup section.

### 13.4.3 — Step 2: Boot a QNX 8.0 Instance

```bash
foundry qemu boot --name spdlog-demo --image /path/to/qnx800.ifs
```

**Expected output shown:** The boot sequence — QEMU starting, SSH polling with the exponential backoff visible in the output ("Waiting for SSH... 1s... 2s... 4s... Ready."), the final "Instance spdlog-demo is running on port 10022" message.

**What just happened:** Covers the ELF/IFS magic byte architecture detection, the port allocation algorithm (test-bind-then-release), the state file creation, the KVM detection, and the specific QEMU flags used for x86_64 (`-machine q35 -cpu max`).

### 13.4.4 — Step 3: Port spdlog

This is the centrepiece step. One command.

```bash
foundry port https://github.com/gabime/spdlog --qemu-instance spdlog-demo
```

**Expected output shown:** The 12-stage pipeline animating in the terminal. The output is carefully documented at each stage:

*Stage 1 — Input Validation:* "✅ Repository URL validated"

*Stage 2 — Clone:* "⟳ Cloning gabime/spdlog (depth=1)... ✅ Cloned to /tmp/foundry-port-XXXXXX"

*Stage 3 — Build System Detection:* "✅ Build system detected: CMake (confidence: 0.97)" — the confidence scoring is visible.

*Stage 4 — Toolchain Config Generation:* "✅ QNX 8.0 toolchain file generated (target: x86_64-pc-nto-qnx800)"

*Stage 5 — Initial Build:* "⟳ Running initial build..." then a progress indicator showing compiler invocations, then "❌ Build failed: 7 errors, 2 warnings". This failure is expected and correct — the spdlog source has Linux-specific constructs that don't compile on QNX.

*Stage 6 — Error Parsing:* "⟳ Parsing 7 errors..." then the parsed error records with locations shown.

*Stage 7 — Rule Matching:* The specific rules that fire for spdlog are shown. For spdlog, the expected rules are: `QNX-PORT-001` (add `-lsocket`), `QNX-PORT-002A` (remove `-lpthread`), `QNX-PORT-021` (_GNU_SOURCE), and several header guards. The exact rules depend on the spdlog version — the codelab uses a specific tagged version to guarantee reproducibility.

*Stage 8 — AST Patcher:* "⟳ Applying 4 fixes..." then each fix logged: "QNX-PORT-001: injecting -lsocket into CMakeLists.txt", "QNX-PORT-002A: removing -lpthread from CMakeLists.txt", etc.

*Stage 9 — Rebuild + Convergence Check:* "⟳ Rebuilding..." then "✅ Build succeeded" on the first or second iteration. If a second iteration is needed, the convergence loop is visible.

*Stage 10 — QEMU Deploy:* "⟳ Deploying spdlog test binary to spdlog-demo..." then SCP progress, then "✅ Deployed"

*Stage 11 — Smoke Test:* "⟳ Running smoke test on QNX 8.0..." then the binary executes, then "✅ Smoke test: PASS (exit code 0)"

*Stage 12 — Report + Patch Generation:* "✅ Port report written" and "✅ Git patch set generated (3 commits)"

Final output: the porting report summary showing "Rules applied: 4", "Iterations: 2", "Total elapsed: 2m 34s", "Verdict: PORTED".

**What just happened:** A multi-paragraph explanation covering the 12 stages, the AST-aware patching (why tree-sitter instead of sed), the convergence engine, and the QEMU smoke test. This is the richest "what just happened" in the codelab because the porting pipeline is the most complex operation.

### 13.4.5 — Step 4: Inspect the Port Report

```bash
foundry port --show-report spdlog-demo
```

or navigate to the generated report file (Markdown format).

**Expected output shown:** The Markdown port report rendered in the terminal. Sections highlighted:
- Summary box showing 4 rules applied, 0 remaining errors, 2 iterations.
- Rules Applied table with one row per rule: ID, description, strategy (patch/shim), files affected.
- libqnxcompat Guidance section (empty for spdlog, since all fixes used `patch` strategy).
- Upstream PR Description section — a pre-written PR title and body ready to submit to the spdlog GitHub repository.

**What just happened:** Explains the four report formats (terminal/Markdown/HTML/JSON) and their use cases. Notes that the upstream PR description is generated automatically and is designed to explain the QNX-specific changes to the spdlog maintainers in terms they will understand.

### 13.4.6 — Step 5: Apply the Patches

```bash
cd /tmp/foundry-port-XXXXXX
git log --oneline
```

**Expected output shown:** The git log with commit-per-iteration structure. The first commit is the initial clone state. Subsequent commits are labelled `[qnx-port] Iteration 1: applied QNX-PORT-001, QNX-PORT-002A, QNX-PORT-021` etc.

```bash
git format-patch HEAD~2 -o ~/spdlog-qnx-patches/
```

**Expected output:** Two `.patch` files listed.

**What just happened:** Explains the libgit2 integration, the shallow-clone-then-commit-per-iteration strategy, and how the generated patches can be submitted upstream to the spdlog project.

### 13.4.7 — Step 6: Verify on QNX 8.0

```bash
foundry qemu shell spdlog-demo
```

**Expected output:** The SSH session opens. The shell prompt is now a QNX shell.

Inside the QNX shell (commands shown in a differently styled block to indicate they run on the target, not the host):

```
# ls /tmp/foundry-smoke-test/
# ./spdlog-test
```

**Expected output:** spdlog logging output on the QNX console, demonstrating that the ported library actually runs. The spdlog test program (produced by the scaffold's smoke test integration) logs a few messages at different severity levels and exits 0.

Exit the shell. Back on the host:

```bash
foundry qemu stop spdlog-demo
```

**Expected output:** The graceful shutdown sequence — QMP powerdown, QEMU process exits, state file updated.

### 13.4.8 — Step 7: Contribute Back

This step does not have a command — it explains what to do next. Three action items:

1. **Submit the patches to the spdlog project:** Link to the generated PR description. Explains the value: spdlog with native QNX 8.0 support benefits the entire QNX community and aligns with QNX's stated goal of incorporating QNX support into popular open-source projects (citing John Wall's public statement).

2. **Share the port report:** The HTML report from `--report html` is a shareable artefact. Post it in the QNX developer forums, QNX GitHub discussions, or the QNX Foundry GitHub repository.

3. **Automate in CI:** The JSON report and structured exit codes mean the porting pipeline can run in GitHub Actions. A one-step CI example shows how to gate on `foundry port`'s exit code to ensure new library dependencies are QNX-portable before merging.

### 13.4.9 — Codelab Appendix: What if Something Goes Wrong?

A troubleshooting section at the end of the codelab covering the most common failure modes:

**"Build failed with errors the porter didn't fix":** spdlog may have updated its codebase since this codelab was written. Check the port report's "Remaining Issues" section. If the unresolved errors are genuinely new patterns, file an issue in the QNX Foundry repository with the error output — it may be a missing rule.

**"QEMU boot times out":** Common causes: QNX image not found at the specified path, QEMU not installed or wrong version, KVM not available (the boot will succeed without KVM but take longer — increase the timeout with `--ssh-timeout 120`).

**"Smoke test returned FAIL":** The ported binary ran on QNX but exited non-zero. Check the smoke test output in the port report. Run `foundry qemu shell` to SSH into the instance and manually run the binary to see its output.

**"I don't have a QNX image":** The QNX Everywhere programme provides non-commercial licenses that include a QNX SDP and reference images. Link to the QNX Everywhere enrollment page.

---

## Sub-Phase 13.5 — Supplementary Documentation

### 13.5.1 — Contributing Guide

A `CONTRIBUTING.md` covering: development environment setup, how to run the test suite (Tier 0 and Tier 1 offline, Tier 2/3 online), the branch naming convention, the PR process (description template, test requirement, documentation update requirement), and the code of conduct reference.

### 13.5.2 — Changelog

A `CHANGELOG.md` following the Keep a Changelog format. For the initial hackathon submission, one entry: `[1.0.0-hackathon] - 2026-12-15` with sections Added (all 8 modules listed), Changed (empty), Fixed (empty), Known Issues (the four documented limitations from the architecture document).

### 13.5.3 — libqnxcompat Documentation

A `libqnxcompat/README.md` specifically for QNX developers who want to use or contribute to the compat library. Covers: the six modules, the include path setup (how to point a project at the compat headers), the build process (compiled with qcc, produces both static and shared outputs), and the known semantic differences from Linux behaviour (edge-triggered epoll, timerfd resolution, etc.). Written in the voice of a QNX developer talking to another QNX developer — no explaining what QNX is, no explaining what ionotify is.

---

## Definition of Done

Phase 13 is complete when all of the following are true:

1. **README is complete and accurate:** All nine sections (hero, problem statement, feature overview, quick start, command reference, architecture diagram, tech stack, build instructions, contributing) are written, reviewed, and free of inconsistencies with the implemented system. The GIF demo is recorded, compressed to under 5 MB, and embedded. The command reference is generated from the binary's actual help output. All links are functional.

2. **Architecture document is complete:** All seven sections are written. The three Mermaid data flow diagrams render correctly on GitHub. The 10 design decisions are documented with rationale and consequences. The four extension point walkthroughs are actionable — a contributor who reads the "adding a new rule" section can follow it without asking for help. The four known limitations are documented honestly.

3. **Rules database document is complete:** All 37 rules are documented with IDs, categories, severities, fix strategies, before/after examples, and fixture references. The step-by-step guide for adding a new rule is complete. The coverage matrix is generated and shows all 37 rules as TESTED.

4. **Codelab is complete and verified:** All 7 steps work end-to-end against the specific spdlog version referenced in the codelab. Every command produces the documented expected output (verified by running the codelab top-to-bottom on the developer machine). The troubleshooting appendix covers the four documented failure modes. Total reading + execution time is under 10 minutes for a prepared reader (someone who already has SDP and QEMU set up).

5. **Supplementary documentation is in place:** `CONTRIBUTING.md`, `CHANGELOG.md`, and `libqnxcompat/README.md` are written and committed.

6. **Living documentation is verified:** The command reference in the README matches the binary's current `--help` output. The rule coverage matrix in the rules database matches the current test registry. The architecture diagram matches the current module structure. No stale documentation exists.

7. **Devpost submission links point to documentation:** The "About the project" section on Devpost links to the README, the codelab is linked as the primary tutorial, and the architecture document URL is provided in the technical section.

8. **Documentation is visually consistent:** All documents use the consistent callout convention (ℹ️/⚠️/✅/❌), all command blocks are separated from output blocks, all Mermaid diagrams render on GitHub, and all external links are verified as reachable.

9. **Codelab is independently navigable:** A reader who arrives at `docs/CODELAB.md` without having read any other documentation can understand what they're about to do, verify they have the prerequisites, and complete the tutorial without needing to reference other documents (though links to deeper reading are provided throughout).