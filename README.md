<div align="center">
  <img src="assets/png/02-logo-lockup.png" width="420" alt="QNX Foundry">
  <br><br>
  <b>One Rust CLI for QNX 8.0 — diagnose the host, scaffold the project, then port and prove it.</b>
  <br><br>

  [![CI](https://github.com/bhuwanb23/qnx-foundry/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/bhuwanb23/qnx-foundry/actions/workflows/ci.yml)
  ![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)
  ![Rust](https://img.shields.io/badge/rust-1.94.0%20pinned-orange.svg)
  ![QNX](https://img.shields.io/badge/QNX-8.0-8de7d7.svg)
  ![QNX Global Hackathon 2026](https://img.shields.io/badge/QNX%20Global%20Hackathon-2026-8a2be2.svg)
</div>

---

## The 60-second pitch

<video src="https://github.com/user-attachments/assets/08c2be41-53db-4f9e-913e-9300e6ab2ed9" poster="https://github.com/user-attachments/assets/dbe3c671-df1a-43bd-b23e-65f6d6ef68e6" controls muted playsinline width="880"></video>

<sub>60 seconds · 1080p · [direct download](https://raw.githubusercontent.com/bhuwanb23/qnx-foundry/main/assets/video/launch-film.mp4) · [poster](assets/video/launch-poster.jpg)</sub>

QNX ships a certified RTOS, a BSP ecosystem, and a commercial IDE. It does not
ship the command-line loop Linux developers expect: create, build, run, read the
error, fix, run again. Foundry builds that loop in the open — diagnose the host,
generate a project that matches your SDP, port Linux code with a 37-rule fix
database, scan QNX 7 codebases for 8.0 breakage, lint buildfiles and logs,
boot QEMU guests, capture traces, and watch it all in one dashboard.

Built for the **QNX Global Hackathon 2026** (Category 4: Developer Tooling).

## What works today

| Surface | State | What it actually does |
|---|---|---|
| `foundry config init / show / validate` | **Working** | Resolves defaults → file → env → flags, validates paths and ranges, exits 1 on error |
| `foundry doctor` | **Working** | 39 checks in 9 groups, `--json`, `--offline`, `--fix`; READY `0` / PARTIAL `1` / NOT_READY `2` |
| `foundry scaffold` | **Working*** | `app`, `resmgr`, `service`, `port` × CMake or Make; `--with-signals`, `--no-git`, `--build-test` |
| `foundry port` | **Implemented*** | Detects the build system, builds with `qcc`, matches errors against the 37-rule database, patches or shims via `libqnxcompat`, rebuilds to convergence, emits reports and a `git am` patch set |
| `foundry migrate` | **Working** | 59 QNX 7.x→8.0 patterns with effort score/band; `--ci` exits `0`/`1`/`2`/`3`, `--watch` deltas, `--checklist` |
| `foundry analyze` | **Working** | `buildfile` linter (CLEAN/WARNINGS/UNSAFE) and `logs` analyzer (HEALTHY/DEGRADED/CRITICAL) with burst/trend detection |
| `foundry qemu` | **Implemented*** | `boot` / `deploy` / `test` / `shell` / `status` / `stop` lifecycle with per-instance state and port allocation |
| `foundry trace` | **Implemented*** | `capture` from a guest, `summary` + TC-001..006 anomaly `check` over `.kev` files via `traceprinter` |
| `foundry dashboard` | **Implemented*** | Live TUI: doctor, QEMU instances, port job, build results; keyboard action bar |

\* Honest footnote: steps that need a licensed QNX SDP 8.0 (`qcc` compiles,
QEMU boots of real images, `traceprinter`) only run on an SDP host. Every
such path is verified offline where possible (mock environments, canned
diagnostics, dry runs) and cleanly gated where not — see
[docs/testing/sdp-verification-runbook.md](docs/testing/sdp-verification-runbook.md)
for the one-pass SDP verification procedure. Nothing returns fake success.

`doctor` is not a vibe check. Every check has a severity, the verdict is derived
from the failures, and the exit code is the contract. CI runs it on a runner
with no SDP, asserts exit 2, then validates the JSON — so the command cannot
silently rot.

```console
$ foundry doctor --offline
foundry doctor — 39 checks
…
❌ QNX FOUNDRY — ENVIRONMENT NOT READY
1 passed · 10 failed · 1 warned · 23 skipped
exit 2
```

> Real, abridged output from a Windows host. That host cannot run a QNX SDP, so
> several host-tool failures are PATH artefacts of the shell — not a verdict on
> Linux. On Linux/macOS, `doctor` reports what your SDP actually provides.

Scaffold generates complete project trees; whether they compile is tested on
an SDP host (`--build-test` runs the real build attempt and reports the
outcome inline instead of pretending).

## Architecture

![QNX Foundry architecture](assets/png/06-architecture.png)

Nine commands over one shared core (`foundry-core`: config, `qcc` wrapper,
QEMU manager, SSH/SCP executor, git service, report renderer, build-system
detection), with feature crates per command — `foundry-port` (37-rule
matcher/patcher/convergence loop), `foundry-migrate` (59-pattern scanner),
`foundry-analyze` (buildfile linter + log analyzer), `foundry-dashboard`
(ratatui TUI). `libqnxcompat` is deliberately separate C — the Linux-API
compatibility library the porter links against in shim mode — with no Rust
runtime.

![Doctor output contract](assets/png/09-doctor-verdict.png)

## Command surface

Run `foundry <command> --help` for the full flag list. The shapes that matter:

- `foundry doctor [--offline] [--fix] [--json]` — exit `0` READY · `1` PARTIAL · `2` NOT_READY
- `foundry scaffold <app|resmgr|service|port> <name> [--no-git] [--with-signals] [--build-test]`
- `foundry port <path-or-url> [--fix-strategy patch|shim] [--max-iterations N] [--no-qemu] [--yes]` — exit `0` ported · `1` failure · `2` invalid input · `3` partially ported
- `foundry migrate <path> [--format json|markdown|html|terminal] [--ci] [--watch] [--checklist]` — `--ci` exit `0` clean · `1` warnings · `2` breaking · `3` scanner error
- `foundry analyze buildfile <path> [--ci]` — exit `0` no errors · `1` errors present · `2` parse failure
- `foundry analyze logs <path> [--ci]` — exit `0` HEALTHY · `1` DEGRADED · `2` CRITICAL · `3` parse failure
- `foundry qemu boot [name] [--image PATH] [--dry-run] [--memory MB]` · `deploy` · `test` · `shell` · `status` · `stop`
- `foundry trace capture [name] [--duration SECS]` · `summary <kev>` · `check <kev> [--ci]` — exit `0` NORMAL · `1` WARNING · `2` ANOMALY · `3` parse failure
- `foundry dashboard [--refresh-ms N] [--theme dark|light|mono] [--instance NAME]` — needs a TTY; without one it exits `1` with an explanation

Global flags on every command: `--json`, `--quiet`, `--config <PATH>`, `-v…`, `--arch x86_64|aarch64`.

## Roadmap status

Phases 0–12 of the [master plan](docs/plan/master_plan.md) are built:
bootstrap/CI, core services, doctor, scaffold, `libqnxcompat`, the porter,
the migration scanner, analyze, QEMU manager, trace, dashboard, demo
workloads, and the integration-test suite (registry in
[docs/testing/integration-test-registry.md](docs/testing/integration-test-registry.md)).
Phase 13 (documentation — this README, the
[rules database doc](docs/rules-database.md), the
[codelab](docs/codelab.md)) lands with the same release. What remains open is
verification, not features: the SDP-gated paths await one pass on a licensed
QNX 8.0 host (runbook linked above), and Phase 16 hardening (porter trials
against real libraries, macOS host, performance tuning) follows after.

## Quick start

Requires Rust 1.94 (pinned by `rust-toolchain.toml`). QNX work needs a
Linux/macOS host — Windows can build the CLI but cannot host the SDP.

```sh
git clone https://github.com/bhuwanb23/qnx-foundry.git
cd qnx-foundry
cargo build --workspace --locked

# 1. See what your host is missing (exit 2 without an SDP is correct)
./target/debug/foundry doctor --offline

# 2. Generate a project that matches your SDP
./target/debug/foundry scaffold app hello --no-git

# 3. Lint the demo QNX 8 image buildfile (CLEAN, exit 0)
./target/debug/foundry analyze buildfile demo/foundry-demo.buildfile --ci

# 4. Scan the intentionally-broken QNX 7 fixture (exit 2: BREAKING present)
./target/debug/foundry migrate tests/fixtures/qnx7-fixture --ci
```

Template options cover the real shapes: `resmgr` mounts a device path and can
include an attribute store or `ionotify`; `service` creates a nameserver channel
with pulse and timer boilerplate; `port` writes `PORTING.md` and maps the
upstream build system onto Make or CMake.

## Docs

- [Codelab: port a Linux library to QNX 8.0](docs/codelab.md) — step-by-step with expected output
- [Port rules database](docs/rules-database.md) — all 37 rules, triggers, fixes, and how to add one
- [SDP verification runbook](docs/testing/sdp-verification-runbook.md) — verifying the SDP-gated paths on a licensed host
- [Integration test registry](docs/testing/integration-test-registry.md) — every IT-* test, class, and verdict
- [Developer environment](docs/dev-environment.md) — supported hosts and SDP setup
- [Doctor architecture](docs/architecture/phase2-doctor.md) — checks, severities, JSON, `--fix`
- [Completion audit](docs/architecture/completion-audit.md) — phase-by-phase status, what is verified where, what remains
- [Master plan](docs/plan/master_plan.md) — phases 0–17
- [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md)

## Licence

Apache License 2.0. Copyright 2026 Bhuwan. See [LICENSE](LICENSE) and
[NOTICE](NOTICE). Chosen over MIT for its explicit patent grant — it matters in
embedded and automotive — and over GPL to keep commercial adoption open.
