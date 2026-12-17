# QNX Foundry Architecture

The technical deep-dive behind the [README](../README.md): how the system
is put together, how data moves through it, why the key decisions were
made, and where a contributor should hook in. For the rules themselves
see [RULES.md](RULES.md); for a hands-on walkthrough see the
[codelab](CODELAB.md); for phase-by-phase implementation records see
[`docs/architecture/`](architecture/completion-audit.md).

## 1. System overview

QNX Foundry is a Cargo workspace of six Rust crates plus one C library:

| Crate | Contents |
|---|---|
| `foundry-cli` | The `foundry` binary: argument parsing and per-command dispatch. Deliberately thin — it delegates to the feature crates. |
| `foundry-core` | Shared services: four-layer config, doctor checks, `qcc` wrapper, git service, SSH/SCP executor, QEMU state manager, trace parsing, scaffold engine, logging, report rendering. |
| `foundry-port` | The Linux→QNX porter: 37-rule database, matcher, token-aware patcher, convergence loop, 12-stage pipeline, reports and patch sets. |
| `foundry-migrate` | QNX 7.x→8.0 scanner: 59 patterns, effort scoring, watch mode. |
| `foundry-analyze` | Buildfile linter and slog2 log analyzer. |
| `foundry-dashboard` | The ratatui TUI: four background pollers feeding one render loop. |
| `libqnxcompat/` | Standalone C11 compatibility library for the QNX target (not linked into the binary). |

Each feature crate is usable as a library — the integration tests drive
`foundry-port`'s matcher in-process, for example. This is a library
collection with a CLI entry point, not a monolith with a CLI skin.

```mermaid
graph LR
  BIN["foundry binary<br/>foundry-cli"]
  CFG["Config resolution<br/>defaults → file → env → flags"]
  DISP["Module dispatch<br/>9 commands"]
  CORE["foundry-core<br/>shared services"]
  MOD["Feature crates<br/>port · migrate · analyze · dashboard"]
  OUT["Output layer<br/>terminal · json · markdown · html"]
  STATE["State files<br/>XDG data dir"]
  BIN --> CFG
  CFG --> DISP
  DISP --> CORE
  DISP --> MOD
  MOD --> CORE
  CORE --> OUT
  MOD --> OUT
  CORE --> STATE
  MOD --> STATE
```

**Offline-first is the organizing principle.** Every module that can work
without a live QNX system does: `port` patches sources without QEMU or
even `qcc` (its matcher/patcher is exercised entirely in-process by the
tests); `migrate` and `analyze` need neither SDP nor target; `doctor`
reports what is missing instead of failing opaquely. An SDP, a QEMU image,
or `traceprinter` are required only when the task genuinely demands them
(compilation, booting, trace capture) — and every such path is gated with
an actionable error, never a fake success. The test tiers mirror this
model: tests are classified by dependency and *skip* (not fail) when the
tier's prerequisites are absent.

## 2. Component breakdown

Each module follows the same contract: **responsibility** (what it owns
and does not own), **internal architecture**, **state produced** (the
data contracts other modules read), and **configuration surface**
(the keys it reads — see §4 for the full table).

### 2.1 `foundry doctor` (Phase 2)

- **Responsibility:** 39 environment checks in 9 groups (environment
  variables, SDP 8.0 installation, QNX compiler, utilities, Rust
  toolchain, QEMU, host tools, resources, licences). Owns the verdict:
  READY (`0`) / PARTIAL (`1`) / NOT_READY (`2`), derived from check
  severities. Offers `--fix` repairs for automatable problems.
- **Internal architecture:** the nine check groups run as concurrent
  futures combined with `tokio::join!`; Layer-2 groups are gated on
  Layer-1 results (no `QNX_HOST` → SDP checks skip with a reason, they
  do not fail noisily). The whole run completes in well under 3 s
  (guarded by IT-DOCTOR-007).
