# PHASE 0 — Project Bootstrap & Infrastructure
### Deep Elaboration — All Sub-Phases & Everything You Need to Know

---

## PHASE 0.1 — GitHub Repository Creation & Configuration

### 0.1.1 — Repository Basics
- Create the repository under your personal GitHub account
- Name it exactly `qnx-foundry` (all lowercase, hyphen-separated — this becomes the permanent public URL)
- Set visibility to **Public** immediately (Devpost requires a public repo at submission)
- Write a one-line description: *"The Missing Developer Platform for QNX 8.0"*
- Add the topic tags: `qnx`, `embedded`, `developer-tools`, `rust`, `porting`, `qnx8`, `rtos`, `hackathon` (these improve discoverability and look professional to judges)
- Do NOT initialize with a README from GitHub's UI — you will create a proper one manually

### 0.1.2 — License Selection & Application
- License must be **Apache 2.0** (this was the decision from the project spec)
- Why Apache 2.0 and not MIT: Apache 2.0 includes an explicit patent grant clause, which matters in the embedded/automotive space where QNX operates — judges from BlackBerry/QNX will notice this
- Why not GPL: GPL would restrict commercial adoption, which works against the goal of ecosystem growth
- The license must be in the repo root before any code is committed
- The license year should be 2026, copyright holder is your full legal name

### 0.1.3 — Branch Strategy
- Default branch: `main`
- Protect the `main` branch: require all changes to go through pull requests (even your own)
- Create a `develop` branch for active work — `main` always stays in a demo-ready state
- Branch naming convention for features: `feature/phase-X-description` (e.g., `feature/phase-2-doctor`)
- This matters because judges may browse your commit history — a clean branch structure signals professionalism

### 0.1.4 — Repository Settings
- Enable Issues (for tracking your own work and future community contributions)
- Enable Discussions (community engagement — signals project is alive)
- Enable Projects (link a GitHub Project board for your own task tracking)
- Disable Wiki (you will use the `docs/` folder instead — keeps everything in one place)
- Enable "Preserve this repository" (GitHub Arctic Vault) — not critical but a nice touch
- Set the website field to your Codelab URL once it is published (Phase 13)

### 0.1.5 — GitHub Project Board Setup
- Create a GitHub Project (new Projects v2, table view)
- Add columns: Backlog → In Progress → Review → Done
- Pre-populate with one card per Phase (0 through 17) as epics
- Under each epic, add one card per sub-phase bullet point
- This gives you a live dashboard of what is done and what remains — also useful to screenshot for the submission to show project management rigor

---

## PHASE 0.2 — Repository Structure & Skeleton

### 0.2.1 — Top-Level Structure Decisions
- Decide on the mono-repo approach: everything — Rust crates, C library, templates, docs, tests, workloads — lives in one single repository
- Why mono-repo: judges see the full scope in one place, easier to build, easier to demo, single CI pipeline
- The structure must signal "professional project" at first glance — a visitor landing on the repo for the first time should immediately understand what this is

### 0.2.2 — Rust Workspace Skeleton
- The workspace is the container for all Rust crates
- There will be 6 crates total: the main CLI binary, the shared core library, the porting engine library, the migration library, the analysis library, and the dashboard library
- At this phase, each crate is just a skeleton — a name and a category (binary vs library), nothing more
- The workspace defines the dependency relationships between crates: the CLI depends on all libraries; libraries do not depend on the CLI
- Decide the Rust edition: **Rust 2021** (current stable edition as of 2026)
- Pin the Rust toolchain version via a toolchain file so every developer and CI uses identical Rust — no "works on my machine" situations

### 0.2.3 — C Project Skeleton
- The compatibility library (`libqnxcompat`) is a standalone C project that sits outside the Rust workspace but inside the same repository
- At this phase it is just a named directory with an empty build file
- The C project has its own independent build system (not Cargo) because it must be compiled with the QNX compiler (`qcc`), not the host Rust toolchain
- Decide the C standard: **C11** (modern enough for all the POSIX APIs being emulated, supported by qcc)
- The C project will produce two build artifacts: a static library and a shared library

