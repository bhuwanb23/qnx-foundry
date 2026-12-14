# QNX Foundry — The Missing Developer Platform for QNX 8.0

[![CI](https://github.com/bhuwanb23/qnx-foundry/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/bhuwanb23/qnx-foundry/actions/workflows/ci.yml)
![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)
![Rust](https://img.shields.io/badge/rust-1.94.0%20pinned-orange.svg)
![QNX Global Hackathon 2026](https://img.shields.io/badge/QNX%20Global%20Hackathon-2026-8a2be2.svg)

> **Status (Phase 2):** the shared engine (config, `qcc` wrapper, QEMU
> lifecycle, SSH/SCP, git, reports) and `foundry doctor` are built and
> tested. `foundry config` and `foundry doctor` work today. The rest are
> stubs. No QNX build or QEMU run is claimed yet: gate Q1 (SDP 8.0 + QEMU +
> `qcc`) is still open.

QNX Foundry is one CLI (`foundry`) plus a small C compatibility library
(`libqnxcompat`) that removes the friction around QNX 8.0 development:
checking your setup, generating projects, porting Linux code, migrating
QNX 7.x code, analyzing buildfiles and logs, and running targets in QEMU.

Built for the **QNX Global Hackathon 2026** (Category 4: Developer Tooling).
Under active development; see `docs/plan/master_plan.md` for the roadmap.

## Works today

| Command | What it does | Phase |
|---|---|---|
| `foundry config init` | Write a commented `config.toml` with every default shown | 1 |
| `foundry config show` | Print the resolved config (defaults + file + env + flags) | 1 |
| `foundry config validate` | Check paths and ranges; exit 1 on errors | 1 |
| `foundry doctor` | 39 environment checks, READY/PARTIAL/NOT READY, JSON for CI | 2 |

## Planned features (coming soon)

| Command | What it will do | Phase |
|---|---|---|
| `foundry doctor` | Check SDP, `qcc`, QEMU, env vars; READY/PARTIAL/NOT READY | 2 |
| `foundry scaffold` | Generate app/resmgr/service/port projects that build | 3 |
| `libqnxcompat` | C11 helpers for APIs QNX lacks (timerfd-style, memfd-style) | 4 |
| `foundry port` ⭐ | Auto-port Linux C/C++ to QNX 8.0, QEMU-test, patches + report | 5 |
| `foundry migrate` | Scan QNX 7.x code for 8.0 breaking changes | 6 |
| `foundry analyze` | Lint QNX buildfiles; analyze slog2 logs | 7 |
| `foundry qemu` | Boot/deploy/test/stop QNX QEMU instances | 8 |
| `foundry trace` | Thin tracelogger wrapper + summary + anomaly verdict | 9 |
| `foundry dashboard` | Live terminal dashboard | 10 |

## Quick start (Phase 0)

You need Rust (see [`docs/dev-environment.md`](docs/dev-environment.md)).
Note: QNX SDP 8.0 and QEMU run on Linux/macOS hosts only.

```sh
cargo build        # host build; QNX/QEMU parts are manual (need SDP licence)
cargo test         # stub tests
./target/debug/foundry --help
```

Docs: [developer environment](docs/dev-environment.md) ·
[contributing](CONTRIBUTING.md) · [changelog](CHANGELOG.md) ·
[security](SECURITY.md)

## Licence

Apache License 2.0. Copyright 2026 Bhuwan. See [LICENSE](LICENSE) and
[NOTICE](NOTICE). Apache 2.0 was chosen over MIT for its explicit patent
grant (matters in embedded/automotive) and over GPL to allow commercial
adoption.
