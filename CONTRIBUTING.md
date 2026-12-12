# Contributing to QNX Foundry

Thanks for helping grow the QNX developer ecosystem. This guide is short
on purpose; Phase 0 is a skeleton, so rules grow with the code.

## Set up your environment

Follow [`docs/dev-environment.md`](docs/dev-environment.md) step by step.
In short: Git, a host C compiler, libgit2 headers (later phases), Rust via
rustup (version pinned in `rust-toolchain.toml`), then QNX SDP 8.0 and
QEMU on a Linux or macOS host. Windows cannot build QNX target code.

## Branches

- `main` stays demo-ready. Never commit straight to `main` in a team setting.
- `develop` is the active integration branch.
- Feature branches: `feature/phase-X-description`
  (example: `feature/phase-2-doctor`).

## Commit messages

Use [Conventional Commits](https://www.conventionalcommits.org/):
`feat:`, `fix:`, `docs:`, `chore:`, `test:`, `refactor:`, with an optional
scope. Example: `feat(port): add epoll detection to rule matcher`.
Never commit secrets, licence keys, `.env` files, or compiled binaries.

## Before you open a pull request

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Update `CHANGELOG.md` under `[Unreleased]`. Open the PR against `develop`
and fill in the PR template checklist. A maintainer reviews every change
(solo today; the process is the same when contributors join).

## Add a fix rule to the rules database

The `rules/` database grows by tested rules, not by count claims:

1. Open or use the **New Fix Rule** issue template: error pattern, root
   cause, proposed fix, example project where it appears.
2. Add the rule as YAML in `rules/` with: id, pattern, fix, source link,
   and a test case (fixture or upstream project).
3. Prove it: `qcc` build clean, QEMU test run with exit code, and counts.
   A rule without QEMU proof stays marked `status: draft`.

## Code of conduct

This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md).
