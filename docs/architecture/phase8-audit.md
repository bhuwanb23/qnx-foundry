# Phase 8 audit — §8.0–§8.4 `foundry qemu boot` foundation

Status: **implemented** (2026-12-16). Scope of this pass is
[docs/plan/phase_8.md](../plan/phase_8.md) §8.0 (command interface), §8.1
(instance identity & state files), §8.2 (port allocation), §8.3 (arch
detection & QEMU command line), §8.4 (`qemu boot`). §8.5–§8.13 are
deliberately untouched; their subcommands exist as explicit stubs.

Validation: full workspace `cargo test` — 539 passed, 1 ignored, 0 failed
(the one intermittent failure in full parallel runs is the pre-existing
`foundry-migrate` watch-test flake documented since Phase 6; it passes
isolated). `cargo clippy --workspace --all-targets` clean.

## Approach

Phase 5 already shipped a QEMU manager in
[crates/foundry-core/src/qemu.rs](../../crates/foundry-core/src/qemu.rs)
(`QemuManager`, `VmBackend`/`HealthProbe` traits, `InstanceStore`). This
pass evolved that module in place to the Phase 8 spec rather than forking
a second state system; `foundry-port` (the only external user of the state
types) was updated mechanically — it reads `name`/`ssh_port`/`status`
only. No external callers of `boot()`, `build_qemu_command`, or
`allocate_port` existed, so those signatures changed freely.

## What shipped

### §8.0 Command interface

- `foundry qemu` declares six subcommands — `boot`, `deploy`, `test`,
  `shell`, `status`, `stop` — each with an optional `[NAME]` positional
  (default `"default"`).
- `foundry qemu` with no subcommand prints help (subcommand list + examples)
  and exits 0.
- Non-boot subcommands print
  `foundry qemu <x> is not implemented yet; it is built in Phase 8.<n>`
  and exit 2.

### §8.1 Instance identity & state files

- State directory: `<data_dir>/qnx-foundry/instances` via the `dirs` crate
  (Linux `~/.local/share`, macOS `~/Library/Application Support`, Windows
  `%APPDATA%\qnx-foundry\instances`), one flat `<name>.json` per instance.
- Schema (all fields always emitted, nulls where unavailable): `name`,
  `status` (STARTING/READY/STOPPING/STOPPED/ERROR), `pid` (null when
  STOPPED/ERROR), `ssh_port`, `qmp_port` (null without QMP), `arch`,
  `image_path`, `boot_time_utc`, `last_active_utc` (ISO 8601 UTC),
  `kvm_enabled`, `memory_mb`, `extra_flags`, `foundry_version`.
- Writes are serialized by an advisory lock on `<name>.lock` and applied
  via temp-file + atomic rename in the same directory; reads are lock-free.
- Lifecycle: STARTING written before spawn → READY on SSH confirmation →
  STOPPING → STOPPED; ERROR on unrecoverable failure. STOPPED/ERROR files
  persist until the next boot of the same name (behavior change from
  Phase 5 `stop()`/`list()`, which deleted files; updated tests pin the
  new semantics).
- Legacy `BOOTING` status from Phase 5 files deserializes as STARTING
  (serde alias). Full old-schema migration is not attempted (see
  deviations).

### §8.2 Port allocation

- Managed ranges: SSH 10022–10122, QMP 10222–10322.
- Reserved set = SSH/QMP ports of all instances in STARTING or READY.
- Selection: lowest upward, skipping reserved, bind-probing
  `127.0.0.1:<port>` and closing immediately.
- SSH exhaustion is a hard error naming the range. QMP exhaustion
  degrades to `qmp_port: null` with a warning (QMP is optional;
  step 6 of §8.4 treats it as best-effort).

### §8.3 Arch detection & QEMU command line

- Image sniffing: ELF magic + `e_machine` byte at offset 18
  (0x3e → x86_64, 0xb7 → aarch64); IFS magic `EB 7E 57 49` → format IFS
  (arch inconclusive — see deviations); anything else → raw disk.
- Arch resolution: `--arch` > image > config `qemu.default_arch` >
  `x86_64`.
- Acceleration: Linux KVM (`/dev/kvm` read/write + host/guest arch match);
  Windows WHPX (registry-key probe via windows-sys, already locked);
  otherwise TCG (`tcg,tb-size=512`). `--no-kvm` forces TCG. HAXM not done.
