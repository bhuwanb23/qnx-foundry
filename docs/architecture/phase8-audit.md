# Phase 8 audit — `foundry qemu` (§8.0–§8.13 + Definition of Done)

Status: **implemented** (2026-12-16). This audit covers the whole of
[docs/plan/phase_8.md](../plan/phase_8.md): §8.0–§8.4 (boot foundation,
shipped first), §8.5–§8.13 (deploy/test/shell/status/stop, integrations,
error communication, config), and the Definition of Done. It supersedes
the §8.0–8.4-only audit from the first pass.

Validation: full workspace `cargo test` green — foundry-core 282 passed /
1 ignored, foundry-port 146 passed, foundry-migrate 64 passed (the known
pre-existing `watch_reports_resolved_finding_after_edit` flake failed
once under parallel load and passes isolated in ~2.5 s, as documented
since Phase 6), foundry-cli / foundry-analyze / foundry-dashboard all
passed. `cargo clippy --workspace --all-targets` clean. Manual matrix on
this host (Windows, no QEMU/SDP): dry-runs for both arches, crafted-state
`status` flows, not-running preflights, and a real `stop` against a dummy
live process — see Verification evidence.

## Architecture

Phase 5's QEMU manager ([crates/foundry-core/src/qemu.rs](../../crates/foundry-core/src/qemu.rs):
`QemuManager`, `VmBackend`/`HealthProbe` traits, `InstanceStore`) was
evolved in place across all of Phase 8 rather than forked. Deploy/test
orchestration lives once in the new
[crates/foundry-core/src/guest.rs](../../crates/foundry-core/src/guest.rs)
over the existing `SshExecutor`/`Runner` seams; the CLI
([crates/foundry-cli/src/commands/qemu.rs](../../crates/foundry-cli/src/commands/qemu.rs))
adds flags, rendering and exit codes, and `foundry-port` delegates to
shared core helpers behind its existing traits (deviation 13).

## What shipped

### §8.0 Command interface

Six subcommands — `boot`, `deploy`, `test`, `shell`, `status`, `stop`.
Bare `foundry qemu` prints help, exit 0. Every subcommand is functional;
there are no stubs left.

### §8.1 Instance identity & state files

- State dir `<data_dir>/qnx-foundry/instances` via `dirs`, one
  `<name>.json` per instance; schema `name, status, pid, ssh_port,
  qmp_port, arch, image_path, boot_time_utc, last_active_utc,
  kvm_enabled, memory_mb, extra_flags, foundry_version` (nulls where
  unavailable); statuses STARTING/READY/STOPPING/STOPPED/ERROR with a
  `BOOTING` read alias for Phase 5 files.
- Writes: per-instance advisory lockfile + temp file + atomic rename;
  lock-free reads. STOPPED/ERROR records persist.
- `status` (§8.8) adds the verified read path: corrupt files surface as
  UNKNOWN rows; dead STARTING/READY pids are persisted STOPPED.

### §8.2 Port allocation

SSH 10022–10122, QMP 10222–10322; reserved set from STARTING/READY
records; lowest-upward bind-probed selection. SSH exhaustion is a hard
§8.12-worded error; QMP exhaustion degrades to null + warning. The
store-wide `.alloc` lock is held across reserve-read → allocate →
STARTING-write (§8.10).

### §8.3 Arch detection & QEMU command line

ELF magic + `e_machine` (offset 18), IFS magic (format only, deviation
2), disk fallback (+ `.ifs` extension heuristic, deviation 19); arch
chain `--arch` > image > `qemu.default_arch` > x86_64; accel KVM
(Linux), WHPX (Windows registry probe), TCG fallback (macOS HVF —
deviation 3); binary resolution + `--version` warning < 7.0.0; EDK2
`-bios` resolution; `build_qemu_command` emits the spec argv in spec
order, pinned by exact-argv unit tests for both arches.

### §8.4 `qemu boot` (+ DoD hardening)

Preflight (typed `PreflightError` → exit 2, no state write) → allocate →
STARTING → spawn (detached serial-file/process-group or attached piped
forwarding) → best-effort QMP handshake → SSH poll (1s/2s/4s/4s… backoff,
≤250 ms liveness/Ctrl+C rechecks, 3 spawn attempts on early exit) →
READY/ERROR. `--dry-run` (iron-clad: no state writes, no spawn; real
port allocation/accel detection; shell-quoted command line; exit 0) and
the §8.11 manifest gate (below) complete the boot surface.

