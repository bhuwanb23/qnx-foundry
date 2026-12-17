<div align="center">
  <img src="assets/png/02-logo-lockup.png" width="420" alt="QNX Foundry">
</div>

# QNX Foundry — The Missing Developer Platform for QNX 8.0

<div align="center">

[![CI](https://github.com/bhuwanb23/qnx-foundry/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/bhuwanb23/qnx-foundry/actions/workflows/ci.yml)
![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)
![Rust](https://img.shields.io/badge/rust-1.94.0%20pinned-orange.svg)
![QNX SDP](https://img.shields.io/badge/QNX%20SDP-8.0-00a99d.svg)
![QNX Global Hackathon 2026](https://img.shields.io/badge/QNX%20Global%20Hackathon-2026-8a2be2.svg)
![Category](https://img.shields.io/badge/category-Developer%20Tooling%20%26%20Host%20Tools-555555.svg)

**The missing developer platform for QNX 8.0 — automated Linux→QNX porter, migration scanner, scaffold generator, QEMU manager, and live TUI dashboard in one unified CLI.**

<img src="assets/gif/demo.gif" width="880" alt="QNX Foundry terminal demo: doctor, migrate, analyze, and scaffold run against real output">

<sub>Rendered from real runs on a host without a QNX SDP (see the doctor segment's caption) — reproduce with <code>python scripts/make-demo-gif.py</code>. Prefer narrated footage? <a href="assets/video/launch-film.mp4">Watch the 60-second launch film</a> (1080p, poster: <a href="assets/video/launch-poster.jpg">launch-poster.jpg</a>).</sub>

<img src="assets/gif/watch.gif" width="880" alt="foundry migrate --watch: initial scan finds 2 breaking and 1 warning issues; after one edit removing them, the watch loop reports all resolved and only the changed file re-scanned">
<sub>Migration watch mode, captured live from the binary (one real edit mid-run, incremental re-scan) — reproduce with <code>python scripts/make-watch-gif.py</code>.</sub>

</div>

## Why QNX Foundry Exists

QNX SDP 8.0 is the baseline for every new QNX design win, and the QNX
Everywhere programme has put non-commercial SDP 8.0 licences in the hands of
tens of thousands of developers, students, and academic partners. QNX is
expanding beyond automotive into robotics, medical devices, and industrial
automation. The ecosystem is growing — but the tooling around it has not kept
pace.

Open-source software for QNX 8.0 is essentially non-existent, and porting to
it is friction at every step. 8.0 broke binary compatibility with every
previous QNX version. QNET is gone. Shared IRQs via `InterruptAttach` are
gone. Networking moved from io-pkt to io-sock, logging from slogger1 to
slogger2, and dozens of Linux-isms — `epoll`, `eventfd`, `timerfd`,
`-lpthread`, `MSG_NOSIGNAL`, and more — silently break when you cross over.
The Momentics IDE covers the heavy lifting, but the day-to-day loop Linux
developers expect — check the environment, generate, build, read the error,
fix, rebuild — has no command-line home, and QNX know-how is increasingly
hard to find.

So a developer who wants to port a modern open-source library to QNX 8.0,
scaffold a correct resource manager, verify a 7.x migration, lint a
buildfile, or simply check whether their host is configured correctly
assembles a bespoke workflow from forum posts, tribal knowledge, and manual
`qcc` invocations — every time, for every project.

QNX Foundry is that tool.

## What it solves

| Capability | What problem it solves |
|---|---|
| `foundry doctor` | 39-check environment validation — know whether your host is ready before you waste an hour on a configuration problem |
| `foundry scaffold` | Correct QNX 8.0 project templates — resmgr init sequence, slogger2 integration, message-passing boilerplate, generated to match your SDP |
| `foundry port` | Automated Linux→QNX 8.0 porter — detects and fixes 37 categories of portability violations, rebuilds to convergence, emits an upstream-ready patch set |
| `foundry migrate` | QNX 7.x→8.0 migration scanner — 59 patterns across 10 categories, effort score and band, CI-ready exit codes, session-baseline watch mode |
| `foundry analyze` | Buildfile and log analyzer — catches unsafe capability declarations, service ordering errors, slog2 anomalies, and burst patterns |
| `foundry qemu` | QEMU lifecycle manager — boot, deploy, test, and stop QNX images with consistent state and port allocation |
| `foundry trace` | Tracelogger from the host — capture, summarize, and anomaly-check QNX kernel traces (`.kev`) via `traceprinter` |
| `foundry dashboard` | Live TUI dashboard — doctor, instances, port job, and build results in one full-screen view that refreshes automatically |

> [!TIP]
> **Single binary, no runtime dependencies.** One Rust binary. Copy it to any
> host with a QNX SDP — no Python, no Node, no JVM, no package manager.
> `libqnxcompat` (the C compatibility library the porter links against) is
> compiled separately by your QNX toolchain, on purpose.

> [!IMPORTANT]
> **QNX 8.0 native.** Not retrofitted from an older version. Built
> specifically for SDP 8.0's target tuples, build system, sockets
> (io-sock), and logging (slogger2) surface.

> [!TIP]
> **CI-ready from day one.** Every module emits JSON and documented exit
> codes. Drop `foundry doctor --json` or `foundry migrate --ci` into a
> GitHub Actions step and gate on the verdict.

## Quick start

Three paths. Pick yours. Commands and their output are in separate blocks —
copy freely.

### Path 1 — "Check my QNX dev environment"

```bash
foundry doctor --offline
```

Expected output on this documentation host (Windows, no SDP) — check names,
groups, and the summary line are the contract; on a host with SDP 8.0 the
same command reports `READY` and exits `0`:

```text
foundry doctor — 39 checks

Environment Variables
  ❌ QNX_HOST is set  QNX_HOST is not set
  ❌ QNX_TARGET is set  QNX_TARGET is not set
  ⏭️ QNX_HOST points to a directory  Skipped — requires QNX_HOST is set to pass first
  …
QNX SDP 8.0 Installation
  ⏭️ QNX SDP version is 8.0  Skipped — requires QNX_HOST is set to pass first
  …
║ ❌ QNX FOUNDRY — ENVIRONMENT NOT READY           ║
║ Critical issues found. Foundry will not work     ║
║ correctly until these are resolved.              ║
╚══════════════════════════════════════════════════╝

1 passed · 10 failed · 1 warned · 23 skipped
```

Exit code `2` here is correct behaviour, not a crash: without an SDP the
environment genuinely is not ready. `--offline` skips the two network checks.

<details>
<summary>Expected output on a PARTIAL machine (SDP present, gaps remaining)</summary>

Captured against a simulated SDP host (the doctor test harness's Mock B
fixture); paths shortened and passing groups elided. `PARTIAL` (exit `1`)
means core features work and each ⚠️/❌ below carries its exact fix under
"What to fix" — most PARTIAL machines are unblocked by one of: installing
the missing QEMU architecture (`qemu-system-arm` / `brew install qemu`),
adding the QNX Rust targets (`rustup target add x86_64-pc-nto-qnx800`),
or freeing disk space.

```text
foundry doctor — 39 checks

Environment Variables
  ✅ QNX_HOST is set  QNX_HOST=…/fake-sdp/host
  ✅ QNX_TARGET is set  QNX_TARGET=…/fake-sdp/target
  …
QNX SDP 8.0 Installation
  ✅ QNX SDP version is 8.0  SDP 8.0.1 at …/fake-sdp
  ⚠️ Both SDP targets are installed  Only the x86_64 target is installed
  …
QNX Build Utilities
  ❌ QNX binutils are available  QNX binutils not found: ntox86_64-objdump
  …
QEMU Installation
  ❌ QEMU aarch64 is installed  QEMU aarch64 not installed. Install it: …
  …
╔══════════════════════════════════════════════════╗
║ ⚠️  QNX FOUNDRY — ENVIRONMENT PARTIAL            ║
║ Core features work. Some features are limited.   ║
║ See above for what to fix.                       ║
╚══════════════════════════════════════════════════╝

28 passed · 2 failed · 6 warned · 0 skipped
```

</details>

```bash
foundry doctor --json     # machine-readable verdict for scripts/CI
foundry doctor --fix      # offer to repair what is automatable (paths, rustup targets)
foundry doctor --fix --yes
```

### Path 2 — "Scaffold a new QNX 8.0 project"

```bash
foundry scaffold app hello --no-git
```

Verified output (paths shortened):

```text
Created app project at ./hello
Template version: 0.1.0 (foundry 0.1.0)

Files:
  src/main.c                           Main source (QNX app with slogger2)
  CMakeLists.txt                       CMake build configuration
  cmake/toolchain-qnx.cmake            QNX CMake toolchain file
  .foundry-scaffold.txt                Template version record
  .gitignore                           .gitignore
  scripts/qemu-boot.sh                 QEMU boot script
  scripts/qemu-stop.sh                 QEMU stop script
  README.md                            README (build, run, next steps)

Git: skipped (--no-git)
Build test: not run (pass --build-test to try)
```

Build it on an SDP host — the generated toolchain file wires `QNX_HOST` for
you:

```bash
cd hello
cmake -S . -B build -DCMAKE_TOOLCHAIN_FILE=cmake/toolchain-qnx.cmake
cmake --build build
```

Templates: `app` (slogger2, optional signal/argv boilerplate), `resmgr`
(device path, optional attribute store and ionotify), `service`
(nameserver channel, pulse/timer boilerplate), and `port` (upstream build
system mapped onto Make or CMake, with `PORTING.md`). `--build-test` runs
the real compile attempt and reports the outcome inline — scaffold never
pretends a build succeeded.

### Path 3 — "Port a Linux C/C++ library to QNX 8.0"

> [!IMPORTANT]
> This path needs a host with QNX SDP 8.0 (`qcc` on `PATH`). Run
> `foundry doctor` first — it tells you exactly what is missing. The rule
> matcher/patcher itself is fully exercised offline by the test suite
> against planted fixtures (see [docs/RULES.md](docs/RULES.md)).

```bash
foundry doctor
foundry port https://github.com/gabime/spdlog
```

On an SDP host this walks the 12-stage pipeline — validating input,
cloning, detecting the build system, generating the QNX toolchain config,
initial build, error parsing, rule matching against the 37-rule database,
fix application, rebuild-to-convergence, optional QEMU deploy + smoke test,
and report generation. It writes, under the port workspace
(`<data-dir>/qnx-foundry/workspaces/<repo>-<hash>/`):

- `report/` — terminal/Markdown/HTML/JSON reports, including an
  upstream-PR description for the changes;
- the clone itself, on a `qnx-port` branch with one commit per iteration —
  ready to turn into a patch set with `git format-patch`.

Exit code `0` means ported, `1` failure, `2` invalid input, `3` stopped
(partial). Follow the whole flow visually in the
[codelab](docs/CODELAB.md).

> [!NOTE]
> **Want a harder case?** libuv — a platform-abstraction layer full of
> epoll, eventfd, and timerfd usage — is the portfolio's stress test:
> the porter trial (detection, rule matching, and patching against its
> real sources, run offline in-process) is documented end-to-end in
> [docs/validation/libuv.md](docs/validation/libuv.md), alongside the
> other four validation libraries. On an SDP host the same run drives
> the full `qcc` convergence loop.

> [!NOTE]
> **Next steps:** the [full command reference](#command-reference) below,
> the [architecture document](docs/ARCHITECTURE.md), and the
> [codelab](docs/CODELAB.md).

<details>
<summary>Known limitations (the honest list)</summary>

Full treatment in the [architecture document §7](docs/ARCHITECTURE.md#7-known-limitations):

- **Driver development is out of scope** — the porter flags missing Linux
  driver headers but never invents a QNX driver skeleton.
- **No transitive porting** — dependencies must be ported first; the porter
  reports unresolved symbols from unported dependencies rather than
  recursing into the graph.
- **libqnxcompat approximations** — edge-triggered epoll is best-effort,
  timerfd carries pulse latency, `MFD_ALLOW_SEALING` is accepted but not
  enforced (see the per-API table in `libqnxcompat/README.md`).
- **Dashboard terminal requirements** — needs an interactive TTY (non-TTY
  exits `1`); very small terminals degrade layout, and the global `--json`
  flag has no dashboard effect.
- **SDP-gated verification** — qcc compilation, QEMU execution, the
  libqnxcompat runtime suite, and the live-port GIFs are runbook
  procedures (`docs/testing/sdp-verification-runbook.md`), not claimed
  results.

</details>

## Command reference

<details>
<summary><b>All 9 commands, flags, and exit codes</b> (generated from <code>foundry --help</code> — click to expand)</summary>

<!-- GENERATED:BEGIN command-reference -->
Generated from the binary's own `--help` output by `scripts/generate-docs.py` — flag descriptions are parsed, purposes and exit-code contracts are curated. Every command also accepts the global flags `--json`, `--quiet`, `--config <PATH>`, `-v/--verbose`, and `--arch <ARCH>` where applicable; CLI usage errors exit `2`.

### `foundry config`

Read, write, and check the QNX Foundry configuration file.

**Syntax**

```bash
foundry config [OPTIONS] <COMMAND>
```

Subcommands: `init`, `show`, `validate`.

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Success |
| `1` | Error (including invalid configuration) |

**Example**

```bash
foundry config show
```

### `foundry config init`

Write a commented configuration file with all defaults to the config path.

**Syntax**

```bash
foundry config init [OPTIONS]
```

**Flags**

| Flag | Description |
|---|---|
| `--force` |  |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Config file written |
| `1` | Error (e.g. file exists without --force) |

**Example**

```bash
foundry config init
```

### `foundry config show`

Print the fully resolved configuration (defaults, file, environment, flags).

**Syntax**

```bash
foundry config show [OPTIONS]
```

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Success |
| `1` | Error |

**Example**

```bash
foundry config show --json
```

### `foundry config validate`

Check configured paths and value ranges; exit 1 on any error.

**Syntax**

```bash
foundry config validate [OPTIONS]
```

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Configuration is valid |
| `1` | Validation errors found |

**Example**

```bash
foundry config validate
```

### `foundry doctor`

Run 39 environment checks (host, SDP, qcc, QEMU, licences) in 9 groups and report a READY / PARTIAL / NOT_READY verdict.

**Syntax**

```bash
foundry doctor [OPTIONS]
```

**Flags**

| Flag | Description |
|---|---|
| `--fix` |  |
| `--yes` |  |
| `--offline` |  |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | READY — every required check passed |
| `1` | PARTIAL — some checks failed or warned |
| `2` | NOT_READY — required checks failed (also the CLI usage-error code) |

**Example**

```bash
foundry doctor --offline
```

### `foundry scaffold`

Generate a complete QNX 8.0 project (app, resmgr, service, or port) from a built-in template, matching your SDP layout.

**Syntax**

```bash
foundry scaffold [OPTIONS] [TEMPLATE] [PROJECT_NAME]
```

**Flags**

| Flag | Description |
|---|---|
| `--author` | Author name for headers and README |
| `--output` | Parent directory for the new project (default: current dir) |
| `--no-git` |  |
| `--no-readme` |  |
| `--build-system` | Build system to generate: cmake or make (default: cmake) |
| `--build-test` |  |
| `--with-slogger2` |  |
| `--without-slogger2` |  |
| `--with-signals` |  |
| `--with-args` |  |
| `--device-path` | resmgr: filesystem path where it mounts (default: /dev/<name>) |
| `--with-attr` |  |
| `--with-notify` |  |
| `--channel-name` | service: nameserver channel name (default: project name) |
| `--with-pulse` |  |
| `--without-pulse` |  |
| `--with-timer` |  |
| `--source-url` | port: upstream repository URL (documentation only) |
| `--upstream-build-system` | port: upstream build system (cmake, autotools, meson, make) |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Project generated (--build-test reports its own outcome inline) |
| `1` | Error (bad template/name, output exists, environment problems) |

**Example**

```bash
foundry scaffold resmgr my-driver --with-attr --with-notify
```

### `foundry port`

Port a Linux C/C++ project to QNX 8.0: clone, detect the build system, build with qcc, match errors against the 37-rule database, patch or shim, rebuild to convergence, and emit a report plus a git patch set.

**Syntax**

```bash
foundry port [OPTIONS] [URL]
```

**Flags**

| Flag | Description |
|---|---|
| `--local` | Port an existing local repository directory instead of cloning (spec 16.4.4): skips the network clone; the local tree is copied into the workspace like any clone source |
| `--fix-strategy` | How fixes are applied: patch the sources, or shim them with libqnxcompat. Default: the [port] config strategy Possible values: - patch: Rewrite source files (the default) - shim: Keep sources untouched; satisfy missing APIs via libqnxcompat |
| `--max-iterations` | Maximum auto-fix iterations (1–50). Default: the [port] config value (spec default 10) |
| `--no-qemu` | Skip QEMU deployment and smoke-test stages |
| `--smoke-test` | Run the smoke test after deployment (conflicts with --no-qemu) |
| `--yes` | Start from a fresh workspace without asking (§5.3.2) |
| `--full-clone` | Clone with full history instead of the default shallow clone |
| `--no-submodules` | Skip initializing git submodules after cloning (§5.17.2) |
| `--build-system` | Force a build system instead of detecting one (spec 16.4.1): cmake, meson, autotools, make, or direct |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Ported (build converges; optional QEMU smoke test passed) |
| `1` | Failure (pipeline or build error) |
| `2` | Invalid input (bad URL/path/options) |
| `3` | Stopped — partially ported (iteration limit, stall, or aborted) |

**Example**

```bash
foundry port https://github.com/gabime/spdlog
```

> [!NOTE]
> Requires a QNX SDP 8.0 host (qcc). Without one, pre-flight fails cleanly.

### `foundry migrate`

Scan a QNX 7.x codebase for 8.0 migration issues: 59 patterns across 10 categories, with an effort score, `--watch` session deltas, and a checklist.

**Syntax**

```bash
foundry migrate [OPTIONS] <PATH>
```

**Flags**

| Flag | Description |
|---|---|
| `--format` | Output format (repeatable): `terminal`, `markdown`, `html`, `json`. Default: terminal (json when global `--json` set) |
| `--output` | Write the (single) file-format report to this path instead of stdout / `migration-report.*` |
| `--severity` | Minimum severity to report: `breaking`, `warning`, `info`, or `all` (default: `all`) |
| `--category` | Restrict to a category (repeatable): network, interrupt, qnet, utilities, libc, procnto, logging, audio, drivers, misc |
| `--ci` |  |
| `--fix-hints` |  |
| `--include-comments` |  |
| `--checklist` |  |
| `--watch` |  |
| `--follow-links` |  |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Scan completed (any mode); with `--ci`: no findings |
| `1` | With `--ci`: warnings only, no breaking findings |
| `2` | With `--ci`: BREAKING findings present (dry-run usage errors also exit 2) |
| `3` | With `--ci`: scanner error |

**Example**

```bash
foundry migrate ./legacy-qnx7 --ci
```

### `foundry analyze`

Lint QNX buildfiles and analyze slog2 logs for errors, unsafe capabilities, and anomalies.

**Syntax**

```bash
foundry analyze [OPTIONS] [COMMAND]
```

Subcommands: `buildfile`, `logs`.

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Success |
| `2` | CLI usage error |

**Example**

```bash
foundry analyze buildfile demo/foundry-demo.buildfile --ci
```

### `foundry analyze buildfile`

Lint a QNX .buildfile: missing/unsafe capabilities, service ordering, keyword and structure rules Gated by the services profile.

**Syntax**

```bash
foundry analyze buildfile [OPTIONS] <PATH>
```

**Flags**

| Flag | Description |
|---|---|
| `--format` | Output format (repeatable): `terminal`, `markdown`, `html`, `json`. Default: terminal (json when global `--json` set). `--ci` forces JSON |
| `--output` | Write the (single) file-format report to this path instead of stdout / `buildfile-report.*` |
| `--severity` | Minimum severity to report: `error`, `warning`, `info`, or `all` (default: `all`). Parse errors are always shown |
| `--rule` | Restrict to a rule id (repeatable), e.g. `BF-SEC-001` |
| `--ci` | CI mode: force JSON output; exit 0 = no ERROR findings, 1 = ERROR findings present, 2 = parser failure |
| `--fix-hints` | Include expanded fix hints (before/after) per finding |
| `--capabilities-db` | Path to a TOML capabilities database merged over the built-in entries |
| `--services-profile` | Services profile: `minimal`, `standard` (default), or `full`. Gates SVC rules and slogger2-missing severity |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Report rendered; with `--ci`: no ERROR findings |
| `1` | With `--ci`: ERROR findings present |
| `2` | Parser failure or unreadable buildfile |

**Example**

```bash
foundry analyze buildfile demo/foundry-demo.buildfile --ci
```

### `foundry analyze logs`

Analyze a slog2 session log: verdict (HEALTHY/DEGRADED/CRITICAL), dominant sources, burst and trend detection, timeline buckets.

**Syntax**

```bash
foundry analyze logs [OPTIONS] <PATH>
```

**Flags**

| Flag | Description |
|---|---|
| `--format` | Output format (repeatable): `terminal`, `markdown`, `html`, `json` |
| `--output` | Write the report to this path |
| `--window` | Burst-detection sliding window in seconds (default 60) |
| `--burst-threshold` | Burst-detection threshold |
| `--critical-threshold` | Critical-message threshold |
| `--component` | Restrict to a component (repeatable) |
| `--since` | Only messages since this time (ISO 8601). Requires a known boot epoch (header line or `--boot-epoch`) |
| `--boot-epoch` | System boot time as ISO 8601 or unix milliseconds; used to convert monotonic log timestamps to wall time |
| `--ci` | CI mode: exit 0 = HEALTHY, 1 = DEGRADED, 2 = CRITICAL, 3 = parse failure. Forces JSON output |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | HEALTHY |
| `1` | DEGRADED |
| `2` | CRITICAL |
| `3` | Parse failure |

**Example**

```bash
foundry analyze logs session.log --ci
```

### `foundry qemu`

Manage QEMU instances running QNX 8.0 images: boot, deploy, test, shell, status, stop.

**Syntax**

```bash
foundry qemu [OPTIONS] [COMMAND]
```

Subcommands: `boot`, `deploy`, `test`, `shell`, `status`, `stop`.

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Success |
| `1` | Error |
| `2` | CLI usage error |

**Example**

```bash
foundry qemu boot demo --image ~/images/qnx800.qcow2 --dry-run
```

### `foundry qemu boot`

Boot a QNX image under QEMU: detect architecture from the image, allocate free SSH/QMP ports, wait for SSH readiness, record instance state.

**Syntax**

```bash
foundry qemu boot [OPTIONS] [NAME]
```

**Flags**

| Flag | Description |
|---|---|
| `--image` | Path to the QNX disk or IFS image (default: `qemu.image` in config) |
| `--memory` | RAM in MiB (default: 512, minimum: 256) |
| `--bios` | aarch64 UEFI firmware (EDK2) for `-bios` |
| `--detach` | Run detached in the background (serial log file, own process group) |
| `--dry-run` | Print the QEMU command line that would be launched, without booting |
| `--timeout` | Seconds to wait for SSH readiness (default: qemu.default_timeout_s, else 60) |
| `--qemu-flag` | Extra QEMU flag, appended verbatim (repeatable) |
| `--no-kvm` | Disable hardware acceleration (force TCG) |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Instance booted (or command line printed for --dry-run) |
| `1` | Error (no image configured, QEMU missing, boot/SSH timeout) |
| `2` | Dry-run without an image (`--image` unset and no config default) |

**Example**

```bash
foundry qemu boot demo --image ~/images/qnx800.qcow2 --dry-run
```

### `foundry qemu deploy`

Copy a host binary into a running instance over SCP (instance name is positional).

**Syntax**

```bash
foundry qemu deploy [OPTIONS] [[NAME] <BINARY>]...
```

**Flags**

| Flag | Description |
|---|---|
| `--dest` | Guest destination path (default: `/tmp/<binary-basename>`) |
| `--user` | SSH username on the guest (default: root) |
| `--key` | Path to an SSH private key (default: system default) |
| `--recursive` |  |
| `--strip` |  |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Deployed |
| `1` | Error (instance not running, transfer failed) |

**Example**

```bash
foundry qemu deploy demo ./build/hello
```

### `foundry qemu test`

Deploy a binary to a running instance, execute it on the guest, and report PASS/FAIL.

**Syntax**

```bash
foundry qemu test [OPTIONS] [[NAME] <BINARY>]...
```

**Flags**

| Flag | Description |
|---|---|
| `--args` | Arguments passed to the binary on the guest |
| `--dest` | Guest destination path (default: `/tmp/<binary-basename>`) |
| `--timeout` | Maximum seconds to wait for the binary to exit (default: 30) |
| `--pass-on-exit` | Additional exit codes treated as PASS (repeatable) |
| `--env` | Environment variable for the remote run, `KEY=VALUE` (repeatable) |
| `--no-deploy` |  |
| `--capture-output` |  |
| `--user` | SSH username on the guest (deploy step; default: root) |
| `--key` | Path to an SSH private key (deploy step; default: system default) |
| `--format` | Output format: `terminal` (default) or `json` |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | PASS — guest exit code accepted |
| `1` | FAIL — guest exited non-zero or timed out |
| `2` | Deploy error |
| `3` | Connect error |

**Example**

```bash
foundry qemu test demo ./build/hello
```

### `foundry qemu shell`

Open an interactive SSH shell inside a running instance.

**Syntax**

```bash
foundry qemu shell [OPTIONS] [NAME]
```

**Flags**

| Flag | Description |
|---|---|
| `--user` | SSH username on the guest (default: root) |
| `--key` | Path to an SSH private key (default: system default) |
| `--command` | Execute a single command and exit instead of opening a shell |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Shell session ended |
| `1` | Error (instance not running) |

**Example**

```bash
foundry qemu shell demo
```

### `foundry qemu status`

Report instance state (READY/STOPPED, pid, ports); stale state with a dead pid is recovered to STOPPED.

**Syntax**

```bash
foundry qemu status [OPTIONS] [NAME]
```

**Flags**

| Flag | Description |
|---|---|
| `--logs` |  |
| `--format` | Output format: `terminal` (default) or `json` (NDJSON) |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Success |

**Example**

```bash
foundry qemu status
```

### `foundry qemu stop`

Stop an instance gracefully (QMP powerdown, then SIGTERM/SIGKILL escalation), updating its state file.

**Syntax**

```bash
foundry qemu stop [OPTIONS] [NAME]
```

**Flags**

| Flag | Description |
|---|---|
| `--force` |  |
| `--timeout` | Graceful shutdown budget in seconds (default 15) |
| `--all` |  |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Stopped |
| `1` | Error (instance not running) |

**Example**

```bash
foundry qemu stop demo
```

### `foundry trace`

Capture QNX kernel traces from a guest and analyze .kev files on the host via traceprinter.

**Syntax**

```bash
foundry trace [OPTIONS] [COMMAND]
```

Subcommands: `capture`, `summary`, `check`.

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Success |
| `1` | Error |
| `2` | CLI usage error |

**Example**

```bash
foundry trace summary trace.kev
```

### `foundry trace capture`

Start tracelogger on a running instance for a bounded duration and retrieve the .kev file to the host.

**Syntax**

```bash
foundry trace capture [OPTIONS] [NAME]
```

**Flags**

| Flag | Description |
|---|---|
| `--host` | Explicit target `user@host[:port]` instead of a QEMU instance |
| `--duration` | Capture duration in seconds (1–300, default 10) |
| `--events` | Event class to enable (repeatable): SCHEDULER, INTERRUPT, PROCESS, SYSTEM, KER. Default: SCHEDULER INTERRUPT KER |
| `--output-dir` | Host directory for the retrieved .kev (default: cwd) |
| `--remote-path` | .kev path on the target (default /tmp/foundry-trace.kev) |
| `--no-retrieve` |  |
| `--traceprinter-path` | Path to the host `traceprinter` binary (informational here; used by summary/check resolution) |
| `--format` | Output format: `terminal` (default) or `json` |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Trace captured (and retrieved unless --no-retrieve) |
| `1` | Error (instance not running, capture/retrieve failed) |

**Example**

```bash
foundry trace capture demo --duration 10
```

### `foundry trace summary`

Summarize a .kev file: event counts by class/type, dominant events, time buckets.

**Syntax**

```bash
foundry trace summary [OPTIONS] <KEV_FILE>
```

**Flags**

| Flag | Description |
|---|---|
| `--format` | Output format: `terminal` (default), `markdown`, or `json` |
| `--top-n` | Top event types to list (default 10) |
| `--log-file` | slog2 log file to include in a combined report (spec 9.8) |
| `--traceprinter-path` | Path to the host `traceprinter` binary |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Summary rendered |
| `1` | traceprinter not found on the host |
| `2` | .kev file missing or unreadable |

**Example**

```bash
foundry trace summary trace.kev
```

### `foundry trace check`

Run anomaly checks TC-001..TC-006 over a .kev file and report a NORMAL/WARNING/ANOMALY verdict.

**Syntax**

```bash
foundry trace check [OPTIONS] <KEV_FILE>
```

**Flags**

| Flag | Description |
|---|---|
| `--format` | Output format: `terminal` (default) or `json` |
| `--ci` |  |
| `--traceprinter-path` | Path to the host `traceprinter` binary |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | NORMAL |
| `1` | WARNING findings |
| `2` | ANOMALY findings |
| `3` | Parse failure, missing .kev, or traceprinter not found |

**Example**

```bash
foundry trace check trace.kev --ci
```

### `foundry dashboard`

Live full-screen terminal dashboard: doctor verdict, QEMU instances, port job, and build results, refreshed by background pollers.

**Syntax**

```bash
foundry dashboard [OPTIONS]
```

**Flags**

| Flag | Description |
|---|---|
| `--refresh-ms` | Minimum ms between re-renders (100–5000, default 500) |
| `--instance` | Focus the QEMU Instances panel on this instance name |
| `--port-job` | Focus the Port Job panel on this job id |
| `--no-doctor` |  |
| `--theme` | Color theme: `dark` (default), `light`, or `mono` |
| `--log` | Write dashboard activity log (JSON lines) to this path |
| `--perf` |  |

**Exit codes**

| Code | Meaning |
|---|---|
| `0` | Clean quit (q / Esc) |
| `1` | No interactive terminal available |
| `2` | Invalid flag value (validated before the TTY check) |

**Example**

```bash
foundry dashboard --refresh-ms 1000
```

> [!NOTE]
> Requires an interactive terminal (minimum 80x24). The global --json flag does not apply.
<!-- GENERATED:END command-reference -->

</details>

## Architecture

```mermaid
graph LR
  CLI["foundry CLI<br/>(9 commands)"]
  CFG["foundry-core<br/>config · host · qcc · git · ssh · reports"]
  DOC["doctor"]
  SCA["scaffold"]
  POR["port"]
  MIG["migrate"]
  ANA["analyze"]
  QEM["qemu"]
  TRA["trace"]
  DAS["dashboard"]
  LIB["libqnxcompat<br/>(C11, target-side)"]
  STATE["state files<br/>(XDG data dir)"]
  CLI --> DOC
  CLI --> SCA
  CLI --> POR
  CLI --> MIG
  CLI --> ANA
  CLI --> QEM
  CLI --> TRA
  CLI --> DAS
  DOC --> CFG
  SCA --> CFG
  POR --> CFG
  MIG --> CFG
  ANA --> CFG
  QEM --> CFG
  TRA --> CFG
  DAS --> CFG
  POR --> LIB
  POR --> STATE
  QEM --> STATE
  STATE --> DAS
```

All modules share one CLI entry point and the four-layer configuration
system in `foundry-core` (defaults → TOML file → environment → flags).
`foundry port` is the most complex module and optionally coordinates with
`foundry qemu` for the deployment and smoke-test stages.
`foundry dashboard` reads state files produced by the other modules — it
has no unique data sources of its own. `libqnxcompat` is a C library
compiled by the host QNX toolchain and linked into projects being ported;
it is deliberately *not* linked into the Foundry binary itself. The deep
dive — data flows, design decisions, extension points — lives in
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Tech stack

| Technology | Role | Why chosen |
|---|---|---|
| Rust workspace (6 crates + CLI) | The host binary | One static, dependency-free executable; memory safety without a runtime; toolchain pinned (`rust-toolchain.toml`, 1.94.0) so builds are reproducible |
| clap | CLI parsing | Derive API keeps parsing, `--help`, and the generated reference in sync; usage errors exit `2` everywhere |
| serde + toml | Config and reports | The four-layer config (defaults → file → env → flags) and JSON reports are the CI contract for every module |
| anyhow + thiserror | Error handling | Typed errors in libraries, human-readable context with a remedy at the CLI boundary — cryptic errors are treated as bugs |
| tracing | Logging | Structured logs to stderr (`-v`/`-vv`/`-vvv`); stdout stays clean for reports and `--json` |
| Token-aware patcher (`foundry-port`) | Source rewriting | Deterministic, guard-aware edits driven by matched diagnostics — including suppressing fixes inside `#ifdef __linux__` branches — with no C parser dependency, keeping the pure-Rust build hermetic; the rebuild loop verifies every edit |
| git CLI (via `foundry-core`) | Clone, branches, patch sets | Auditable subprocess operations with no native libgit2 build dependency; commit-per-iteration patch sets that apply cleanly with `git am` |
| ratatui + crossterm | Dashboard TUI | Differential rendering and sub-frame updates; proven in production TUIs |
| tokio | Async runtime | Four independent dashboard pollers feed panels over channels without blocking input; also drives `migrate --watch` |
| Tera | Scaffold templates | Manifest-driven templates (`app`/`resmgr`/`service`/`port`) with structural tests per template |
| C11 (`libqnxcompat`) | Target-side compatibility | QNX developers contribute in C with `qcc`; static + shared outputs; keeps Linux APIs (`epoll`, `eventfd`, `timerfd`, …) source-compatible on QNX 8.0 |

## Build instructions

> [!NOTE]
> The Foundry binary itself builds and runs on any host **without** a QNX
> SDP. The SDP is only required to compile generated scaffold projects,
> verify ported code, boot QEMU guests, or use `traceprinter`.

### Track A — Pre-built binary (Linux x86_64)

Prebuilt binaries are attached to [GitHub Releases](https://github.com/bhuwanb23/qnx-foundry/releases)
for each tagged version:

```bash
cd /tmp
curl -LO https://github.com/bhuwanb23/qnx-foundry/releases/latest/download/foundry-x86_64-unknown-linux-gnu.tar.gz
curl -LO https://github.com/bhuwanb23/qnx-foundry/releases/latest/download/SHA256SUMS
sha256sum -c SHA256SUMS
tar -xzf foundry-x86_64-unknown-linux-gnu.tar.gz
install -m 0755 foundry ~/.local/bin/foundry
foundry doctor --offline
```

### Track B — Build from source

Requires Rust 1.94 (pinned; `rustup` reads `rust-toolchain.toml`
automatically), plus a C toolchain only if you also build `libqnxcompat`
with `qcc` on an SDP host. Windows can build the CLI but cannot host the
SDP — QNX work needs a Linux or macOS host.

```bash
git clone https://github.com/bhuwanb23/qnx-foundry.git
cd qnx-foundry
cargo build --release --locked        # ~2-4 min cold, <30 s warm
./target/release/foundry doctor --offline
```

Optionally, the target-side compatibility library (SDP host only):

```bash
make -C libqnxcompat       # produces static + shared libqnxcompat.a/.so
```

## Status & honesty

Phases 0–12 of the [master plan](docs/plan/master_plan.md) are built —
core services, doctor, scaffold, `libqnxcompat`, porter, migration
scanner, analyze, QEMU manager, trace, dashboard, demo workloads, and the
integration-test suite ([registry](docs/testing/integration-test-registry.md)).
Phase 13 (this documentation) lands with the same release. What remains
open is verification, not features: the SDP-gated paths (`qcc` compiles,
real QEMU boots, `traceprinter`) run only on a licensed QNX 8.0 host.
Every such path is verified offline where possible (mock environments,
canned diagnostics, dry runs, stub binaries) and cleanly gated where not —
nothing returns fake success. The one-pass procedure for an SDP host is
the [SDP verification runbook](docs/testing/sdp-verification-runbook.md);
Phase 16 hardening (porter trials against real libraries, macOS host,
performance) follows after.

## Contributing

- Run the offline suite before opening a PR: `cargo test --workspace`
  (SDP/QEMU-dependent tests skip themselves when their tier is absent).
- Add a port rule by following the step-by-step in
  [docs/RULES.md](docs/RULES.md) — rule, fixture plant, and coverage test
  land together, and the drift guards keep the tables honest.
- Report bugs and request templates/features via GitHub issues (templates
  provided in `.github/ISSUE_TEMPLATE/`).
- Full process: [CONTRIBUTING.md](CONTRIBUTING.md) ·
  [Code of Conduct](CODE_OF_CONDUCT.md).

## Documentation

- [Codelab](docs/CODELAB.md) — port a Linux library to QNX 8.0, step by step
- [Architecture](docs/ARCHITECTURE.md) — system design, data flows, design decisions
- [Port rules database](docs/RULES.md) — all 37 rules, before/after fixes, coverage matrix
- [SDP verification runbook](docs/testing/sdp-verification-runbook.md) — verifying the SDP-gated paths on a licensed host
- [Integration test registry](docs/testing/integration-test-registry.md) — every `IT-*` test, class, and verdict
- [Developer environment](docs/dev-environment.md) — supported hosts and SDP setup
- [Completion audit](docs/architecture/completion-audit.md) — phase-by-phase status, what is verified where

## Licence & acknowledgements

Apache License 2.0 — see [LICENSE](LICENSE) and [NOTICE](NOTICE). Chosen
over MIT for its explicit patent grant (it matters in embedded and
automotive) and over GPL to keep commercial adoption open.

Built on the Rust ecosystem: [clap](https://github.com/clap-rs/clap),
[serde](https://github.com/serde-rs/serde),
[ratatui](https://github.com/ratatui/ratatui),
[tokio](https://github.com/tokio-rs/tokio),
[tracing](https://github.com/tokio-rs/tracing),
[Tera](https://github.com/Keats/tera), and
[anyhow](https://github.com/dtolnay/anyhow) — thank you.

QNX, QNX SDP, and io-sock are trademarks of QNX Software Systems. This
project is an independent open-source tool and is not affiliated with or
endorsed by QNX. Built for the **QNX Global Hackathon 2026** (Developer
Tooling & Host Tools category).