### 0.2.4 — Workloads Skeleton
- The workloads are small standalone C programs used for testing and demos
- They live in their own directory, also compiled with `qcc`
- At this phase, just an empty named directory and an empty build file
- Three programs will be built here (defined fully in Phase 11)

### 0.2.5 — Templates Directory Skeleton
- Templates are text files used by the scaffold feature to generate new projects
- At this phase, just the directory structure with empty placeholder files
- Four template families: app, resmgr, service, port
- Templates use the Tera templating engine (a Rust-native template engine similar to Jinja2)

### 0.2.6 — Docs Directory Skeleton
- Four documents will live here: Architecture, Rules Database, Codelab, and a contributor guide
- At this phase, just empty placeholder files with correct titles

### 0.2.7 — Tests Directory Skeleton
- Integration tests and test fixtures live here
- At this phase, just empty placeholder directories
- Fixtures are real sample files (broken Linux project, sample buildfiles, sample logs) that tests run against

---

## PHASE 0.3 — Version Control Hygiene

### 0.3.1 — Gitignore Configuration
- Ignore Rust build artifacts (the `target/` directory which can be several gigabytes)
- Ignore C build artifacts (object files, compiled libraries)
- Ignore IDE/editor files (`.vscode/`, `.idea/`, `*.swp`)
- Ignore OS files (`.DS_Store` on macOS, `Thumbs.db` on Windows)
- Ignore environment files (any file that might contain license keys or secrets)
- Ignore QEMU disk images (they are large binary files, not suitable for git)
- Keep the ignore file comprehensive — a messy git status discourages contributors

### 0.3.2 — Git Attributes
- Configure line endings: enforce LF (Unix line endings) for all text files regardless of contributor's OS
- This prevents Windows contributors from accidentally committing CRLF line endings, which break shell scripts
- Mark binary files as binary so git does not try to diff them

### 0.3.3 — Commit Message Convention
- Adopt the **Conventional Commits** standard: `feat:`, `fix:`, `docs:`, `chore:`, `test:`, `refactor:`
- Example: `feat(port): add epoll detection to rule matcher`
- Why: clean commit history, enables automatic changelog generation, signals engineering discipline to judges who browse history

### 0.3.4 — Initial Commit Strategy
- First commit: license only
- Second commit: gitignore and git attributes
- Third commit: full skeleton structure
- Fourth commit: CI pipeline
- Never commit secrets, credentials, license keys, or compiled binaries to git

---

## PHASE 0.4 — CI/CD Pipeline Design & Setup

### 0.4.1 — Platform Decision
- Use **GitHub Actions** (free for public repos, deeply integrated with GitHub, familiar to judges)
- No external CI service needed (Travis, Circle, etc.) — GitHub Actions is sufficient

### 0.4.2 — Pipeline Triggers
- Trigger on: every push to any branch, every pull request targeting `main` or `develop`
- Do NOT trigger on: pushes of tags only (keep it simple), draft pull requests

### 0.4.3 — Pipeline Jobs — What Runs
The CI pipeline has these jobs (in order):

**Job 1 — Format Check**
- Verifies all Rust code follows the official Rust formatting standard
- Fails immediately if any file is not properly formatted
- Purpose: enforces consistent code style without manual review

**Job 2 — Lint Check**
- Runs the Rust linter (Clippy) on all crates
- Treats all warnings as errors (strict mode)
- Purpose: catches common bugs, bad patterns, and unidiomatic Rust before they accumulate

**Job 3 — Build (Debug)**
- Compiles the entire Rust workspace in debug mode
- Purpose: fastest check that the code compiles — catches syntax errors and type errors

**Job 4 — Build (Release)**
- Compiles the entire Rust workspace in release mode (optimizations enabled)
- Purpose: ensures the production build works — sometimes release mode exposes issues debug mode doesn't

**Job 5 — Tests**
- Runs all Rust unit tests and integration tests
- Purpose: verifies correctness

**Job 6 — Documentation Build**
- Generates the Rust API documentation
- Fails if any public API item is missing documentation
- Purpose: enforces documentation completeness

**Job 7 — Dependency Audit**
- Checks all dependencies for known security vulnerabilities
- Purpose: catches supply-chain security issues automatically