### §8.5 `qemu deploy`

Core `guest::deploy`: source preflight, dest default `/tmp/<basename>`,
scp (or `scp -r`) with 3 attempts retrying connection failures only
(2 s/4 s delays; auth-denied fails immediately with the §8.12 message),
guest `chmod +x`, best-effort guest `strip` (skip-warning), size +
duration report, `last_active_utc` touch. CLI `qemu deploy [name]
<path> --dest/--user/--key/--recursive/--strip`, spec-shaped output plus
the localhost host-keying note, `DeployReport` JSON under `--json`.

### §8.6 `qemu test`

Core `guest::run_test`: optional deploy step (failure → `DEPLOY_ERROR`,
binary not executed), env-prefix injection with key validation,
shell-quoted args, guest `timeout <n>` wrap **and** host deadline,
verdict precedence PASS (0 or `--pass-on-exit`) → TIMEOUT (host kill or
guest exit 124) → CONNECT_ERROR (ssh 255) → FAIL. CLI
`qemu test [name] <path> --args/--dest/--timeout/--pass-on-exit/--env/
--no-deploy/--capture-output/--format`; live `[stdout]`/`[stderr]`
streaming via the tagged sink (captured implicitly under JSON);
`TestReport` JSON carries the exact spec field set. Exit codes:
PASS 0, FAIL/TIMEOUT 1, DEPLOY_ERROR 2, CONNECT_ERROR 3.

### §8.7 `qemu shell`

Shared READY+alive pre-check (dead pid → persisted ERROR). Interactive:
Unix `exec`s ssh (replaces the process); Windows spawns with inherited
stdio and forwards the exit code. `--command` runs one remote command
without a PTY and forwards its exit code. `--user`/`--key` overrides.
A live guest session is NOT VERIFIED (no guest on this host).

### §8.8 `qemu status`

Core `status_report`: per-file parse (corrupt → UNKNOWN entry),
STARTING/READY with dead pid → persisted STOPPED (pid cleared), 500 ms
TCP SSH probe → `READY (verified|unverified)`, best-effort QMP
`query-status`. CLI: single-instance layout with timestamps + relative
ages, all-instances table (port/pid shown only for live statuses),
`--logs` tail-50 of `<name>-serial.log`, NDJSON under `--json` /
`--format json` with the dashboard-contract fields (§8.11).

### §8.9 `qemu stop`

Staged core stop returning `{method, duration, was_status, uptime}`:
STOPPING write → `--force` SIGKILL immediately; else QMP
`system_powerdown` (⅔ of `--timeout`, default 15 s) → optional guest
shutdown stage (only when a `GuestControl` is configured; the CLI never
configures one) → SIGTERM (⅓) → SIGKILL (2 s window; survival leaves
STOPPING + error). Finish: STOPPED with pid/qmp_port/boot_time_utc
cleared. CLI `qemu stop [name] --force/--timeout/--all`; `--all` runs
concurrently via `JoinSet`; name+`--all` is a usage error (exit 2);
unknown instance exit 2 (preflight); `--all` exits 1 if any stop failed.

### §8.10 Multi-instance concurrency

Allocation lock across reserve-read→allocate→STARTING-write; parallel
boots get distinct ports (test); concurrent same-file saves never tear
(race test — it found and we fixed a real Windows lockfile bug, see
below).

### §8.11 Integrations

- **foundry-port:** `SshDeployer`/`SshSmokeRunner` keep their traits and
  semantics (health pre-check, `mkdir -p`, arrival-verified `upload()`,
  smoke strategy ladder) but delegate the shared steps to core guest
  helpers: `guest::mkdir_p`, `guest::upload_and_chmod`,
  `guest::wrap_with_timeout`. Full delegation to `guest::deploy` was
  rejected as behavior-changing (state-touch side effect, §8.5 retry
  policy vs `upload()` verify-retry, no mkdir/health steps) —
  deviation 13/24. Phase 5 suite (146 tests) is the regression net and
  is green. CLI JSON outputs remain the subprocess-compatible surface.
- **Boot manifest hook:** real boots look for
  `.foundry-build-manifest` beside the image; a named existing buildfile
  is linted via foundry-analyze (same single-file logic as the scaffold
  gate). ERROR → itemized stderr + exit 2 before any state write;
  WARNING → stderr notes; absent/unreadable manifest or missing
  buildfile → silent/note-and-proceed. No build step writes the manifest
  yet — it is a reader for the §7.4 contract. Dry-run skips the gate.