- **State produced:** none — doctor is stateless by design. Its JSON
  (`verdict`, `summary`, `checks[]`, `environment`) is the contract CI
  consumes.
- **Configuration surface:** `qnx.*` (paths, arch, variant), plus the
  `FOUNDRY_MOCK_ENV` descriptor seam used only by tests.

### 2.2 `foundry scaffold` (Phase 3)

- **Responsibility:** generate complete, buildable-by-construction QNX
  8.0 project trees (`app`, `resmgr`, `service`, `port`) from Tera
  templates, for CMake or Make. Owns template correctness; whether the
  result compiles is the SDP host's answer, which `--build-test`
  reports inline instead of assuming.
- **Internal architecture:** a manifest-driven engine in
  `foundry-core::scaffold` — template selection, variable substitution,
  name validation, optional `git init`, and an environment pre-check
  that warns (but still generates) when the SDP is absent. Templates
  carry structural landmarks (resmgr init order, `slog2_register`,
  channel/pulse boilerplate) asserted by tests.
- **State produced:** the project tree itself, plus a
  `.foundry-scaffold.txt` version record.
- **Configuration surface:** `output.format`, `git.*` (author for
  `git init`).

### 2.3 `foundry port` (Phase 5)

- **Responsibility:** the 12-stage pipeline in §3.1. Owns everything
  between "URL or path" and "patch set + report": clone, build-system
  detection, QNX toolchain generation, builds, error parsing, the
  37-rule matcher, the patcher, convergence, optional QEMU deploy and
  smoke test, and report/patch generation.
- **Internal architecture:** stages are typed (`Stage` enum) with a
  `PortState` carried through; diagnostics become fingerprints
  (file + line + message hash) compared set-wise each iteration —
  `Success` (empty), `Progress` (strict subset), `Stall` (identical),
  `Regression` (new fingerprints; the §5.11.3 handler reverts the
  offending fixes). The patcher is a targeted token-aware editor driven
  by matched diagnostics, guard-aware: edits inside `#ifdef __linux__`
  branches are suppressed and reported (`suppressed_by_guard`) rather
  than "fixed". See [RULES.md](RULES.md) for the rule model.
- **State produced:** the port workspace under
  `<data-dir>/qnx-foundry/workspaces/<repo>-<hash>/` — the clone on a
  `qnx-port` branch (one commit per iteration), job state, and
  `report/` artifacts (terminal/Markdown/HTML/JSON + PR description).
  The dashboard's Port Job panel tails this state.
- **Configuration surface:** `port.max_iterations`, `port.strategy`,
  `port.boot_qemu_after`, `port.run_smoke_tests`, `qnx.*`, `git.*`.

### 2.4 `foundry migrate` (Phase 6)

- **Responsibility:** scan QNX 7.x code for 8.0 breakage — 59 patterns
  in 10 categories (networking io-pkt→io-sock, interrupts, QNET,
  utilities, libc, procnto, logging slogger1→slogger2, audio, drivers,
  misc) — and score the effort (`5·breaking + 2·warning` → CLEAN /
  MINOR / MODERATE / Significant / MAJOR).
- **Internal architecture:** a dual-engine scanner (regex + structural
  matching with co-location dedup, e.g. NET-006 folds under NET-001).
  `--watch` keeps a session baseline and reports per-cycle deltas
  (`Introduced: N`); `--checklist` renders the deduped action list;
  `--ci` maps findings to exits `0/1/2`, scanner errors to `3`.
- **State produced:** none on disk by default; reports go to stdout or
  `--output`. Watch baselines are in-memory session state.
- **Configuration surface:** mostly read-only here; `output.*`.

### 2.5 `foundry analyze` (Phase 7)

- **Responsibility:** two tools. `buildfile` lints QNX buildfiles
  (capability declaration vs. required set, unsafe `capabilities=ALL`,
  service ordering, slogger2 presence; verdicts CLEAN/WARNINGS/UNSAFE).
  `logs` analyzes slog2 session logs (HEALTHY/DEGRADED/CRITICAL,
  dominant source, burst and trend detection over time buckets).
