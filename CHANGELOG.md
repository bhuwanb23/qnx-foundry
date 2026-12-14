# Changelog

All notable changes to QNX Foundry are documented here.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- `foundry doctor` (Phase 2): 39 checks in 9 groups, three verdicts with
  exit codes 0/1/2, `--json` output for CI, `--offline`, and `--fix` for
  the repairs that can be automated (PATH line, rustup targets and
  components) with a backup before any profile edit. Check details name
  what is wrong and the exact command to fix it.
- Doctor skips dependants instead of repeating failures: a machine with no
  QNX shows 4 failures and 17 skips, not 21 errors.
- CI job `doctor` runs the command on Linux, asserts exit code 2, and
  validates the JSON shape.

#### Phase 1 core services

- Phase 1 core services in `foundry-core`:
  - configuration with four layers (defaults, TOML file, `FOUNDRY_*`
    environment variables, command line flags), `~`/`$VAR` path expansion,
    and validation with actionable messages;
  - `qcc` wrapper: target flag per architecture, removal of redundant
    QNX libs, diagnostics parsing, build results, stalled-loop detection;
  - QEMU manager: state files per named instance, free-port choice,
    boot wait with backoff, graceful then forced shutdown;
  - SSH/SCP executor restricted to localhost guests, with retry rules
    (connection failures retried, command failures not);
  - git service: clone, branch, stage, commit, patch set, PR description;
  - report renderer: one data model, four outputs (terminal, Markdown,
    HTML, JSON) with severity grouping and a single verdict;
  - build-system detection and QNX build plans (CMake, Meson, Autotools,
    Make, direct `qcc`).
- `foundry config init|show|validate`, plus global `--json`, `--quiet`,
  `--config`, `-v`, and `--arch` flags.
- 141 unit tests (139 in `foundry-core`) that need no QNX environment:
  fake process runner, fake VM backend, temporary git repositories.
- Phase 1 audit fixes after reading `docs/plan/phase_1.md` again:
  - `Runner::run_streaming` and `Toolchain::build_streaming` send output
    lines to a sink while the compiler runs (spec 1.2.3 step 3);
  - `Toolchain::from_config` checks `qnx.host_dir`, `qnx.target_dir` and
    `host_dir/usr/bin/qcc` with a message that names the expected path;
  - QEMU stop asks the guest to shut down first (`GuestControl`,
    `QemuManager::with_guest`) and waits 5s after the forced kill;
  - git clone checks the URL, builds a `workspaces/<repo>-<stamp>` path,
    and detects the default branch instead of assuming `main`;
  - `Report::render_human_verbose` expands every location on `--verbose`.
- `docs/architecture/phase1-audit.md`: every 1.1–1.8 item with its proof,
  the three blocked lines, and the six deviations with reasons.

#### Phase 0 bootstrap

- Phase 0 bootstrap: Rust workspace skeleton (6 crates: `foundry-cli`,
  `foundry-core`, `foundry-port`, `foundry-analyze`, `foundry-migrate`,
  `foundry-dashboard`), Apache-2.0 licence, C11 `libqnxcompat` skeleton,
  workload/template/test-fixture placeholders, GitHub Actions CI
  (format, clippy, debug/release build, test, docs, audit), contributor
  files (README, CONTRIBUTING, CODE_OF_CONDUCT, SECURITY, CHANGELOG),
  and `docs/dev-environment.md`.
- No features yet. Every subcommand is a stub that reports its phase.