- **Dashboard (Ph 10):** contract pinned by the status-JSON test
  (`name,status,arch,ssh_port,pid,boot_time_utc,last_active_utc` plus
  `qmp_port,memory_mb,image_path,kvm_enabled,alive,ssh_verified,
  qmp_status,corrupt`). **Trace (Ph 9):** no code this phase; it reads
  the §8.1 state files and serial logs directly (schema is stable).

### §8.12 Error messages & diagnosis

Common table aligned at all sites: not-running, invalid name,
image-not-found, ports-exhausted, auth-failed, and corrupt-state
(`State file for instance '<name>' is corrupt. Remove it and retry:
rm <path>` — actual store path, not the spec's illustrative one). Boot
failures print a diagnosis block after the error line: early-exit
variant (image/arch/memory causes, `Troubleshoot: foundry doctor`) and
timeout variant (sshd/io-sock/slow-boot causes, `qemu stop <name>` and
`qemu status <name> --logs` hints), each with the last 20 serial-log
lines when a log file exists.

### §8.13 Configuration

`[qemu]` keys: `default_image` (alias of `image`), `x86_64_binary` /
`aarch64_binary` (aliases of the Phase 5 fields), `default_arch`,
`default_memory_mb`, `default_timeout_s`, `default_user`,
`aarch64_bios_path`, `extra_flags` (config-first, then `--qemu-flag`),
`burst_threshold` (feeds `analyze logs`). Resolutions: memory
flag > `default_memory_mb` > 512; timeout flag > `default_timeout_s` >
60; guest user flag > `default_user` > `ssh.user` > `root`. All new
fields skip-serialize when unset.

## Definition of Done mapping

| DoD item | Evidence |
|---|---|
| State model transitions STARTING→READY/ERROR/STOPPED, fields populated | VERIFIED — core boot/stop/status unit tests over fake backend |
| Atomic writes under concurrent writers | VERIFIED — `concurrent_saves_never_produce_corrupt_reads` (4 threads × 50 save+load); found a real Windows lockfile race, fixed (below) |
| Parallel boots never share ports | VERIFIED — `parallel_boots_get_distinct_ports` (`tokio::join!`, one store) |
| Exhaustion via 101 crafted READY states → clean range error | VERIFIED — `boot_fails_cleanly_when_ssh_ports_exhausted`; no STARTING record left |
| KVM/HVF detection + accel argv | PARTIAL — WHPX probe exercised on this host (`-accel whpx` in manual dry-run); Linux KVM and macOS HVF paths NOT VERIFIED (no such host; HVF unimplemented, deviation 3) |
| `--dry-run` prints full command line, no spawn | VERIFIED — unit tests (no state/spawn asserted) + manual runs both arches |
| x86_64 argv correctness | VERIFIED — exact-argv unit test; manual dry-run (`-machine q35 -cpu max -accel whpx -m 512M -kernel fake.ifs`, hostfwd, virtio-net, `-display none`) |
| AArch64 argv correctness | VERIFIED — exact-argv unit test; manual dry-run (`virt,gic-version=3`, `cortex-a53`, UEFI warning) |
| Backoff 1s/2s/4s/4s… (≈7 s to attempt 4) | VERIFIED (scaled) — `TimingProbe` test with 100/200/400 ms policy, wide bounds; default delays pinned. Real-time 7 s run NOT VERIFIED |
| Death detected ≤500 ms during poll | VERIFIED — 250 ms poll slices; test with 5 s delay notices <2 s |
| Deploy SCP args (`StrictHostKeyChecking=no`, `UserKnownHostsFile=/dev/null`, `LogLevel=ERROR`, `-P <port>`) | VERIFIED — spec-construction unit tests (ssh.rs/guest) |
| Deploy retries connection failure ×2 → success | VERIFIED — fake-runner test |
| Deploy no-retry on auth failure | VERIFIED — fake-runner test (single attempt) |
| Test verdict mapping 0/1/255/timeout | VERIFIED — verdict matrix + fake-runner `run_test` tests |
| Test JSON field set | VERIFIED — `TestReport` serde shape asserted; CLI capture path tested |
| Shell exec replaces process (PID ≠ foundry PID) | NOT VERIFIED live — construction/preflight tests only; Unix `exec` path is code-reviewed, Windows spawn-wait exercised by unit-level command construction. Needs a guest |
| Status dead-READY → reported + persisted STOPPED | VERIFIED — unit test + manual crafted dead pid (file rewritten STOPPED, pid null) |
| Status all-instances listing | VERIFIED — unit + manual table (incl. corrupt → UNKNOWN row) |
| Status `--logs` last-50 of 100-line log | VERIFIED — `tail_50_of_100_lines` unit test + manual run on synthetic 100-line log |
| Stop QMP `system_powerdown` first, ≤10 s wait | VERIFIED vs mock QMP server (records command, process exits ~200 ms later; default budget is ⅔×15 s = 10 s). Real QEMU NOT VERIFIED |
| Stop SIGTERM → SIGKILL escalation, STOPPING→STOPPED | VERIFIED — fake-backend escalation test; manual real stop: dummy `ping` process killed via taskkill path, state STOPPED with cleared fields |
| Stop `--force` immediate SIGKILL | VERIFIED — unit test (first terminate is forced, no QMP attempt) |
| Stop `--all` concurrent | VERIFIED (by construction + test) — `JoinSet` over instances; two-instance test stops both. No wall-clock sequential-vs-concurrent assertion |
| Multi-instance: 3 instances, 6 distinct ports | PARTIAL — concurrent 2-boot distinctness + allocator/reserved-port tests; a literal 3-boot/6-port sequence test was not added |
| Config `default_arch`/`default_memory_mb` drive command line; flag wins | VERIFIED — dry-run config test (aarch64 + memory from config, flag override) |
| `foundry port` calls deploy/test via subprocess, parses JSON | DEVIATION (13) — in-process shared-core delegation instead; behavior preserved, 146 Phase 5 tests green, CLI JSON contracts unchanged for external callers |
| Dashboard JSON fields present | VERIFIED — `status_json_line_has_dashboard_contract_fields` pins all required fields |
| Demo-ready timings (boot <90 s / deploy <5 s / test PASS <10 s / stop <5 s) | NOT VERIFIED — requires SDP host and demo images/binaries (`./demo/hello-qnx` cannot be built here) |

## Verification evidence

- **Unit/integration (fake seams):** core qemu+guest+ssh+proc suites
  (state schema, ports, sniffing, exact argv ×2, QMP stub servers,
  boot/poll/stop/status lifecycles, deploy retry/auth/strip, test
  verdicts/quoting/streaming, shell preflight, dry-run no-state,
  parallel-boot isolation, exhaustion, concurrent-save race, scaled
  backoff); CLI qemu tests (arg trees, split rules, executor options,
  status rendering/NDJSON/tail, stop usage errors, manifest gate ×3,
  diagnosis ×2); foundry-port 146 green through the §8.11 delegation.
- **Bugs caught by this pass's tests:** (1) Windows lockfile race —
  `create_new` losing a delete race returns ERROR_ACCESS_DENIED, which
  `InstanceLock::acquire` treated as fatal; now retried until deadline
  (race test fails without the fix). (2) §8.8 QMP generalization made
  `qmp_handshake` send `qmp_capabilities` twice; the Phase-5 stub test
  caught it — handshake restored to the short exchange via a shared
  `qmp_open` helper.
- **Manual matrix (this host):** dry-run x86_64/aarch64 argv eyeballed
  exact (tokens are shell-quoted in the printed line, hence two naive
  substring checks in the script are quoting artifacts, not product
  failures); WHPX accel detected; crafted `deadone` (dead pid →
  STOPPED persisted), `liveone` (alive pid, closed SSH port →
  `READY (unverified)`), `broken.json` (UNKNOWN row); `--logs` showed
  exactly lines 51–100; `--json` NDJSON carried the contract fields;
  `--logs` without a name exits 2; deploy/test/shell/stop not-running
  preflights exit 2 with §8.12 wording; real `stop` killed a dummy
  `ping` process and cleared its state (pid/qmp_port/boot_time_utc).
  All crafted files removed afterwards.

## Deviations from the spec

Carried from §8.0–8.4: (1) std-only `create_new` lockfile instead of
flock/LockFileEx (10 s stale reclaim; temp+rename prevents torn reads);
(2) IFS sniffing is format-only (CPU offset unspecified in spec);
(3) macOS HVF unprobed → TCG; (4) bind probe without SO_REUSEADDR
clearing; (5) attached boot pipes+forwards stdio instead of inheriting
(stdout inherited, stderr `[qemu]`-prefixed); (6) QMP-range exhaustion
warns and proceeds (SSH exhaustion is the hard error); (7) `-bios`
also emitted for aarch64 disk boots; (8) `boot_time_utc` stamped at
STARTING, refreshed at READY; (9) Phase 5 config field names kept
(`qemu.qemu_x86_64` etc.; §8.13 names are aliases); (10) STOPPED/ERROR
records persist; (11) first probe after the 2 s initial delay, then
spec backoff; (12) old-schema state files don't migrate (only the
`BOOTING` alias) — corrupt-load message names the path + `rm` hint.