- **Internal architecture:** a buildfile parser producing logical lines
  plus an include chain, then a rule engine (DEP/SEC/SVC/STR/BP
  categories) gated by the services profile (`minimal`/`standard`/`full`)
  and an overridable capabilities database. Log analysis is
  statistical: per-source counts, burst windows, monotonic-trend tests.
- **State produced:** reports only (stdout or `--output`).
- **Configuration surface:** `output.*`; capabilities DB and profile are
  per-invocation flags.

### 2.6 `foundry qemu` (Phase 8)

- **Responsibility:** instance lifecycle — `boot`, `deploy`, `test`,
  `shell`, `status`, `stop` — with per-instance state files, port
  allocation, architecture detection from the image (ELF/IFS magic),
  and SSH-readiness polling with backoff.
- **Internal architecture:** a `QemuManager` over a `VmBackend`
  (real QEMU or dry-run), `InstanceStore` JSON files under the state
  dir (overridable with `FOUNDRY_STATE_DIR`), and an `SshExecutor`
  (system `ssh`/`scp`) shared with `trace` and `port` deploy. Ports are
  allocated by test-bind-then-release; stale state (recorded pid
  provably dead) is recovered to `STOPPED` with `pid: null` rewritten.
- **State produced:** `<state-dir>/qnx-foundry/instances/<name>.json`
  (status, pid, SSH/QMP ports, memory, arch) — the dashboard's QEMU
  panel and `trace`/`port` read exactly this.
- **Configuration surface:** `qemu.*` (binary paths, image, memory,
  ports, timeouts, extra flags), `ssh.*`.
- **Host networking:** user-mode NAT (`-netdev user` + `hostfwd`)
  on every host OS — no bridge/tap interfaces, so no setuid helper
  or elevated setup is needed (macOS bridge networking would
  require one and is deliberately not used). Acceleration is
  `-accel kvm|hvf|whpx|tcg` by host: on macOS, Hypervisor.framework
  (HVF) is selected automatically when supported (`foundry doctor`
  probes `kern.hv_support`, spec §16.4.3).

### 2.7 `foundry trace` (Phase 9)

- **Responsibility:** capture tracelogger traces from a guest
  (`capture` with an event-class set and bounded duration) and analyze
  `.kev` files host-side (`summary`, anomaly `check` TC-001..TC-006)
  by driving the SDP's `traceprinter`.
- **Internal architecture:** guest execution goes through the shared
  `SshExecutor`; host parsing shells `traceprinter -l <kev>` and parses
  `timestamp_ns cpu CLASS TYPE payload` lines into a typed event model.
  Exit-code contracts differ per subcommand (see the README reference)
  because "no traceprinter", "no file", and "anomaly found" are
  different operational facts.
- **State produced:** the retrieved `.kev` on the host (default cwd)
  and a verdict cache in the state dir.
- **Configuration surface:** `qemu.*`/`ssh.*` for capture;
  `--traceprinter-path` for analysis.

### 2.8 `foundry dashboard` (Phase 10)

- **Responsibility:** one full-screen view assembling every other
  module's state: doctor verdict (auto-refreshed every 30 s unless
  `--no-doctor`), QEMU instances, port job progress, build results.
  It owns no data sources of its own.
- **Internal architecture:** four tokio poller tasks (health, QEMU,
  port watcher, build watcher) publish snapshots over channels; the
  render loop draws only when the dirty flag is set and the refresh
  interval has elapsed (`--refresh-ms`, default 500, range 100–5000),
  so input never blocks behind a render. A panic hook restores the
  terminal before propagating.
- **State produced:** optional JSON-lines activity log (`--log`).
- **Configuration surface:** `output.color`; theme/refresh are flags.

### 2.9 `libqnxcompat` (Phase 4)