### 0.4.4 — Pipeline Jobs — What Does NOT Run in CI
- The C/QNX compilation (requires QNX SDP 8.0 license — cannot run on GitHub's free runners)
- QEMU integration tests (requires a full QNX image)
- These are run manually by the developer on their own machine
- Document this limitation clearly so contributors understand why CI is Rust-only

### 0.4.5 — CI Caching Strategy
- Cache the Rust dependency compilation artifacts between runs
- Cache the Rust toolchain installation
- Without caching, every CI run takes 5-10 minutes; with caching it drops to under 2 minutes
- Cache invalidation: invalidate when the dependency lockfile changes

### 0.4.6 — CI Status Badge
- GitHub Actions automatically generates a badge URL after the first run
- This badge goes in the README header
- Badge shows: passing ✅ or failing ❌ at a glance
- Judges see this immediately when they visit the repo — a green badge signals a healthy project

### 0.4.7 — Branch Protection Rules (linked to CI)
- Configure `main` branch to require CI passing before any merge is allowed
- This means you can never accidentally break `main`
- Even as a solo developer, this discipline matters for the submission

---

## PHASE 0.5 — Dependency Strategy & Verification

### 0.5.1 — Dependency Philosophy
- Every dependency must be justified — no "nice to have" libraries
- Prefer well-maintained, widely-used crates with active maintainers
- Avoid crates with C FFI dependencies unless absolutely necessary (they complicate cross-compilation)
- Exception: `tree-sitter` (C FFI is required, it is the core technical differentiator)
- Exception: `git2` (libgit2 bindings, also required for git operations)

### 0.5.2 — Full Dependency List (by category)
These are all the third-party libraries the project will use:

**CLI & User Interface**
- `clap` with derive macros — argument parsing
- `ratatui` — terminal UI framework
- `crossterm` — terminal input/output control
- `owo-colors` — colored terminal output
- `indicatif` — progress bars and spinners

**Async & Concurrency**
- `tokio` — async runtime (full feature set)

**Source Code Analysis**
- `tree-sitter` — incremental parsing framework
- `tree-sitter-c` — C language grammar for tree-sitter
- `tree-sitter-cpp` — C++ language grammar for tree-sitter

**Git Operations**
- `git2` — libgit2 Rust bindings

**File System**
- `walkdir` — recursive directory traversal
- `ignore` — respects .gitignore patterns during traversal

**Serialization & Data**
- `serde` — serialization/deserialization framework
- `serde_json` — JSON support
- `serde_yaml` — YAML support (for config files)

**Networking**
- `reqwest` — HTTP client (async, for any network checks)

**Templating**
- `tera` — Jinja2-compatible template engine

**Error Handling**
- `anyhow` — ergonomic error propagation
- `thiserror` — custom error type definitions

**Logging & Diagnostics**
- `tracing` — structured logging framework
- `tracing-subscriber` — log output formatting

**Process Management**
- `tokio::process` — async child process spawning (part of tokio)

**System Paths**
- `dirs` — platform-appropriate config/data directories
- `shellexpand` — tilde and variable expansion in paths

**Output Formats**
- `pulldown-cmark` — Markdown to HTML rendering

**Testing Utilities**
- `assert_cmd` — CLI command testing
- `predicates` — assertion combinators for tests
- `tempfile` — temporary file/directory management in tests

### 0.5.3 — Dependency Verification Steps
- Add all dependencies to the workspace
- Run a full compile in debug mode — verify zero errors
- Run a full compile in release mode — verify zero errors
- Specifically verify `tree-sitter` (C FFI compilation) works on the host
- Specifically verify `git2` (requires libgit2 system library) works on the host
- Document any system-level prerequisites (libgit2, etc.) in the dev environment guide

### 0.5.4 — Version Pinning Strategy
- The lockfile pins all transitive dependencies to exact versions
- The lockfile is committed to the repository (unlike libraries, applications commit their lockfile)
- This ensures every developer and CI runner uses identical dependency versions
- Run a dependency vulnerability audit and resolve any issues found before moving to Phase 1

### 0.5.5 — Native Dependency Documentation
- `tree-sitter` requires a C compiler on the host build machine
- `git2` requires `libgit2` development headers installed on the host
- These must be explicitly listed in the dev environment setup guide
- If either is missing, the build fails with a confusing error — pre-documenting this saves hours of debugging

---

## PHASE 0.6 — Developer Environment Documentation

### 0.6.1 — Audience
- Primary: yourself (future you, six months from now, on a new machine)
- Secondary: any judge who wants to build and run the project themselves
- Tertiary: future contributors from the QNX community

### 0.6.2 — Host Operating System Support Matrix
Decide and document which host OSes are supported:
- **Linux (Ubuntu 22.04+, Fedora 38+)** — Full support, primary development target
- **macOS (13+, Apple Silicon and Intel)** — Full support with minor notes (Homebrew for dependencies)
- **Windows** — Not supported (QNX SDP 8.0 is Linux/macOS only; document this clearly so Windows users are not confused)

### 0.6.3 — Required Software — Full List
Document every single piece of software that must be installed, in the order it should be installed:

**Foundational**
- Git (version 2.40 or newer)
- A C compiler on the host (GCC or Clang — needed for tree-sitter FFI build)
- libgit2 development package (needed for git2 crate)
- OpenSSH client (for QEMU communication)

**Rust Toolchain**
- Rustup (the Rust toolchain manager)
- Rust stable toolchain (exact version pinned by the project)
- Rust QNX cross-compilation targets (two targets: x86_64 and aarch64 for QNX 8.0)
- Clippy (Rust linter — installed via rustup)
- Rustfmt (Rust formatter — installed via rustup)

**QNX SDP 8.0**
- QNX Software Development Platform 8.0 (requires a free QNX Everywhere account)
- QNX SDP installation path and all required environment variables (`QNX_HOST`, `QNX_TARGET`)
- QNX license file placement

**QEMU**
- QEMU system emulator for x86_64
- QEMU system emulator for aarch64
- Minimum QEMU version (7.0+)

**Optional but Recommended**
- `jq` (command-line JSON processor, for inspecting `--json` output)
- A QNX 8.0 disk image for QEMU (document where to obtain this)

### 0.6.4 — Environment Variables Reference
Document every environment variable the project reads:
- `QNX_HOST` — path to QNX host tools (set by QNX SDP installer)
- `QNX_TARGET` — path to QNX target sysroot (set by QNX SDP installer)
- `QNX_LICENSE` — path to QNX license file
- `FOUNDRY_CONFIG` — optional override for the foundry config file location
- `FOUNDRY_LOG` — optional log level override (`error`, `warn`, `info`, `debug`, `trace`)
- `NO_COLOR` — if set, disables all color output (standard convention)

### 0.6.5 — Installation Steps (in document)
Walk through the full installation in numbered steps. The document should be so clear that a developer who has never touched QNX before can get from zero to `cargo build` succeeding in under 30 minutes.

Sections:
1. Install system dependencies (OS-specific instructions for Linux and macOS)
2. Install Rust via rustup
3. Install QNX SDP 8.0 (link to BlackBerry's download page, explain the free account signup)
4. Source the QNX environment (explain the `source` command for the QNX environment script)
5. Install QNX Rust targets
6. Clone the repository
7. Run the build
8. Run `foundry doctor` to verify everything is working

### 0.6.6 — Troubleshooting Section
Document the top 5 most likely setup problems:
1. `tree-sitter` build fails — missing C compiler
2. `git2` build fails — missing libgit2 headers
3. `QNX_HOST` not set — QNX environment not sourced
4. QNX Rust target not found — targets not installed via rustup
5. QEMU not found — QEMU not in PATH

---

## PHASE 0.7 — Repository Hygiene & Community Files

### 0.7.1 — README (Phase 0 Version)
The Phase 0 README is a placeholder — not the final polished one (that is Phase 13). But it should not be empty either. It should contain:
- Project name and tagline
- One-paragraph description of what QNX Foundry is
- Status badge (CI passing/failing)
- A "coming soon" section listing the 8 planned features
- A note that the project is under active development for the QNX Global Hackathon
- Build instructions (linking to the dev environment doc)
- License statement

### 0.7.2 — Contributing Guide
A `CONTRIBUTING.md` file that explains:
- How to set up the dev environment (link to the dev environment doc)
- The branch strategy (feature branches off `develop`)
- The commit message convention (Conventional Commits)
- How to run tests before submitting a pull request
- How to run the formatter and linter
- The code review process (even though you are solo now, this signals the project is designed for collaboration)
- How to add new fix rules to the 37-rule database (very important for community growth post-hackathon)

### 0.7.3 — Code of Conduct
A `CODE_OF_CONDUCT.md` file:
- Adopt the **Contributor Covenant** (industry standard, version 2.1)
- This is a one-time copy-paste with your contact email filled in
- Purpose: signals that the project is a professional open-source project, not a personal toy

### 0.7.4 — Security Policy
A `SECURITY.md` file:
- Explains how to privately report a security vulnerability (email address)
- States which versions are supported
- Why this matters: QNX is used in safety-critical systems (automotive, medical) — security is a first-class concern, and judges from that world will notice a missing security policy

### 0.7.5 — Changelog
A `CHANGELOG.md` file:
- Start with a single `[Unreleased]` section
- Use the **Keep a Changelog** format
- As each phase is completed, add entries under the appropriate category (Added, Changed, Fixed)
- By submission time, this becomes a readable history of all 8 features being built

### 0.7.6 — README Badges (to be added after CI is running)
Badges to include at the top of the README:
- CI status (GitHub Actions)
- License (Apache 2.0)
- Rust version (minimum supported)
- Hackathon badge (QNX Global Hackathon 2026 — you can design this as a simple shield.io badge)
- crates.io version badge (once published — post-hackathon)

---

## PHASE 0.8 — Project Management & Communication Setup

### 0.8.1 — Issue Templates
Create GitHub Issue templates for:
- **Bug Report** — structured fields: description, steps to reproduce, expected vs actual behavior, environment info
- **Feature Request** — structured fields: problem statement, proposed solution, alternatives considered
- **New Fix Rule** — structured fields: error pattern, root cause, proposed fix, example project where it appears

These templates matter because: (1) they encourage quality submissions, (2) they signal the project is designed for long-term maintenance, (3) the "New Fix Rule" template directly enables the community to extend the 37-rule database post-hackathon.

### 0.8.2 — Pull Request Template
A single PR template with:
- Checklist: tests pass, formatter run, linter clean, documentation updated, changelog updated
- Link to related issue
- Description of change
- Type of change (bug fix, feature, docs, refactor)

### 0.8.3 — Labels Setup
Create GitHub labels for organizing issues and PRs:
- `phase-0` through `phase-17` (for tracking which phase work belongs to)
- `fix-rule` (for new porting rule suggestions)
- `bug`, `enhancement`, `documentation`, `good first issue`, `help wanted`
- `qnx-7-to-8`, `linux-porting`, `qemu`, `dashboard`, `ci` (feature area labels)

---

## PHASE 0.9 — Phase 0 Definition of Done

### How to know Phase 0 is complete and you are ready to move to Phase 1:

**Repository checks:**
- ✅ Repo is public and accessible at `github.com/<username>/qnx-foundry`
- ✅ Apache 2.0 license is in place
- ✅ Branch protection is configured on `main`
- ✅ All skeleton directories exist

**CI checks:**
- ✅ GitHub Actions pipeline runs and passes on a push to `main`
- ✅ All 7 CI jobs pass (format, lint, build debug, build release, test, docs, audit)
- ✅ CI badge shows green in the README

**Dependency checks:**
- ✅ All Rust dependencies compile cleanly with zero errors
- ✅ `tree-sitter` C FFI compiles
- ✅ `git2` libgit2 bindings compile
- ✅ Dependency vulnerability audit shows zero known issues

**Documentation checks:**
- ✅ Dev environment guide is complete enough that a fresh machine can be set up from it
- ✅ All 5 community files exist: README, CONTRIBUTING, CODE_OF_CONDUCT, SECURITY, CHANGELOG

**Project management checks:**
- ✅ GitHub Project board is set up with all phases as cards
- ✅ Issue templates, PR template, and labels are configured

> **Once all 9 items above are green, Phase 0 is done. Move to Phase 1.**