New in §8.5–8.13:

13. **Shared-core port integration** instead of §8.11's literal
    subprocess calls (user decision at planning time). Behavior and
    JSON contracts are preserved; only the transport differs.
14. **Text-only output.** Spec examples use emoji/bullets; house style
    is plain text (`warning:`/`error:` prefixes, `-` lists).
15. **Stop poll step 100 ms** vs spec 500 ms — finer polling only
    improves exit detection.
16. **Positional `[NAME] <BINARY>`** for deploy/test (the spec's deploy
    syntax omits the instance name, but the DoD demo line
    `qemu test default ./demo/hello-qnx` requires it). Clap gets a
    1–2-arg positional vec, split by arity.
17. **`qemu test --user/--key`** extensions so the deploy step can use
    credentials; shell likewise.
18. **Deploy preamble is announce-only** in streaming `qemu test` (the
    transfer runs inside `run_test`; its duration surfaces as
    `deploy_duration_ms`).
19. **`.ifs` extension heuristic:** when sniffing is inconclusive but
    the image extension is `.ifs`, load via `-kernel` (keeps the DoD's
    `fake.ifs` dry-run cases meaningful without a real IFS file).
20. **Status dead-process conversion clears only `pid`** (keeps
    qmp_port/boot_time_utc for forensics); `stop` clears all three per
    §8.9 step 4.