- **Responsibility:** source-level Linux API compatibility for QNX 8.0
  on the target: `epoll`, `eventfd`, `timerfd`, `memfd_create`,
  `getrandom`, `accept4`, `pipe2` pass-through, `MSG_NOSIGNAL`,
  socket-type flags, and CPU affinity. It is a complement to
  `foundry port`'s shim strategy, usable standalone.
- **Internal architecture:** C11, no allocation in hot paths, thread-
  safe, every resource freed on `close()` (a weak `close()` interposer
  releases library state). The technically hardest piece is the
  **timerfd bridge**: each timerfd gets a dedicated background thread
  arming a QNX `timer_create` timer with pulse delivery; expirations
  are counted and surfaced through a pipe read-end, which is what makes
  the fd correctly `poll()`/`select()`/`epoll`-readable. epoll keeps a
  per-instance interest list and last-seen event state to approximate
  edge-triggered semantics over QNX `ionotify`. Known semantic
  differences per API are documented in
  [`libqnxcompat/README.md`](../libqnxcompat/README.md).
- **State produced:** `libqnxcompat.a` and `.so` via `make` under `qcc`.
- **Configuration surface:** none — it is a library, not a service.

## 3. Data flows

### 3.1 The porting pipeline

```mermaid
sequenceDiagram
  participant U as User
  participant P as foundry port
  participant G as git CLI
  participant Q as qcc toolchain
  participant M as Rule matcher
  participant X as Patcher
  U->>P: port <url-or-path>
  P->>P: Stage 1-3 validate, clone, detect build system
  G-->>P: clone on qnx-port branch
  P->>Q: Stage 4-5 toolchain file + initial build
  Q-->>P: raw compiler stderr
  P->>P: Stage 6 parse diagnostics
  P->>M: Stage 7 match errors (37 rules)
  M-->>P: ordered fix plan
  loop Convergence loop (max_iterations)
    P->>X: Stage 8 apply fixes (guard-aware)
    X-->>P: edited files, commit per iteration
    P->>Q: Stage 9 rebuild
    Q-->>P: new diagnostics
    P->>P: fingerprint compare: progress / stall / regression (revert)
  end
  P->>P: Stage 10-11 optional QEMU deploy + smoke test
  P->>P: Stage 12 report + patch set
  P-->>U: verdict, report paths, exit code
```

### 3.2 Dashboard data flow

Pollers never share memory with the modules they observe; they re-read
the same state files a human would inspect, which is why the dashboard
works across terminals and shells.

```mermaid
sequenceDiagram
  participant S as State files on disk
  participant P1 as Health poller (30 s)
  participant P2 as QEMU poller
  participant P3 as Port watcher
  participant P4 as Build watcher
  participant C as mpsc channels
  participant R as Render loop
  participant T as Terminal (ratatui)
  P1->>S: re-run doctor checks
  S-->>P1: verdict snapshot
  P2->>S: read instances/*.json
  P3->>S: tail port job state
  P4->>S: tail build results
  P1->>C: publish snapshot
  P2->>C: publish snapshot
  P3->>C: publish snapshot
  P4->>C: publish snapshot
  C-->>R: dirty flag set
  R->>R: refresh interval elapsed?
  R->>T: draw diff only
```

### 3.3 QEMU lifecycle

```mermaid
sequenceDiagram
  participant U as User
  participant Q as foundry qemu
  participant V as QEMU process
  participant G as QNX guest
  participant S as Instance store
  U->>Q: qemu boot name --image img
  Q->>Q: detect arch, allocate ports (test-bind)
  Q->>V: spawn qemu-system-* with flags
  Q->>G: poll SSH with backoff until ready
  Q->>S: write READY state (pid, ports)
  U->>Q: qemu deploy / test
  Q->>V: scp binary, ssh execute
  V-->>Q: guest exit code
  Q-->>U: PASS / FAIL verdict
  U->>Q: qemu stop name
  Q->>V: QMP powerdown
  V-->>Q: process exit (else SIGTERM, then SIGKILL)
  Q->>S: mark STOPPED, pid null
```