- Binary resolution: bare name via PATH; configured path must exist.
  `--version` is parsed and < 7.0.0 warns (never fails).
- aarch64 `-bios`: `--bios` > `qemu.aarch64_bios_path` > usual EDK2
  locations; explicit-but-missing is a preflight error, autodetect-miss
  warns and continues.
- `build_qemu_command(&LaunchSpec)` emits, in spec order: `-name`,
  machine/cpu (`q35`/`max` or `virt,gic-version=3`/`cortex-a53`), `-accel`,
  `-m <N>M`, optional `-bios`, boot device (`-kernel` for IFS/ELF,
  `-drive file=…,format=raw,if=virtio` for disk), user-net hostfwd to
  guest 22, serial (`mon:stdio` attached, `file:<log>` detached), QMP,
  `-display none`, `-usb -device usb-tablet`, then `--qemu-flag` extras
  verbatim. Exact-argv unit tests pin both arch paths.

### §8.4 `qemu boot`

Flags: `--arch`, `--image` (fallback config `qemu.image`), `--memory`
(default 512, <256 rejected), `--bios`, `--detach`, `--timeout`
(default 60s), `--qemu-flag` (repeatable), `--no-kvm`.

Sequence: preflight (binary, readable image, memory ≥ 256, no same-name
STARTING/READY live instance, explicit `--bios` exists) fails with exit 2
**before any state write** (typed `PreflightError` in core; CLI maps it
to 2, runtime failures to 1). Then: allocate ports → write STARTING →
spawn (detached: stdin null, stdout/stderr to `<state_dir>/<name>-serial.log`
truncated fresh, own process group, `kill_on_drop(false)`; attached:
stdin inherited, stdout forwarded, stderr lines prefixed `[qemu] `) →
record PID → best-effort QMP handshake (2 s connect, `qmp_capabilities`,
one retry after 500 ms, else `qmp_port: null`) → SSH TCP poll with
1s/2s/4s/4s… backoff and PID-liveness checks, retrying the whole
spawn with fresh ports up to 3 attempts on early exit → READY (+ summary:
ssh hint, arch/accel, QMP port, image, RAM) or ERROR (detached killed;
attached left running with a warning naming the pid). Ctrl+C during the
wait stops the process gracefully and records STOPPED.

Config additions (additive, `deny_unknown_fields`-safe):
`qemu.default_arch`, `qemu.aarch64_bios_path`. The spec's
`qemu.x86_64_path`/`aarch64_path` names were **not** adopted; the existing
Phase 5 fields `qemu.qemu_x86_64`/`qemu_aarch64` serve that role
(doctor/scaffold compatibility).

## Verification evidence

- `foundry-core` qemu tests (fake `VmBackend`/`HealthProbe`): schema
  round-trip + null emission, lock/temp cleanup after save, reserved-port
  and busy-port allocation, exhaustion error naming the range, ELF/IFS/
  disk sniffing, accel args, version parsing, exact argv for
  x86_64 (IFS, attached, QMP on) and aarch64 (disk, detached serial file,
  `-bios`), QMP handshake against a stub server and a closed port,
  boot→READY, already-running rejection, stale-state overwrite,
  early-exit retries (2 exits then ready; 9 exits → ERROR after 3),
  timeout detached-kill vs attached-leave-running, memory-<256 and
  missing-bios preflight writing no state file, stop guest-first and
  signal-fallback paths. Filtered run: 42 passed (incl. doctor/scaffold
  qemu tests).
- CLI tests: six subcommands declared, boot carries all spec flags,
  stubs exit 2, bare `foundry qemu` exits 0.
- Manual matrix on this host (no QEMU/SDP installed): parent help,
  `boot --help`, stub exit 2, `--memory 128` exit 2, missing image and
  missing binary exit 2 with no `default.json` written, crafted
  READY+live-pid state → "already running" exit 2.

## Deviations from the spec

1. **Lock mechanism.** The spec asks for `flock`/`LockFileEx`; the
   implementation uses an std-only atomic `create_new` lockfile with a
   10 s stale reclaim. Observable behavior matches for this single-host
   state directory, and the temp-file + atomic rename is what actually
   prevents torn reads.
