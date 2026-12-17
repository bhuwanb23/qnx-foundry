# Contributing to QNX Foundry

Thanks for helping grow the QNX developer ecosystem. This project has
nine commands, a 37-rule porter database, a 59-pattern migration
scanner, and a test suite that runs meaningfully on a machine *without*
a QNX SDP — most contributions never need licensed tooling to land.

## Set up your environment

Follow [`docs/dev-environment.md`](docs/dev-environment.md). In short:
Git, a host C compiler, and Rust via `rustup` (the version is pinned by
`rust-toolchain.toml` — 1.94.0 — so `cargo` picks it up automatically).
QNX SDP 8.0 and QEMU are needed only for the SDP-gated verification
passes; the test tiers below explain exactly what runs where.

```sh
cargo build --workspace --locked
```

## Run the tests

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Tests are tiered by dependency: **offline** tests run anywhere;
**toolchain** tests need `gcc`/`cmake` on PATH; **online** tests need
an SDP + QEMU image and are gated behind environment variables (see
[`docs/testing/integration-test-registry.md`](docs/testing/integration-test-registry.md)
for the per-test classification). Absent tiers *skip with a message* —
a green run on a plain host is a complete contribution signal for
offline-scope changes.

## Documentation is code

Parts of the docs are generated and drift-guarded:

- the README command reference (from `foundry --help`),
- the rules summary and coverage matrix in
  [`docs/RULES.md`](docs/RULES.md) (from `rules.rs`, the fixture
  manifest, and the test registry),
- the configuration key table in [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md).

After changing CLI flags, rules, or config structs, run:

```sh
python scripts/generate-docs.py
```

and commit the result. `cargo test` (the `docs_drift` guards) and the
CI `living-docs` job fail when generated sections go stale. Narrative
docs are hand-written in the same change as the behaviour they describe.

## Branches and commits

- `main` stays demo-ready; `develop` is the integration branch.
- Feature branches: `feature/phase-X-description`
  (example: `feature/phase-2-doctor`).
- Use [Conventional Commits](https://www.conventionalcommits.org/):
  `feat:`, `fix:`, `docs:`, `chore:`, `test:`, `refactor:`, with an
  optional scope. Example: `feat(port): add epoll detection to rule
  matcher`. Never commit secrets, licence keys, `.env` files, or
  compiled binaries.

## Before you open a pull request

1. `cargo fmt --all -- --check`, clippy clean, `cargo test --workspace`
   green (commands above).
2. Update `CHANGELOG.md` under `[Unreleased]`.
3. If behaviour changed, update the matching documentation in the same
   PR (and regenerate the living docs if flags/rules/keys moved).
4. New behaviour needs a test at the right tier; new port rules need
   the fixture plant + coverage described in
   [`docs/RULES.md`](docs/RULES.md#adding-a-rule).

Open the PR against `develop` and fill in the PR template checklist.

## Adding a port rule

The rule database grows by tested rules, not by count claims. The
step-by-step (rule entry, fixture plant, coverage tests, docs) is in
[`docs/RULES.md`](docs/RULES.md#adding-a-rule). Rule-shaped ideas
belong in the **New Fix Rule** issue template: error pattern, root
cause, proposed fix, example project where it appears.

## Reporting bugs / requesting features

Use the GitHub issue templates (`.github/ISSUE_TEMPLATE/`). For
`foundry doctor` problems, paste the `--json` output — it is the
diagnostic contract. Please do not file security issues publicly;
see [`SECURITY.md`](SECURITY.md).

## Code of conduct

This project follows the [Contributor Covenant](CODE_OF_CONDUCT.md).