## 4. Cross-cutting concerns

### Configuration

Four layers, in increasing precedence: built-in defaults → TOML file
(`$FOUNDRY_CONFIG` or the platform config dir) → environment (`QNX_*`
variables fill still-unset values first, then `FOUNDRY_*` overrides) →
CLI flags. Resolution records its sources (`ConfigSource`), so
`foundry config show` can explain where every value came from. The TOML
schema, generated from the `*Config` structs in
`crates/foundry-core/src/config/mod.rs`:

<!-- GENERATED:BEGIN config-keys -->
Generated from the `*Config` structs in `crates/foundry-core/src/config/mod.rs` by `scripts/generate-docs.py`. Keys are TOML paths; precedence is defaults < file < environment < CLI flags.

| Key | Type | Default |
|---|---|---|
| `qnx.sdp_root` | path (optional) | `None` |
| `qnx.host_dir` | path (optional) | `None` |
| `qnx.target_dir` | path (optional) | `None` |
| `qnx.license_file` | path (optional) | `None` |
| `qnx.arch` | Arch | `Arch::default()` |
| `qnx.variant` | string | `"le".to_string()` |

| `qemu.qemu_x86_64` | path | `PathBuf::from("qemu-system-x86_64")` |
| `qemu.qemu_aarch64` | path | `PathBuf::from("qemu-system-aarch64")` |
| `qemu.image` | path (optional) | `None` |
| `qemu.memory_mb` | integer | `2048` |
| `qemu.ssh_port` | integer | `2222` |
| `qemu.headless` | bool | `true` |
| `qemu.default_arch` | Arch (optional) | `None` |
| `qemu.aarch64_bios_path` | path (optional) | `None` |
| `qemu.default_memory_mb` | integer (optional) | `None` |
| `qemu.default_timeout_s` | integer (optional) | `None` |
| `qemu.default_user` | string (optional) | `None` |
| `qemu.extra_flags` | list of strings | `Vec::new()` |
| `qemu.burst_threshold` | integer (optional) | `None` |

| `ssh.user` | string | `"root".to_string()` |
| `ssh.key` | path (optional) | `None` |
| `ssh.connect_timeout_secs` | integer | `10` |
| `ssh.retries` | integer | `3` |

| `port.max_iterations` | integer | `8` |
| `port.strategy` | Strategy | `Strategy::default()` |
| `port.boot_qemu_after` | bool | `false` |
| `port.run_smoke_tests` | bool | `true` |

| `output.format` | OutputFormat | `OutputFormat::Human` |
| `output.color` | ColorChoice | `ColorChoice::default()` |
| `output.log_level` | Level | `Level::Warn` |
| `output.report_dir` | path | `PathBuf::from("reports")` |

| `git.author_name` | string (optional) | `None` |
| `git.author_email` | string (optional) | `None` |
| `git.auto_push` | bool | `false` |
| `git.shallow` | bool | `true` |
<!-- GENERATED:END config-keys -->

One resolution subtlety worth knowing: `qemu boot` takes its memory
from `--memory`, else `qemu.default_memory_mb`, else 512 MiB — the
`qemu.memory_mb` key above is the manager-level default used by other
paths. The generated table describes the structs; this paragraph
describes the boot path.

### Logging

`tracing` with a subscriber writing to **stderr** (stdout stays clean
for reports and `--json`). Verbosity comes from configuration:
`-v` (info), `-vv` (debug), `-vvv` (trace), or `output.log_level`. At
the default level only user-facing lines appear; at debug/trace the
pipeline decisions (rule matches, suppressions, convergence verdicts,
state transitions) are logged, so a confusing result can be re-run with
`-vv` and explained. Note: `RUST_LOG` is intentionally *not* consulted —
one knob (config verbosity) keeps CI logs and local runs identical.

### Error handling