2. **IFS arch.** §8.3 references a CPU field "at a known offset" without
   giving it, and there is no SDP here to verify against. IFS sniffing
   identifies the format only; arch falls through to config/default.
3. **macOS HVF.** No Hypervisor.framework probe exists in the locked
   dependency set, so macOS degrades to TCG this pass.
4. **SO_REUSEADDR.** The bind probe does not clear SO_REUSEADDR (std
   listeners set it on Unix; no `socket2` in the tree). The spec's
   accepted race window + boot retries cover the difference.
5. **Attached stdio.** The spec both inherits stdio and prefixes stderr;
   the implementation pipes stdout/stderr and forwards (stdin inherited),
   which satisfies the prefixing requirement. Attached spawns stay in the
   terminal's process group so Ctrl+C reaches QEMU; the manager also
   handles Ctrl+C gracefully during waits.
6. **QMP range exhaustion** warns and proceeds instead of erroring
   (reading §8.2's exhaustion sentence as SSH-scoped, consistent with
   §8.4 step 6). SSH exhaustion remains a hard error.
7. **`-bios` with disk boot.** §8.3 shows `-bios` only beside `-kernel`;
   the implementation emits it for aarch64 disk boots too when firmware
   resolves (the generally required form). Flagged for SDP verification.
8. **`boot_time_utc`** is stamped at the STARTING write and refreshed at
   READY (spec step 8 mentions the READY write; the value recorded is
   the boot completion time).
9. **Config key names.** `qemu.qemu_x86_64`/`qemu_aarch64` kept instead
   of the spec's `qemu.x86_64_path`/`aarch64_path`; Phase 5
   `qemu.memory_mb`/`qemu.ssh_port` are now unused by `qemu boot`
   (spec defaults 512 / range allocation take precedence) but remain in
   use by `foundry-port`.
10. **`stop()`/`list()`** keep STOPPED records (spec §8.1) instead of
    Phase 5's delete-on-stop/prune-on-list.
11. **First readiness probe** happens after the Phase 5 policy's initial
    2 s grace delay; the 1s/2s/4s/4s… sequence after that matches spec.
12. **Old-schema state files** do not migrate (only the `BOOTING` status
    alias); a Phase 5 file fails to load as corrupt with its path named.
    The state directory is per-user runtime data — delete stale files.

## NOT VERIFIED (needs an SDP/QEMU host)

- Any real QEMU launch: command-line acceptance by QEMU ≥ 7 (`-cpu max`
  under TCG, `virt,gic-version=3`, `-usb`/`usb-tablet` without `-machine`
  USB defaults), x86_64 and aarch64 guest boot to SSH.
- IFS magic / ELF `e_machine` against real mkifs/QNX kernel images.
- Linux KVM path; WHPX registry-key semantics on a WHPX host (the probe
  only checks the key opens); macOS HVF (not probed).
- QMP greeting/response shapes vs real QEMU (parsing is intentionally
  loose: greeting contains `QMP`, response contains `"return"`).
- Readiness semantics: QEMU's user-net hostfwd listens before the guest
  sshd does, so READY (spec-literal TCP connect) may precede usable SSH.
- Attached interactive serial (`mon:stdio` escapes), Ctrl+C flows in a
  real terminal, detached process-group survival across terminal close,
  Windows `CREATE_NEW_PROCESS_GROUP` / `taskkill` against real QEMU.

## Contracts for §8.5+

- **status (§8.8):** read `InstanceState`; liveness = `pid_alive(pid)`;
  STOPPED/ERROR files persist — display, don't prune.
- **stop (§8.9):** QMP quit when `qmp_port` is present (core ships
  `qmp_handshake`; a quit-command helper is still needed), else the
  existing signal path in `QemuManager::stop`, ending STOPPED + pid null.
- **deploy/test/shell (§8.5–§8.7):** address guests via
  `state.ssh_hint(config.ssh.user)`; shell needs its own attached-spawn
  care distinct from boot's Attached mode.
- **integrations (§8.11):** the §7.4 `.foundry-build-manifest` lint hook
  belongs at the boot preflight boundary — `PreflightError` already maps
  to exit 2 there; trace (Ph 9) reuses `analyze_logs`, dashboard (Ph 10)
  reads state files directly.
- **exit codes (§8.12):** 0 READY, 1 runtime failure, 2 preflight/usage —
  formalize or amend then.