21. **Manifest gate is stricter than §7.4:** ERROR findings block boot
    (exit 2) rather than warn-and-proceed (§7.4 text). Absent manifest
    (today: always, no writer exists) is a silent no-op.
22. **Diagnosis points at plain `foundry doctor`** — there is no
    `--check qemu` flag (spec §8.12 shows one; it doesn't exist).
23. **Exit-code table** beyond boot is defined here, §8.12 defining
    messages only: deploy 0/1/2 (runtime/preflight); test PASS 0,
    FAIL/TIMEOUT 1, DEPLOY_ERROR 2, CONNECT_ERROR 3; shell forwards
    ssh's code; status 0 (2 for usage errors); stop 0, `--all` 1 if any
    instance failed, unknown instance 2.
24. **`guest::deploy` bypasses `SshExecutor::run`/`upload`** (own
    spec-shaped retry loop + auth classification); foundry-port keeps
    `upload()`'s arrival-verified semantics via the shared helpers.
    The two paths intentionally differ.

## NOT VERIFIED (needs an SDP/QEMU host)

- Any real QEMU launch or QNX guest boot to SSH (x86_64/aarch64),
  including QEMU ≥7 flag acceptance (`-cpu max` under TCG,
  `virt,gic-version=3`, `-usb`/`usb-tablet`).
- Real deploy/test/shell against a guest; shell process-replacement
  PID semantics on Unix.
- `stop` graceful paths against real QEMU (QMP `system_powerdown`
  acceptance, guest poweroff behavior); the Windows taskkill path was
  verified only against a dummy process.
- KVM (Linux) and HVF (macOS) acceleration; WHPX beyond the registry
  probe firing on this host.
- IFS/ELF sniffing against real mkifs/QNX images; the IFS CPU field.
- QMP message shapes vs real QEMU (parsing is intentionally loose).
- Demo-ready timings and output polish (needs SDP-built demo images).
- Phase 9 `trace` / Phase 10 `dashboard` consumption of these contracts.

## Contracts handed forward

- **Trace (Ph 9):** read `<data_dir>/qnx-foundry/instances/<name>.json`
  (§8.1 schema) and `<name>-serial.log` directly; `analyze_logs` is the
  shared log-analysis entry point.
- **Dashboard (Ph 10):** consume `foundry qemu status --json` NDJSON
  (fields pinned by `status_json_line_has_dashboard_contract_fields`);
  `status` ≈ already "verified" (liveness + SSH probe + QMP status).
- **Exit codes:** as deviation 23 — formalize in the spec when next
  revised.
