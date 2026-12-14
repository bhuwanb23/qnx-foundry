# Changelog

All notable changes to QNX Foundry are documented here.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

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
- 130 unit tests (125 in `foundry-core`) that need no QNX environment:
  fake process runner, fake VM backend, temporary git repositories.

#### Phase 0 bootstrap

- Phase 0 bootstrap: Rust workspace skeleton (6 crates: `foundry-cli`,
  `foundry-core`, `foundry-port`, `foundry-analyze`, `foundry-migrate`,
  `foundry-dashboard`), Apache-2.0 licence, C11 `libqnxcompat` skeleton,
  workload/template/test-fixture placeholders, GitHub Actions CI
  (format, clippy, debug/release build, test, docs, audit), contributor
  files (README, CONTRIBUTING, CODE_OF_CONDUCT, SECURITY, CHANGELOG),
  and `docs/dev-environment.md`.
- No features yet. Every subcommand is a stub that reports its phase.
