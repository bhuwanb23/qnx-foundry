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
generate a project that matches your SDP, then port and prove it.

Built for the **QNX Global Hackathon 2026** (Category 4: Developer Tooling).

## What works today

| Surface | State | What it actually does |
|---|---|---|
| `foundry config init / show / validate` | **Working** | Resolves defaults → file → env → flags, validates paths and ranges, exits 1 on error |
| `foundry doctor` | **Working** | 39 checks in 9 groups, `--json`, `--offline`, `--fix`; READY `0` / PARTIAL `1` / NOT_READY `2` |
| `foundry scaffold` | **Implemented** | `app`, `resmgr`, `service`, `port` × CMake or Make; writes real trees, QEMU scripts, and next steps |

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

**One caveat, stated plainly.** Scaffold generates complete project trees, but
Phase 3 is only *done* when `qcc` compiles that output on a licensed SDP. Gate
Q1 is still open, so scaffold is called **implemented**, not shipped.
`--build-test` asks for a real compile and reports the missing toolchain instead
of pretending; nothing here claims a QNX build yet.

Commands that are not built say so, name their phase, and exit 1:

```console
$ foundry qemu
Error: foundry qemu is not implemented yet; it is built in Phase 8. See docs/plan/master_plan.md
```

## Architecture

![QNX Foundry architecture](assets/png/06-architecture.png)

A shared engine sits under the working commands: config resolution, the scaffold
engine, git, and a process runner. The CLI is a thin dispatch layer, so `doctor`
and `scaffold` resolve the same config and paths. The same crate already carries
the `qcc` wrapper, QEMU lifecycle, SSH/SCP, and report modules — not wired to a
command yet; later phases plug into them instead of reinventing the loop.
`libqnxcompat` is deliberately separate C, with no Rust runtime.

![Doctor output contract](assets/png/09-doctor-verdict.png)

## Command surface

![Nine commands, three implemented](assets/png/11-command-map.png)

The remaining six — `port`, `migrate`, `analyze`, `qemu`, `trace`, `dashboard` —
are typed stubs that return a phase-specific error. No command returns fake
success.

## Roadmap

![Eighteen phases, P0–P3 built](assets/png/13-roadmap.png)

Eighteen phases, P0–P3 built, four templates proven to generate. The next real
milestone is not a demo: it is a `qcc` compile of scaffold output, then the
Phase 5 porter with a 37-rule fix database, then a QEMU boot that runs a ported
binary under test.

## Quick start

Requires Rust 1.94 (pinned by `rust-toolchain.toml`). QNX work needs a
Linux/macOS host — Windows can build the CLI but cannot host the SDP.

```sh
git clone https://github.com/bhuwanb23/qnx-foundry.git
cd qnx-foundry
cargo build --workspace --locked

# 1. See what your host is missing
./target/debug/foundry doctor

# 2. Generate a project that matches your SDP
./target/debug/foundry scaffold app hello --output ~/projects --no-git

# 3. On a licensed SDP host, ask for the compile too
./target/debug/foundry scaffold app hello --output ~/projects --build-test
```

Template options cover the real shapes: `resmgr` mounts a device path and can
include an attribute store or `ionotify`; `service` creates a nameserver channel
with pulse and timer boilerplate; `port` writes `PORTING.md` and maps the
upstream build system onto Make or CMake.

## Docs

- [Developer environment](docs/dev-environment.md) — supported hosts and SDP setup
- [Doctor architecture](docs/architecture/phase2-doctor.md) — checks, severities, JSON, `--fix`
- [Phase 3 definition of done](docs/plan/phase_3.md) — the `qcc` gate
- [Master plan](docs/plan/master_plan.md) — phases 0–17
- [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md)

## Licence

Apache License 2.0. Copyright 2026 Bhuwan. See [LICENSE](LICENSE) and
[NOTICE](NOTICE). Chosen over MIT for its explicit patent grant — it matters in
embedded and automotive — and over GPL to keep commercial adoption open.