The rule: **every error that reaches the user says what went wrong and
what to do about it.** Library crates use `thiserror` typed errors
(matchable by callers — pipeline outcomes are values, not strings);
the CLI boundary converts with `anyhow` context chains
("`qcc` compiler not found on PATH; run `foundry doctor`"). Exit codes
are part of each module's contract (see the README reference) and are
tested, not implied.

### Output formats

Every module populates a report-shaped result (findings, verdict,
metadata, summary counts) and hands it to a renderer. The formats each
module actually supports — verified against `--help`, not aspirational:

| Module | terminal | json | markdown | html |
|---|---|---|---|---|
| doctor | yes | `--json` | — | — |
| scaffold | yes | `--json` | — | — |
| port | yes | report file | report file | report file |
| migrate | yes | `--format` / `--output` | `--format` | `--format` |
| analyze buildfile | yes | `--format` / `--ci` | `--format` | `--format` |
| analyze logs | yes | `--format` / `--ci` | `--format` | `--format` |
| qemu | yes | `--json` (status/test) | — | — |
| trace | yes | `--format` | — | — |
| dashboard | TUI | — | — | — |

## 5. Key design decisions

Each entry follows Decision / Context / Rationale / Consequences.

**1. Single static binary.** *Context:* QNX developers already juggle a
large SDP install; Python/Node runtimes add version friction.
*Rationale:* compile everything in; `cargo build --release` produces one
copyable binary. *Consequences:* larger binary (~15–20 MB stripped),
zero install friction; `libqnxcompat` stays a separate C artifact
because it runs on the target, not the host.

**2. Targeted token patcher, not a full C parser.** *Context:* source
rewrites need structural awareness — a naive `sed` corrupts string
literals and macro bodies. *Rationale:* the pure-Rust dependency policy
(hermetic builds, no C toolchain needed for the host binary) rules out
bundling a C parser grammar; instead the patcher performs token-aware,
line-scoped edits driven only by matched diagnostics, knows about
`#ifdef __linux__` guard regions, and every edit is verified by the
rebuild loop. *Consequences:* fixes are narrower than a whole-program
rewrite (that is the point — upstreamable diffs), and anything the
patcher cannot express structurally is reported as a remaining issue
rather than guessed at.

**3. git CLI over libgit2.** *Context:* the pipeline needs clone,
branch, commit-per-iteration, and patch-set generation.
*Rationale:* subprocess git is auditable (visible in `-vv` logs),
needs no native build dependency, and matches the `git am` workflow
users already trust for applying the output. *Consequences:* git must
exist on PATH for the clone/branch steps (doctor checks this); atomic
multi-repo transactions are the caller's problem, acceptable for a
single-repo pipeline.

**4. State files over in-process state.** *Context:* the dashboard must
observe modules running in other terminals, and CI must inspect results
after the fact. *Rationale:* JSON state files in the XDG data dir
(instances, port jobs, build results) are the integration surface.
*Consequences:* modules run independently and state is always
inspectable with `cat`; formats must be versioned and tolerant of
stale/dead entries (hence stale-pid recovery).

**5. ratatui for the TUI.** *Context:* a live dashboard needs
non-blocking rendering. *Rationale:* immediate-mode API with
differential output; proven in production TUIs. *Consequences:*
explicit app-state management and a dirty-flag render gate — measured
in poller snapshots, rendered at most every `--refresh-ms`.

**6. Fingerprint-set convergence with revert.** *Context:* fix loops
can stall or make builds worse; byte-identical transpilation-style
rewrites are not attempted. *Rationale:* comparing diagnostic
*fingerprint sets* (file+line+message) distinguishes progress (strict
subset), stall (identical), and regression (new fingerprints) without
arbitrary numeric thresholds; regressions roll back the offending
iteration's fixes and continue, bounded by `max_iterations`.
*Consequences:* a fix that temporarily swaps one error for another is
treated as regression and reverted — occasionally conservative, always
explainable from the report's iteration history.

**7. Tiered tests that skip, not fail.** *Context:* most contributors
have no SDP licence. *Rationale:* classify tests offline/toolchain/
online; absent tiers skip with a message. *Consequences:* CI on a plain
runner is fully meaningful, and SDP-host verification is an explicit,
documented pass (the runbook), not a surprise.

**8. Rust on the host, C on the target.** *Context:* the binary runs on
Linux/macOS; the compat library runs on QNX. *Rationale:* Rust for the
host tool's safety/velocity; C for `libqnxcompat` because QNX
developers live in the C/`qcc` world and contribute fixes there.
*Consequences:* two build systems (`cargo`, `make` under `qcc`), kept
strictly separate — the binary never links the library.

**9. Offline-first modules.** *Context:* many QNX Everywhere users
have no bootable image or full SDP handy. *Rationale:* a scan, lint, or
scaffold must not require infrastructure it doesn't use.
*Consequences:* SDP-gated steps surface as clear, gated errors with
dry-run/mock/stub verification paths in tests.

**10. Explicit QNX 8.0 targeting.** *Context:* 7.x→8.0 is the painful,
current migration. *Rationale:* rules, templates, patterns, and docs
target SDP 8.0 only; 7.x is the *input* to the migrator, never a build
target. *Consequences:* users remaining on 7.x get migration value but
not porting value — a deliberate scope line, documented in §7.

## 6. Extension points

**Adding a port rule.** Add a `Rule` entry in `all_rules()`
([`crates/foundry-port/src/rules.rs`](../crates/foundry-port/src/rules.rs)):
error fingerprint patterns (regex with named captures), a `FixAction`
for patch mode and optionally a shim variant, category, confidence,
cascade symbols, upstream-safety. Then plant the violation in
`tests/fixtures/linux-fixture-project/` (one row in
`fixture-manifest.md`), and the in-process coverage test plus the
generated tables in [RULES.md](RULES.md) pick it up automatically —
the full walkthrough is RULES.md §"Adding a new rule".

**Adding a scaffold template.** Add a template directory with a
manifest (name, description, variables, post-generation steps) under
the scaffold templates in `foundry-core`, register the `TemplateKind`,
and add structural-landmark tests in the scaffold integration suite.
The wizard picks new templates up from the same registry.

**Adding a migrate pattern.** Register the pattern in
`foundry-migrate`'s pattern table with its ID (`CAT-NNN`), category,
severity, and effort weight; add a firing sample to
`tests/fixtures/qnx7-fixture/` (the IT-MIGRATE-001 test asserts all 59+
IDs appear) and calibrate against `band-*` fixtures if the score math
changes.

**Adding an analyze rule.** Buildfile rules live in the DEP/SEC/SVC/
STR/BP categories with a detection function over the parsed logical
lines and a finding carrying severity + fix hint; register it and add
a planted case to `tests/fixtures/buildfiles/`. Log-analysis changes
land in the verdict/burst/trend computation with a fixture under
`tests/fixtures/logs/`.

In all four cases the contract is the same: **implementation, fixture,
test, and generated docs in one change** — the drift guards fail CI
otherwise.

## 7. Known limitations

1. **Driver development is out of scope.** The QNX DDK needs kernel
   expertise that is not encoded in the rule database. `foundry port`
   will flag missing Linux driver headers but will not invent a QNX
   driver skeleton.
2. **No transitive porting.** If project A depends on library B and B
   must be ported first, the porter fixes A's own violations and
   reports unresolved symbols from B with a recommendation — it does
   not recursively port the dependency graph.
3. **libqnxcompat approximations.** Edge-triggered epoll is
   best-effort over last-seen state; timerfd timing carries pulse
   latency; `MFD_ALLOW_SEALING` is accepted but not enforced. Each
   API's exact differences are tabulated in
   [`libqnxcompat/README.md`](../libqnxcompat/README.md).
4. **Dashboard terminal requirements.** The dashboard needs an
   interactive terminal (non-TTY use exits `1` with an explanation);
   very small terminals degrade panel layout. The global `--json`
   flag is accepted but has no dashboard effect.
