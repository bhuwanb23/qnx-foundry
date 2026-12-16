# Phase 8 — `foundry qemu` (QEMU Lifecycle Manager)

---

## Purpose & Strategic Position

`foundry qemu` gives developers a single unified interface to boot, control, deploy to, test on, and stop QNX 8.0 virtual machines running under QEMU — without ever needing to know the correct QEMU command line flags for QNX, the right SSH invocation for a localhost VM, the SCP syntax for binary deployment, or the state management details of a background QEMU process.

The raw QEMU experience for QNX is brutal. The correct command line for a bootable QNX 8.0 x86_64 image spans 15–20 flags covering machine type, CPU model, memory, kernel image path, initrd path, drive configuration, network configuration with port forwarding, serial console redirection, and display suppression. Getting any one of these wrong produces a silently failed boot, a VM that boots but has no network, or a VM that is unreachable via SSH. ARM64 adds BSP-specific machine type selection on top. After a successful boot, there is no built-in state: the developer must manually track the PID, the SSH port, and whether the VM is actually ready to accept connections or still initializing. `foundry qemu` eliminates every one of these problems.

Strategically, this module is the execution layer for the entire platform. Without it, `foundry port` cannot run smoke tests, `foundry scaffold` cannot demonstrate that generated projects compile and boot, `foundry trace` cannot collect kernel event data, and the demo video cannot show a live QNX system responding to commands. Every other module in QNX Foundry either calls into `foundry qemu` or depends on a running instance that `foundry qemu` manages. It is the connective tissue of the entire platform.

For the **Category 4 Developer Tooling prize**, a working QEMU lifecycle manager is a differentiator because it demonstrates that QNX Foundry solves the complete developer workflow — not just source analysis but actual running code on a QNX target. For the **demo video**, the `foundry qemu boot` → `foundry qemu deploy` → `foundry qemu test` sequence is the visual centerpiece that proves everything else works end-to-end.

---

## Sub-Phase 8.0 — Command Interface

### Parent Command

`foundry qemu` with no sub-command prints help listing all six sub-commands with one-line descriptions and example invocations. The parent does not perform any action itself.

### Six Sub-Commands

```
foundry qemu boot   [name] [flags]
foundry qemu deploy [name] <binary-path> [flags]
foundry qemu test   [name] <binary-path> [flags]
foundry qemu shell  [name] [flags]
foundry qemu status [name]
foundry qemu stop   [name] [flags]
```

The optional `[name]` positional argument is the instance name — a short alphanumeric identifier for a specific QEMU VM instance. When omitted, the name `default` is used. This convention means a developer who only ever runs one QNX VM at a time never has to think about naming; multi-VM workflows can run named instances side by side.

---

## Sub-Phase 8.1 — Instance Identity and State File Model

### Why a State File Model

QEMU instances launched as background processes are fundamentally stateless from the host OS perspective: the shell that spawned them may have exited, the PID may have been reused, and there is no built-in mechanism to discover whether a given QEMU process is "our" QNX instance or something else running on the same port. The state file model solves this by writing all runtime state for a named instance to a known, predictable location on the filesystem immediately after the instance boots successfully.

### State Directory Layout

All instance state lives under the user's local data directory, resolved via the `dirs` crate at runtime. On Linux this is `~/.local/share/qnx-foundry/instances/`. On macOS this is `~/Library/Application Support/qnx-foundry/instances/`. On Windows this is `%APPDATA%\qnx-foundry\instances\`. The directory is created on first use by `foundry doctor --fix` or by the first `foundry qemu boot` invocation.

Each named instance has exactly one state file: `<name>.json` within the instances directory. There is no subdirectory per instance — a single flat JSON file per name is sufficient and simple to reason about.

### State File Schema

The state file is a JSON document containing the following fields. All fields are always present; fields with no current value use `null` rather than being absent, to make the schema predictable for any downstream tool that reads it.

**`name`** (string): The instance name. Redundant with the filename but included for self-documentation.

**`status`** (enum string): One of `STARTING`, `READY`, `STOPPING`, `STOPPED`, `ERROR`. Written immediately when status changes — always reflects the most recent known state.

**`pid`** (integer or null): The host OS PID of the QEMU process. `null` when status is `STOPPED` or `ERROR`. Used to send signals and to verify the process is still alive.

**`ssh_port`** (integer or null): The host-side port forwarded to guest port 22. Used by all SSH and SCP operations. `null` when not yet assigned.

**`qmp_port`** (integer or null): The host-side port for the QEMU Machine Protocol socket. Used for graceful shutdown and status interrogation. `null` when not yet assigned or when QEMU was started without QMP support.

**`arch`** (enum string): `x86_64` or `aarch64`. Set at boot time from the `--arch` flag or auto-detected from the image.

**`image_path`** (string or null): Absolute path to the boot image file used to start this instance.

**`boot_time_utc`** (string or null): ISO 8601 UTC timestamp of when the instance transitioned to `READY` status.

**`last_active_utc`** (string or null): ISO 8601 UTC timestamp of the last successful operation (deploy, test, shell, or status check) against this instance.

**`kvm_enabled`** (boolean): Whether KVM (Linux) or HVF (macOS) hardware acceleration was successfully activated for this instance.

**`memory_mb`** (integer): The memory size passed to QEMU in megabytes.

**`extra_flags`** (array of strings): Any extra QEMU flags passed via `--qemu-flag` at boot time, stored for informational purposes.

**`foundry_version`** (string): The version of `foundry` that created this state file, for future compatibility detection.

### State File Locking

Before any write to the state file, the writer acquires an exclusive advisory lock on a companion `.lock` file (same directory, same name but with `.lock` extension) using the POSIX `flock()` mechanism on Linux and macOS, and `LockFileEx()` on Windows. The lock is held for the duration of the write and released immediately after. All reads of the state file are done without locking — reads are assumed to be momentarily stale but never corrupted, because JSON writes to a temporary file followed by atomic rename (`rename()` / `MoveFileEx()` with `MOVEFILE_REPLACE_EXISTING`) ensure readers never see a partially-written state file.

The write sequence is: (1) acquire lock, (2) serialize updated state to a temp file in the same directory (same filesystem, ensuring atomic rename), (3) atomic rename temp file over the state file, (4) release lock. This guarantees that any reader that opens the state file at any moment sees either the complete previous state or the complete new state, never a partial write.

### State File Lifecycle

The state file is created with status `STARTING` immediately when `foundry qemu boot` begins constructing the QEMU command line. It transitions to `READY` when SSH polling confirms the instance is reachable. It transitions to `STOPPING` when `foundry qemu stop` begins. It transitions to `STOPPED` after the QEMU process exits. It transitions to `ERROR` if any unrecoverable failure occurs (boot timeout, QEMU process exits before SSH ready, state file cannot be written).

The state file for a `STOPPED` or `ERROR` instance is **not automatically deleted**. The developer can inspect it to understand what happened. It is deleted by `foundry qemu boot` when a new boot of the same name is attempted — the old state file is overwritten at the start of the new boot sequence, beginning with status `STARTING`.

---

## Sub-Phase 8.2 — Port Allocation Algorithm

Both the SSH port and the QMP port must be chosen at boot time, before QEMU starts, because they are passed as QEMU command-line arguments. The chosen ports must be available (not already in use by another process or another `foundry qemu` instance), must not collide with each other or with other currently-managed instances, and must remain stable for the lifetime of the instance (no re-binding).

### Port Range Definition

SSH ports are drawn from the range 10022–10122 (101 possible ports). QMP ports are drawn from the range 10222–10322 (101 possible ports). These ranges are chosen to be above the privileged port boundary (1024), well above common development service ports (3000, 5000, 8080), and compact enough that scanning the full range is fast. The ranges allow up to 101 simultaneous named instances before port exhaustion — sufficient for any realistic development workflow.

### In-Use Port Set Construction

Before allocating ports for a new instance, the allocator collects the complete set of ports currently in use across all existing managed instances:

1. Read all `*.json` state files in the instances directory
2. For each state file whose `status` field is `STARTING` or `READY`, record its `ssh_port` and `qmp_port` as reserved
3. This produces the **managed-reserved set** — ports held by foundry-managed instances

The allocator does not query the OS's port-in-use table at this stage — that query happens in the next step as a secondary check.

### Available Port Selection

Starting from the lowest port in the SSH range (10022), iterate upward through the range. For each candidate port:

1. Check if the port is in the managed-reserved set. If yes, skip.
2. Attempt to bind a TCP socket to `127.0.0.1:<port>` with `SO_REUSEADDR` cleared. If the bind fails with `EADDRINUSE`, the port is in use by some other process — skip.
3. If the bind succeeds: immediately close the socket (releasing the port back to the OS — there is no way to hold the port open between selection and QEMU startup, and this race window is acceptable because QEMU startup is milliseconds away) and record this as the selected SSH port.

Repeat for the QMP range (10222+) starting from the lowest available port that is not managed-reserved.

If the full SSH or QMP range is exhausted without finding an available port, `foundry qemu boot` fails with an explicit error: "All ports in range 10022–10122 are in use. Stop some running instances with `foundry qemu stop` or check for port conflicts."

### Port Assignment Race Window

There is an unavoidable race window between port selection (binding and immediately closing the test socket) and QEMU using the port. If another process binds the selected port in that window, QEMU will fail to bind and will exit with a non-zero status immediately. The boot sequence detects this via QEMU process exit before SSH polling completes, recovers by attempting port re-allocation up to 3 times with the same algorithm, and fails with an explicit error after 3 consecutive port collisions. In practice this race is essentially never triggered — QEMU starts within tens of milliseconds, and port collision in a sub-100ms window is astronomically unlikely on a development machine.

---

## Sub-Phase 8.3 — Architecture Detection and QEMU Command Line Construction

### Architecture Selection

The target architecture is determined in this priority order:

1. Explicit `--arch <x86_64|aarch64>` flag: takes precedence over all other detection
2. Image file content inspection (described below): automatic detection from the boot image
3. Configuration file `qemu.default_arch` key: the user's configured default
4. Hard default: `x86_64`

**Image content inspection** reads the first 4 bytes of the specified image file and compares them against known magic bytes:
- ELF magic (`\x7fELF`) followed at offset 18 by the architecture byte: `\x3e` (62) = x86_64, `\xb7` (183) = AArch64
- If the image is an IFS (Image File System) format rather than a raw ELF, the IFS header at offset 0 contains a magic value (`\xeb\x7e\x57\x49`) followed by a CPU field at a known offset whose value encodes the architecture

If inspection is inconclusive (the image is a custom format or the architecture field is ambiguous), the detection falls back to the configuration file default.

### KVM and HVF Detection

Hardware acceleration dramatically improves QEMU performance. The detector checks for acceleration availability once at boot time:

**On Linux:** Check for the existence and read-write accessibility of `/dev/kvm`. If `/dev/kvm` exists and is accessible to the current user, KVM is available. Additionally verify that the detected guest architecture matches the host architecture — KVM only accelerates same-architecture guests (x86_64 guests on x86_64 host, AArch64 guests on AArch64 host).

**On macOS:** Check for the `com.apple.security.hypervisor` entitlement availability by attempting to create a `Hypervisor.framework` VM object via a lightweight subprocess call. If this succeeds, HVF is available. Alternatively, check whether `/dev/kvm` exists (some macOS configurations install a KVM compatibility layer). HVF is available on Apple Silicon for AArch64 guests and on Intel Macs for x86_64 guests.

**On Windows:** Check for WHPX (Windows Hypervisor Platform) by querying the Windows registry key `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Virtualization` or by attempting a lightweight WHPX detection call. HAXM detection is not performed — it is deprecated.

**Result:** A three-value enum: `KVM`, `HVF`, `WHPX`, or `NONE`. This determines which `-accel` flag is passed to QEMU.

### QEMU Binary Resolution

The QEMU binary to invoke depends on the target architecture:
- `x86_64` target: look for `qemu-system-x86_64` on `PATH`, then at the configured `qemu.x86_64_path`
- `aarch64` target: look for `qemu-system-aarch64` on `PATH`, then at the configured `qemu.aarch64_path`

If neither location has the binary, `foundry qemu boot` fails immediately with a clear error directing the developer to `foundry doctor` to diagnose the installation.

The QEMU binary version is checked (`qemu-system-x86_64 --version`) and compared against the minimum supported version. The minimum is QEMU 7.0.0 for x86_64 and QEMU 7.0.0 for aarch64. Older versions are warned about but do not cause a hard failure — they may work for basic use cases.

### QEMU Command Line Construction — x86_64

The x86_64 command line is constructed by assembling the following argument groups in order. Each group is independently determined and then concatenated into the final argument list:

**Machine and CPU group:**
```
-machine q35
-cpu max
```
`q35` is the modern Intel Q35 chipset model, required for QNX 8.0's PCIe expectations. `max` enables all CPU features the host supports, maximizing compatibility with QNX 8.0's expectation of a modern x86_64 CPU.

**Acceleration group** (depends on KVM detection result):
```
-accel kvm          (Linux with KVM available)
-accel hvf          (macOS with HVF available)
-accel whpx         (Windows with WHPX available)
-accel tcg,tb-size=512  (no hardware acceleration: software emulation with large translation block cache)
```

**Memory group** (determined by `--memory` flag, default 512):
```
-m 512M
```

**Boot image group** (determined by image path and format):
For IFS (Image File System) format: `-kernel <image_path>` (the IFS is loaded directly as a kernel by QEMU)
For disk image format: `-drive file=<image_path>,format=raw,if=virtio`

**Network group:**
```
-netdev user,id=net0,hostfwd=tcp:127.0.0.1:<ssh_port>-:22
-device virtio-net-pci,netdev=net0
```
The `user` network backend provides NAT networking with no host-side privileges. The `hostfwd` directive forwards connections to `127.0.0.1:<ssh_port>` on the host to port 22 inside the guest. `virtio-net-pci` is the paravirtual NIC that QNX 8.0 supports.

**Serial console group:**
```
-serial mon:stdio
```
When QNX 8.0 is configured to send boot messages to a serial port (which all QNX images built with `foundry scaffold` are, as a scaffold best practice), this redirects serial output to the terminal running `foundry qemu boot`. This is essential for debugging boot failures — without serial console output, the developer has no visibility into what happened before SSH became available.

However, `mon:stdio` also captures the QEMU monitor on stdin — the developer can type `quit` to terminate QEMU. When `--detach` is used (described in Sub-Phase 8.4), the serial is redirected differently:
```
-serial file:<log_path>
```
where `<log_path>` is a file within the instance state directory, written to automatically and readable via `foundry qemu status --logs`.

**QMP group:**
```
-qmp tcp:127.0.0.1:<qmp_port>,server=on,wait=off
```
Enables the QEMU Machine Protocol socket for programmatic control — used by `foundry qemu stop` for graceful shutdown.

**Display group:**
```
-display none
```
QNX 8.0 in headless mode (the standard development configuration) does not need a graphical display. Suppressing it eliminates the QEMU window that would otherwise appear on Linux and macOS.

**USB and misc group:**
```
-usb
-device usb-tablet
```
The USB tablet device prevents mouse capture issues if QEMU is accidentally run with a display. Including it is harmless in headless mode and prevents confusing error messages from QEMU about pointer devices.

### QEMU Command Line Construction — AArch64

The AArch64 command line differs in machine type, CPU model, and boot mechanism. The network, QMP, serial, and display groups are identical to x86_64.

**Machine and CPU group:**
```
-machine virt,gic-version=3
-cpu cortex-a53
```
The `virt` machine is the standard QEMU AArch64 virtual platform supported by QNX 8.0. `gic-version=3` selects the ARM Generic Interrupt Controller v3, required for SMP support. `cortex-a53` is a widely-supported AArch64 CPU model that QNX 8.0's AArch64 BSPs target.

**Acceleration group** (AArch64-specific note): HVF on Apple Silicon (M1/M2/M3) supports AArch64 guests natively. KVM on an AArch64 Linux host (e.g., an AWS Graviton instance) also supports AArch64 guests. On x86_64 hosts, AArch64 emulation falls back to TCG (software emulation) with noticeably lower performance.

**Boot mechanism for AArch64:**
AArch64 QEMU requires a firmware file (UEFI or U-Boot) or a pflash device to boot. For QNX 8.0 AArch64:
```
-bios <aarch64_bios_path>
-kernel <ifs_image_path>
```
The `<aarch64_bios_path>` is resolved from: the `--bios` flag, then the `qemu.aarch64_bios_path` configuration key, then a known default location within the QEMU installation (`/usr/share/qemu/edk2-aarch64-code.fd` on Linux, Homebrew equivalent on macOS). If no bios is found and the image is an IFS format, a warning is shown but the boot attempt continues — some QNX 8.0 AArch64 configurations boot without firmware via direct kernel loading.

---

## Sub-Phase 8.4 — `foundry qemu boot` — Full Boot Sequence

### Flags

**`--arch <x86_64|aarch64>`**
Target architecture. Overrides auto-detection.

**`--image <path>`**
Path to the QNX boot image (IFS or disk image). Required unless a default image path is configured in `qemu.default_image`.

**`--memory <mb>`**
VM memory in megabytes. Default 512. Minimum 256 (enforced — below this QNX 8.0 fails to boot). Maximum not enforced but warned if above available host RAM.

**`--bios <path>`**
AArch64 only. Path to the UEFI firmware file. Overrides auto-detection.

**`--detach`**
Boot the VM in detached mode: QEMU is launched as a background process whose stdin/stdout/stderr are redirected to files within the instance state directory. `foundry qemu boot --detach` returns to the terminal prompt as soon as the instance reaches `READY` status (SSH polling succeeded), leaving the VM running in the background. Without `--detach`, `foundry qemu boot` holds the terminal and streams serial console output until the user interrupts it (Ctrl+C), which triggers a graceful stop.

**`--timeout <seconds>`**
Maximum time to wait for the instance to reach READY status during SSH polling. Default 60 seconds. If polling does not succeed within this window, the boot is declared failed, the QEMU process is killed, and the state file is set to `ERROR`.

**`--qemu-flag <flag>`**
Passes an extra flag directly to the QEMU command line. Can be specified multiple times. These flags are stored in the state file for reference. Used for advanced configurations (e.g., adding a second network interface, adding a USB device, or enabling a GDB stub for kernel debugging).

**`--no-kvm`**
Forces software emulation (TCG) even if hardware acceleration is available. Useful for reproducing issues that only occur in emulation, or for running on a host where the KVM/HVF device exists but is malfunctioning.

### Boot Sequence — Step by Step

**Step 1: Pre-flight checks**

Before constructing any QEMU arguments, perform:
- Verify the QEMU binary exists and is executable (resolved from path as described in Sub-Phase 8.3)
- Verify the image file exists and is readable
- Verify minimum memory (256MB)
- Verify no existing instance named `<name>` is in `STARTING` or `READY` status (if one is, fail with "Instance '<name>' is already running. Stop it first with `foundry qemu stop <name>`.")
- For AArch64: verify the bios file exists if explicitly specified, warn if auto-detection found nothing

If any check fails, the command exits with a clear error before writing any state file.

**Step 2: Port allocation**

Execute the port allocation algorithm (Sub-Phase 8.2) to assign `ssh_port` and `qmp_port`. Record the allocated ports.

**Step 3: Create initial state file**

Write a state file with status `STARTING`, the allocated ports, arch, image path, and all other known fields. This is the only state file write that happens before QEMU starts — all subsequent writes update an existing file.

**Step 4: Construct QEMU command line**

Assemble the full QEMU argument list as described in Sub-Phase 8.3, incorporating the allocated ports, detected acceleration, and all flag values.

**Step 5: Spawn QEMU process**

Launch QEMU via `tokio::process::Command` with the constructed argument list.

If `--detach` is specified:
- Redirect QEMU's stdin from `/dev/null`
- Redirect QEMU's stdout and stderr to `<state_dir>/<name>-serial.log` (created fresh, overwriting any previous log)
- Set the process group so QEMU survives the foundry process exiting (via `process::Command::new().kill_on_drop(false)` and OS-level process group separation — `setsid()` on Unix, `CREATE_NEW_PROCESS_GROUP` on Windows)

If not detached:
- Keep QEMU's stdout and stderr connected to the terminal (so serial console output appears live)
- Spawn a background async task that reads QEMU's stderr and prefixes each line with `[qemu]` before printing to the foundry terminal, to visually distinguish QNX boot messages from foundry status messages

Immediately after spawn, record the PID in the state file.

**Step 6: QMP connection establishment (optional, non-blocking)**

After spawning QEMU, attempt to connect to the QMP socket at `127.0.0.1:<qmp_port>` with a 2-second connection timeout. If the connection succeeds, send a QMP `qmp_capabilities` handshake to activate command mode. If the connection fails (QEMU started before the QMP socket was ready), retry once after 500ms. If both attempts fail, continue boot without QMP — `foundry qemu stop` will fall back to SIGTERM. The state file's `qmp_port` is set to `null` if QMP is unavailable.

**Step 7: SSH readiness polling**

Poll the guest's SSH service by repeatedly attempting to open a TCP connection to `127.0.0.1:<ssh_port>`. The polling uses exponential backoff with a cap:

- Attempt 1: wait 1 second, then try
- Attempt 2: wait 2 seconds, then try
- Attempt 3: wait 4 seconds, then try
- Attempts 4+: wait 4 seconds between each try (capped at 4 seconds)
- Total timeout: controlled by `--timeout` (default 60 seconds)

The check is a pure TCP connection attempt — not an SSH handshake — because:
1. It is faster than a full SSH handshake
2. It does not require SSH credentials (which may not be configured yet when the guest is first booting)
3. TCP-level connectivity proving that the QNX networking stack is up and the SSH daemon is listening is sufficient to declare READY

Concurrently with SSH polling, a liveness check verifies the QEMU process is still running by checking whether its PID is still alive (via `kill(pid, 0)` on Unix or `OpenProcess(PROCESS_QUERY_INFORMATION)` on Windows). If QEMU exits before the polling timeout, the boot is declared failed immediately without waiting for the timeout. This catches crashes, assertion failures, and misconfigured boot images early.

**Step 8: Declare READY or fail**

If the TCP connection attempt succeeds within the timeout: update the state file to `READY`, record `boot_time_utc`. Print a success summary showing the instance name, SSH port, architecture, acceleration status, and the commands the developer can run next.

If the timeout expires: update the state file to `ERROR`. If `--detach` was set, kill the QEMU process. If not detached, leave QEMU running and print a warning: "SSH not ready after <timeout>s. The VM may still be booting. The serial console is still connected — watch for boot messages. Press Ctrl+C to stop." (This allows the developer to see QNX boot output and diagnose the timeout cause.)

**Step 9: Detach mode exit**

If `--detach` was specified and boot reached READY, the `foundry qemu boot --detach` process exits with status 0. The QEMU process continues running in the background, managed via the state file.

---

## Sub-Phase 8.5 — `foundry qemu deploy` — Binary Deployment

### Purpose

`foundry qemu deploy` copies a compiled binary (or a directory of binaries) from the host to a running QNX QEMU instance using SCP, then sets executable permissions on the transferred file. It is designed to be called repeatedly during a development iteration cycle — build, deploy, test, fix, rebuild, re-deploy.

### Flags

**`<binary-path>`** (required positional): Path to the host-side file or directory to transfer.

**`--dest <path>`** (optional): Destination path on the guest. Default: `/tmp/<binary-basename>`. The `/tmp` default is chosen because it is writable without root on a standard QNX 8.0 image, and binaries in `/tmp` are always executable.

**`--user <username>`** (optional): SSH username on the guest. Default: `root`. Most QNX 8.0 development images allow root login for convenience; production images may require a different user.

**`--key <path>`** (optional): Path to an SSH private key. When omitted, the host's default key (`~/.ssh/id_rsa`, `~/.ssh/id_ed25519`, etc.) is tried in order. For QEMU localhost instances, `StrictHostKeyChecking=no` is always used (described below).

**`--recursive`** (optional flag): When set and `<binary-path>` is a directory, deploy the entire directory tree recursively using `scp -r` semantics.

**`--strip`** (optional flag): After transfer, run `strip <dest-path>` on the guest to remove debug symbols. Reduces binary size for tight-memory embedded scenarios.

### Pre-Deployment Checks

Before initiating any transfer:

1. Load the state file for the named instance. If status is not `READY`, fail with a clear message: "Instance '<name>' is not running. Start it with `foundry qemu boot <name>`."
2. Verify the source file or directory exists and is readable on the host.
3. Verify the QEMU process is still alive via PID check. If the process has died since the state file was written, update the state file to `ERROR` and fail with: "Instance '<name>' was running but the QEMU process (PID <pid>) has exited. The instance is no longer available."

### SCP Transfer Execution

The transfer is executed via a system `scp` subprocess (not via a pure-Rust SSH library). The rationale for using the system `scp` binary:

- Pure-Rust SSH libraries that support SCP file transfer exist but add significant dependency weight and complexity for a capability that the system already provides
- System `scp` is universally available on the target development hosts (Linux, macOS) — the same hosts where QNX SDP 8.0 is supported
- System `scp` correctly handles large files, progress reporting, and resume semantics without custom implementation

The SCP command is constructed with these fixed flags, always applied to localhost QEMU instances:

```
-o StrictHostKeyChecking=no
-o UserKnownHostsFile=/dev/null
-o LogLevel=ERROR
-P <ssh_port>
```

`StrictHostKeyChecking=no` and `UserKnownHostsFile=/dev/null` are applied **only** to connections to `127.0.0.1` on a port managed by foundry's state files. They are never applied to connections to real IP addresses or externally-specified SSH targets. The rationale: each `foundry qemu boot` may allocate a different port for the same instance name, and the host key will differ across QEMU boots. Requiring known-hosts verification for a localhost QEMU instance would force the developer to manually `ssh-keyscan` on every boot, which is friction the platform exists to eliminate. This tradeoff is explicitly documented in the tool's output — the localhost-only scope of the insecure setting is noted in the deploy output line.

**Retry policy:**
SCP is retried up to 3 times on connection failure (SSH connection refused or timeout — typically caused by brief network initialization lag in the guest). Between retries: 2-second wait after failure 1, 4-second wait after failure 2. If all 3 attempts fail with a connection error, the deploy fails with an actionable message. If any attempt fails with a non-connection error (file permissions, disk full, SSH authentication failure), it is not retried — only connection errors are transient enough to warrant retry.

### Post-Transfer Actions

After a successful SCP transfer:

1. Run `chmod +x <dest-path>` via SSH on the guest (described in Sub-Phase 8.6's SSH execution model). This ensures the binary is executable even if the SCP umask stripped the executable bit.
2. If `--strip` was specified, run `strip <dest-path>` via SSH. If `strip` is not available on the QNX guest image (not all images include it), this step is skipped with a warning rather than failing.
3. Update `last_active_utc` in the state file.

### Output

Success output:

```
✅ Deployed  myapp → /tmp/myapp  (instance: default, port 10022)
   Size:     1.2 MB (1,247,312 bytes)
   Duration: 0.84s
   Guest:    root@127.0.0.1:10022
```

---

## Sub-Phase 8.6 — `foundry qemu test` — Remote Binary Execution and Pass/Fail Capture

### Purpose

`foundry qemu test` deploys a binary to the guest (calling the same logic as `foundry qemu deploy`), executes it remotely via SSH, captures its stdout, stderr, and exit code, and reports a pass/fail verdict. It is the bridge between `foundry port`'s smoke test phase (Phase 5, Sub-Phase 5.9) and the QEMU instance — `foundry port` calls `foundry qemu test` internally to verify that a ported binary actually runs on QNX.

### Flags

**`<binary-path>`** (required positional): Path to the host-side binary to deploy and execute.

**`--args <arg...>`** (optional): Arguments to pass to the binary when executing on the guest. Separated by spaces; quoted to handle spaces in individual arguments.

**`--dest <path>`** (optional): Destination path on the guest (passed through to the deploy step). Default: `/tmp/<binary-basename>`.

**`--timeout <seconds>`** (optional): Maximum time to wait for the binary to exit. Default 30 seconds. If the binary does not exit within this window, it is killed via SSH and the test is declared TIMEOUT (a third outcome alongside PASS and FAIL).

**`--pass-on-exit <code>`** (optional, repeatable): Additional exit codes to treat as PASS. Default: only exit code 0 is PASS. For example, some test harnesses use exit code 1 to indicate test failures (which should be reported as FAIL, not PASS) but other non-zero codes for infrastructure errors (which should be treated differently). This flag allows calibration.

**`--env <KEY=VALUE>`** (optional, repeatable): Environment variables to set for the remote execution via the SSH command. Injected as `KEY=VALUE <binary>` in the remote shell invocation.

**`--no-deploy`** (optional flag): Skip the deploy step and assume the binary is already present at `--dest` on the guest. Used when the binary was already deployed by a previous `foundry qemu deploy` call in the same session.

**`--capture-output`** (optional flag): Capture stdout and stderr from the remote binary and include them in the JSON output. Without this flag, stdout and stderr are streamed to the local terminal in real time. With this flag, they are suppressed from the terminal and included in the result record only. Used by `foundry port`'s automated test pipeline.

### SSH Command Execution Model

Remote command execution uses the system `ssh` binary via a subprocess call, for the same reasons as the SCP choice in Sub-Phase 8.5: system SSH is universally available, correctly handles pseudoterminal allocation, and handles the full range of SSH behaviors without custom reimplementation.

The SSH invocation for remote execution:

```
ssh
  -o StrictHostKeyChecking=no
  -o UserKnownHostsFile=/dev/null
  -o LogLevel=ERROR
  -o ConnectTimeout=5
  -p <ssh_port>
  root@127.0.0.1
  "<env-prefix> timeout <timeout_seconds> <dest-path> <args>"
```

`ConnectTimeout=5` limits the TCP-level connection attempt to 5 seconds. If the guest is unreachable, this fails fast rather than hanging.

The remote command is wrapped in QNX's `timeout` utility (or the equivalent POSIX `timeout` command if available on the guest image) to enforce the `--timeout` limit on the guest side. If `timeout` is not available on the guest (not all QNX 8.0 images include it), the timeout is enforced on the host side by the subprocess wait: the `tokio::process` await is given a deadline corresponding to `--timeout`, and if the deadline expires, the subprocess (and thus the SSH connection) is killed, which also kills the remote process.

### Verdict Determination

The test verdict is determined from the SSH subprocess exit code:

- **PASS**: The SSH subprocess exits with code 0, meaning the remote command exited with code 0 (or another code specified in `--pass-on-exit`)
- **FAIL**: The SSH subprocess exits with a non-zero code that maps to the remote binary's exit code (SSH passes through the remote exit code when the connection itself succeeds). Any exit code not in the PASS set is FAIL.
- **TIMEOUT**: The timeout deadline was reached before the subprocess exited. The remote process was killed.
- **CONNECT_ERROR**: The SSH subprocess failed to connect at all (exit code 255 in SSH's convention for connection errors). The binary was not executed.
- **DEPLOY_ERROR**: The deploy step failed before execution was attempted.

### Output Formats

**Terminal output (streaming mode, without `--capture-output`):**

```
⏳ Testing  myapp  on instance default (root@127.0.0.1:10022)
   Deploying...  ✅ /tmp/myapp (1.2 MB, 0.84s)
   Executing:    /tmp/myapp --test-mode
   
   [stdout] Running myapp test suite...
   [stdout] test_connect ... PASS
   [stdout] test_send    ... PASS
   [stdout] test_recv    ... PASS
   [stdout] All 3 tests passed.
   
   ✅ PASS  exit code 0  (2.34s)
```

**Terminal output (failure):**

```
   [stdout] Running myapp test suite...
   [stdout] test_connect ... PASS
   [stdout] test_send    ... FAIL (errno 111: Connection refused)
   [stderr] Assertion failed at tests/test_send.c:42

   ❌ FAIL  exit code 1  (1.21s)
```

**JSON output (with `--format json` or when called programmatically by `foundry port`):**

```json
{
  "verdict": "PASS",
  "exit_code": 0,
  "duration_ms": 2341,
  "binary": "/tmp/myapp",
  "instance": "default",
  "stdout": "Running myapp test suite...\nAll 3 tests passed.\n",
  "stderr": "",
  "timeout_ms": 30000,
  "deploy_duration_ms": 840
}
```

---

## Sub-Phase 8.7 — `foundry qemu shell` — Interactive Shell

### Purpose

`foundry qemu shell` opens an interactive SSH session into the named QEMU instance. It is the developer's direct access point to the QNX environment — for manual investigation, debugging, running commands by hand, inspecting `/proc` or `/dev`, or trying things the other sub-commands do not cover.

### Implementation

`foundry qemu shell` replaces the current process with an `ssh` process using `exec()` (Unix) or `CreateProcess()` and process-wait (Windows) so the interactive session takes over the terminal completely, with no foundry wrapper layer consuming keypresses or buffering output.

The SSH command constructed:

```
ssh
  -o StrictHostKeyChecking=no
  -o UserKnownHostsFile=/dev/null
  -o LogLevel=ERROR
  -p <ssh_port>
  root@127.0.0.1
```

No `-t` flag is passed explicitly — `ssh` auto-allocates a pseudoterminal when its stdin is a TTY, which covers the interactive use case. The developer gets a full PTY-backed QNX shell with terminal size negotiation, control sequences, job control, and signal handling all working correctly through the PTY.

### Pre-Shell Checks

Before exec-ing into SSH:
1. Load state file — instance must be `READY`
2. PID liveness check — QEMU process must still be alive

If either check fails, the error is printed and the process exits without attempting the SSH connection. The developer is not left staring at an SSH connection timeout.

### Flags

**`--user <username>`**: Remote user. Default `root`.

**`--key <path>`**: SSH private key. Default: system default.

**`--command <cmd>`**: Execute a single command and exit (non-interactive). When this flag is set, `-t` is not allocated and the command's exit code is forwarded as `foundry qemu shell`'s exit code. This flag distinguishes `shell` from `test` — `shell --command` is for one-off administrative commands; `test` is for structured pass/fail evaluation.

---

## Sub-Phase 8.8 — `foundry qemu status` — Instance Status Report

### Purpose

`foundry qemu status` reports the current state of one or all named instances. It is the answer to "what is running right now?" — analogous to `docker ps` for QEMU instances managed by foundry.

### Invocation Variants

**`foundry qemu status`** (no instance name): Reports status of all known instances — all state files in the instances directory.

**`foundry qemu status <name>`**: Reports status of the named instance only.

**`foundry qemu status --json`**: Forces JSON output for all instances, one JSON object per line (newline-delimited JSON), suitable for scripting.

### Status Report Algorithm

For each instance state file found (or just the named one):

**Step 1 — Read state file.** Parse the JSON. If the file is malformed, report the instance as `UNKNOWN` with a note that the state file is corrupt.

**Step 2 — Liveness verification.** If the state file says `READY` or `STARTING`:
- Check PID liveness via `kill(pid, 0)` / `OpenProcess`
- If the process is dead, the instance's true state is `STOPPED` (it exited without being stopped by foundry). Update the state file to `STOPPED` and report accordingly.
- If the process is alive, verify SSH reachability with a single non-retried TCP connection attempt (500ms timeout). Report `READY (verified)` if TCP connects, `READY (unverified — SSH unreachable)` if it does not.

**Step 3 — QMP query (optional, best-effort).** If the state file has a `qmp_port`, attempt to connect to the QMP socket and send a `query-status` command. The response includes the QEMU internal state: `running`, `paused`, `shutdown`, etc. This supplements the state file status with live QEMU-internal information. If QMP is unavailable or the query fails, skip this step — it is informational enhancement, not required.

**Step 4 — Display.**

Terminal output (single instance):

```
Instance:    default
Status:      ✅ READY (verified)
Architecture: x86_64
Image:       /home/user/qnx/images/qnx800-x86.ifs
Memory:      512 MB
SSH:         ssh -p 10022 root@127.0.0.1
QMP:         127.0.0.1:10222
PID:         48291
KVM:         ✅ Enabled
Boot time:   2026-12-16 09:14:23 UTC (42 minutes ago)
Last active: 2026-12-16 09:48:11 UTC (8 minutes ago)
```

Terminal output (all instances, tabular):

```
NAME       STATUS    ARCH     SSH PORT  PID    AGE
default    READY     x86_64   10022     48291  42m
arm-test   STOPPED   aarch64  —         —      3h ago
ci-runner  READY     x86_64   10023     49102  7m
```

**`--logs` flag:** When combined with a single-instance `status`, appends the last 50 lines of the serial console log file (the `<name>-serial.log` written during detached boot) to the status output. This is the primary mechanism for diagnosing a VM that booted but is not responding correctly — the serial console shows QNX kernel messages, driver initialization, and service startup output.

---

## Sub-Phase 8.9 — `foundry qemu stop` — Graceful and Forced Shutdown

### Purpose

`foundry qemu stop` shuts down a named QEMU instance cleanly. "Cleanly" means: QNX is given the opportunity to flush filesystem buffers and run its shutdown sequence before the QEMU process is terminated. Force-killing a QEMU process without guest shutdown notification can corrupt any writable disk image the guest has open.

### Flags

**`--force`**: Skip the graceful shutdown sequence and immediately send SIGKILL to the QEMU process. Used when the guest is unresponsive and graceful shutdown cannot be performed. The state file is updated to `STOPPED` after the kill.

**`--timeout <seconds>`**: Maximum time to wait for the guest to shut down gracefully before escalating to SIGTERM and then SIGKILL. Default 15 seconds.

### Graceful Shutdown Sequence

The stop sequence uses a three-stage escalation strategy, with each stage given a time window before escalating:

**Stage 1 — QMP System Powerdown (preferred, 10 seconds)**

If the state file has a `qmp_port`, attempt to connect to the QMP socket and send the `system_powerdown` command. This is equivalent to pressing the power button on a physical machine — it triggers an ACPI power-down event inside the guest, which QNX 8.0 handles by running its shutdown sequence (flushing buffers, stopping services in reverse startup order, sending SIGTERM to all processes). After sending the QMP command, poll the QEMU process for exit with 500ms intervals, up to the QMP stage timeout (default 10 seconds). If QEMU exits within this window, the shutdown is complete — go to Step 4.

**Stage 2 — SIGTERM to QEMU process (5 seconds)**

If QMP is unavailable, QMP connection failed, or Stage 1 timeout expired: send `SIGTERM` to the QEMU process (on Unix) or call `TerminateProcess()` with a grace period on Windows. SIGTERM causes QEMU to perform its own cleanup (closing disk image files cleanly) before exiting. Poll for exit with 500ms intervals up to 5 seconds. If QEMU exits, go to Step 4.

**Stage 3 — SIGKILL to QEMU process (immediate)**

If Stage 2 timeout expired: send `SIGKILL` (or forceful `TerminateProcess()` on Windows) to immediately terminate the QEMU process. This always works (unless the process is a zombie or requires kernel-level cleanup). After SIGKILL, the process exit is polled one more time — typically the process disappears within 500ms of SIGKILL.

**Step 4 — State file update and cleanup**

After QEMU exits: update the state file to `STOPPED`, clear `pid`, `qmp_port`, and `boot_time_utc`. Print a stop summary.

```
✅ Stopped  instance 'default'
   Method:   QMP powerdown (graceful)
   Duration: 3.2s
   Was:      READY for 42 minutes
```

**Stop-all variant:** `foundry qemu stop --all` iterates over all instances in `STARTING` or `READY` status and runs the graceful shutdown sequence for each, in parallel (concurrently using Tokio tasks), then waits for all to complete.

---

## Sub-Phase 8.10 — Multi-Instance Management

### Named Instances

Every `foundry qemu` sub-command accepts an optional `[name]` as its first positional argument. The name must consist of alphanumeric characters, hyphens, and underscores only — the same constraints as a valid filename component. If a name contains other characters, the command fails immediately with a validation error.

The name `default` is the implicit name used when no name is provided. This means single-VM developers never need to know about naming; multi-VM developers use names to distinguish instances:

```
foundry qemu boot x86-dev   --arch x86_64   --image ./images/qnx800-x86.ifs
foundry qemu boot arm-test  --arch aarch64  --image ./images/qnx800-arm.ifs
foundry qemu status
foundry qemu deploy x86-dev  ./build/myapp
foundry qemu test   arm-test ./build/myapp
foundry qemu stop --all
```

### Port Isolation

The port allocation algorithm (Sub-Phase 8.2) reads all existing state files before assigning ports, ensuring no two concurrently `READY` or `STARTING` instances share an SSH port or QMP port. Because the SSH and QMP port ranges are non-overlapping, there is also no risk of an SSH port colliding with another instance's QMP port.

### Concurrent Operation Safety

Multiple concurrent `foundry qemu` invocations (e.g., two separate terminal sessions both running `foundry qemu deploy` to different instances) are safe because:
- State file writes use the advisory lock + atomic rename protocol (Sub-Phase 8.1)
- The port allocator reads all state files inside the lock (preventing two simultaneous boots from allocating the same port)
- SSH and SCP subprocess invocations are independent OS processes with no shared Rust state
- There is no in-process shared mutable state between concurrent foundry invocations — each invocation is a fresh process with its own view of the state directory

---

## Sub-Phase 8.11 — Integration With Other Foundry Modules

### Integration With `foundry port` (Phase 5)

`foundry port`'s QEMU Deploy stage (Phase 5, Sub-Phase 5.9) calls into `foundry qemu` for two operations:

1. **Deploy:** Calls the same logic as `foundry qemu deploy` using the `default` instance. If no instance is running, `foundry port` prints a prompt: "No QEMU instance running. Would you like foundry to boot one now? (requires --image flag)" and optionally initiates a boot before proceeding.

2. **Test (smoke test):** Calls the same logic as `foundry qemu test` with the ported binary, using `--capture-output` and `--format json` to receive a structured result that `foundry port` incorporates into its iteration loop verdict.

The calling convention between `foundry port` and `foundry qemu` is not a library call or in-process function call — it is a sub-process invocation with `--format json` output, keeping the two modules independently buildable and independently testable.

### Integration With `foundry trace` (Phase 9)

`foundry trace capture` needs to know the SSH port of the running QEMU instance to initiate an SCP transfer of `.kev` files. It reads the state file for the named instance directly (not via a `foundry qemu` sub-command) because it needs the raw `ssh_port` value, not a formatted status report.

`foundry trace` also uses the same SSH execution model (system `ssh` subprocess, same flags) for running `tracelogger` on the guest to trigger kernel event capture.

### Integration With `foundry dashboard` (Phase 10)

The dashboard's QEMU Instances panel (second panel of the TUI) reads all instance state files periodically (every 2 seconds) and displays a live-updating table of instance names, statuses, SSH ports, and ages. The dashboard calls `foundry qemu status --json` as a subprocess every 2 seconds rather than reading state files directly, so the liveness verification logic (PID check, TCP SSH probe) in the status command is exercised automatically by the dashboard.

---

## Sub-Phase 8.12 — Error Handling and User Communication

### Boot Failure Diagnosis

When a boot sequence fails (SSH polling timeout or QEMU process exit before READY), the error message is designed to give the developer enough information to diagnose the problem without requiring deep QEMU knowledge.

**Failure type: QEMU process exited before SSH was ready**

```
❌ Boot failed  instance 'default'
   QEMU process (PID 48291) exited with code 1 after 2.3 seconds.
   
   Likely causes:
   • Image file not found or invalid format (check: file <image_path>)
   • Machine type incompatible with image architecture
   • Insufficient memory (try --memory 1024)
   
   Serial console log (last 20 lines):
   [qemu] QEMU 8.1.0 starting...
   [qemu] Loading /home/user/qnx800.ifs... done
   [qemu] Error: could not load initial ram disk
   
   Troubleshoot: foundry doctor --check qemu
```

**Failure type: SSH polling timeout**

```
❌ Boot failed  instance 'default'
   SSH not ready after 60 seconds (port 10022).
   
   The QEMU process is still running (PID 48291). Possible causes:
   • QNX image did not configure SSH (check if sshd is in +script)
   • Network not configured in the image (check for io-sock in +script)
   • Boot is slow — try --timeout 120
   
   Serial console (last 20 lines): [serial log excerpt]
   
   The QEMU process has been left running. To stop it:
     foundry qemu stop default
   To view the full serial log:
     foundry qemu status default --logs
```

### Common Error Messages

| Situation | Message |
|---|---|
| Instance not running when deploy/test/shell/stop requested | "Instance '<name>' is not running. Start it with: `foundry qemu boot <name>`" |
| Instance name has invalid characters | "Instance name '<name>' is invalid. Use only letters, numbers, hyphens, and underscores." |
| Image file does not exist | "Image not found: '<path>'. Check the path or set a default with `foundry qemu boot --image <path>`" |
| All ports exhausted | "No available ports in range 10022–10122. Stop some instances with `foundry qemu stop --all`." |
| Binary deploy fails authentication | "SSH authentication failed. Ensure the QNX image has root login enabled or specify --key <path>" |
| State file corrupt | "State file for instance '<name>' is corrupt. Remove it and retry: rm ~/.local/share/qnx-foundry/instances/<name>.json" |

---

## Sub-Phase 8.13 — Configuration

All configurable values for `foundry qemu` are readable from the foundry configuration file (the same TOML file used by all modules, following the 4-layer config model from Phase 1). The relevant keys and their defaults:

**`[qemu]` table:**

`default_arch = "x86_64"` — Default architecture when `--arch` is not specified and auto-detection is inconclusive.

`default_image = ""` — Path to the default QNX boot image. When set, `foundry qemu boot` does not require an `--image` flag.

`default_memory_mb = 512` — Default VM memory.

`default_timeout_s = 60` — Default SSH polling timeout.

`default_user = "root"` — Default SSH username for all SSH/SCP operations.

`x86_64_binary = ""` — Override path for `qemu-system-x86_64`. Useful when multiple QEMU versions are installed.

`aarch64_binary = ""` — Override path for `qemu-system-aarch64`.

`aarch64_bios_path = ""` — Default AArch64 UEFI firmware path.

`extra_flags = []` — Extra QEMU flags always appended to every boot command. Applied after all computed flags, allowing persistent customization (e.g., always adding a GDB stub).

`burst_threshold = 10` — (Shared with log analyzer) Default error burst threshold.

---

## Definition of Done — Phase 8

Phase 8 is complete when every condition below is verified:

**State file model:**
`foundry qemu boot` creates a state file with status `STARTING` before QEMU starts. The state file transitions to `READY` after SSH polling succeeds, `ERROR` on timeout, and `STOPPED` after `foundry qemu stop`. All fields in the schema (pid, ssh_port, qmp_port, arch, image_path, boot_time_utc, kvm_enabled, memory_mb) are correctly populated at their respective write times.

**Atomic state file writes:**
Two concurrent processes writing to the same state file (simulated in a test by racing two Tokio tasks writing to the same path via the lock + atomic rename sequence) never produce a corrupt state file. The reader always sees a complete, valid JSON document.

**Port allocation — no collisions:**
Booting two instances simultaneously (in two parallel test tasks) with the same port range always assigns distinct SSH and QMP ports to each instance. Verified by reading both state files after both reach `READY` and confirming no port is shared.

**Port allocation — exhaustion handling:**
When the SSH port range 10022–10122 is synthetically exhausted (by writing fake state files claiming all ports), `foundry qemu boot` fails with the port-exhaustion error message rather than hanging, crashing, or trying to bind a port outside the range.

**KVM/HVF detection:**
On a Linux host with `/dev/kvm` available: `kvm_enabled = true` in state file and `-accel kvm` in QEMU command line. On a Linux host without `/dev/kvm`: `kvm_enabled = false` and `-accel tcg,tb-size=512` in QEMU command line. Verified by inspecting the constructed command line (exposed in `--dry-run` mode, described below).

**Dry-run mode:**
`foundry qemu boot --dry-run` prints the full QEMU command line that would be constructed without actually starting QEMU. This is used in testing to verify correct argument construction for different architectures and acceleration modes without requiring a real QNX image.

**x86_64 command line correctness:**
`foundry qemu boot --dry-run --arch x86_64 --memory 512 --image fake.ifs` produces a command line containing: `-machine q35`, `-cpu max`, the correct acceleration flag, `-m 512M`, `-kernel fake.ifs`, `-netdev user,id=net0,hostfwd=tcp:127.0.0.1:<port>-:22`, `-device virtio-net-pci,netdev=net0`, `-serial mon:stdio` (or file redirect in detach mode), the QMP flag, and `-display none`.

**AArch64 command line correctness:**
`foundry qemu boot --dry-run --arch aarch64 --memory 512 --image fake.ifs` produces a command line containing: `-machine virt,gic-version=3`, `-cpu cortex-a53`, the correct acceleration flag, and all network/serial/QMP/display flags.

**SSH polling exponential backoff:**
Instrumented testing (via a mock TCP server that accepts connections only after a configurable delay) verifies that the polling sequence waits approximately 1s before attempt 1, 2s before attempt 2, 4s before attempt 3, and 4s before subsequent attempts. Total elapsed time for a successful poll at attempt 4 is approximately 7 seconds (1+2+4).

**QEMU liveness check during polling:**
When a fake QEMU process is spawned and killed after 3 seconds, `foundry qemu boot`'s polling loop detects the process death within 500ms and reports a boot failure without waiting for the full polling timeout.

**Deploy — SCP arguments verified:**
`foundry qemu deploy` constructs an SCP command containing `-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -P <ssh_port>`. Verified via dry-run or subprocess argument capture in tests.

**Deploy — retry on connection failure:**
When SCP fails with an SSH-level connection error (connection refused) exactly twice and succeeds on the third attempt, the deploy reports success. Verified with a mock SSH target that refuses the first two connections.

**Deploy — no retry on non-connection failure:**
When SCP fails with an authentication error (SSH-level error code indicating authentication failure), the deploy fails immediately without retry.

**Test — exit code mapping:**
A remote binary that exits with code 0 produces verdict `PASS`. Exit code 1 produces `FAIL`. SSH connection failure (code 255) produces `CONNECT_ERROR`. Timeout produces `TIMEOUT`. All verified with mock SSH targets.

**Test — JSON output:**
`foundry qemu test --format json` produces valid JSON with all required fields (verdict, exit_code, duration_ms, binary, instance, stdout, stderr, timeout_ms, deploy_duration_ms).

**Shell — exec behavior:**
`foundry qemu shell` replaces the foundry process with an `ssh` process (via `exec()` on Unix or equivalent on Windows). The PID of the resulting `ssh` process is not the foundry PID. Verified in an integration test by checking that the shell command's child process reports as `ssh` in its process name.

**Status — liveness verification:**
`foundry qemu status` with a state file saying `READY` but a dead QEMU process (PID that no longer exists) reports status as `STOPPED` and updates the state file to `STOPPED`. Verified with a test that creates a state file with a non-existent PID.

**Status — all instances:**
`foundry qemu status` with no instance name lists all state files in the instances directory, with correct status, arch, SSH port, PID, and age for each.

**Status `--logs`:**
`foundry qemu status default --logs` appends the last 50 lines of the serial console log file to the status output. Verified with a synthetic log file containing 100 known lines — exactly the last 50 appear in the output.

**Stop — QMP graceful shutdown:**
When QMP is available (mocked by a local TCP server responding to QMP protocol), `foundry qemu stop` sends `system_powerdown` as the first action and waits up to 10 seconds for the QEMU process to exit before escalating.

**Stop — SIGTERM escalation:**
When QMP is unavailable, `foundry qemu stop` sends SIGTERM as the first action. When the process does not exit within 5 seconds, SIGKILL is sent. State file transitions correctly through `STOPPING` → `STOPPED`.

**Stop -- force:**
`foundry qemu stop --force` sends SIGKILL immediately without attempting QMP or SIGTERM. State file is updated to `STOPPED`.

**Stop -- all:**
`foundry qemu stop --all` stops all instances in `READY` or `STARTING` status concurrently. With two running instances, both stop within approximately the same time as stopping one (concurrent, not sequential).

**Multi-instance port isolation:**
Two simultaneously running instances never share ports. Verified by booting three instances in sequence and confirming all six port values (3 SSH + 3 QMP) are distinct.

**Configuration integration:**
Setting `default_arch = "aarch64"` in the foundry config file causes `foundry qemu boot` without `--arch` to construct an AArch64 command line. Setting `default_memory_mb = 1024` causes `-m 1024M` in the command line. `--arch` flag overrides the config file value.

**Integration with `foundry port`:**
`foundry port` can call `foundry qemu deploy` and `foundry qemu test` via subprocess invocation and correctly parse the JSON output verdict from both. Verified in a Phase 5 integration test that calls Phase 8 logic.

**Integration with `foundry dashboard`:**
`foundry qemu status --format json` produces machine-readable JSON that the dashboard can parse into its QEMU Instances panel. All required fields (name, status, arch, ssh_port, pid, boot_time_utc, last_active_utc) appear in the JSON output.

**Demo-ready:**
`foundry qemu boot --image ./demo/qnx800-x86.ifs --detach` completes in under 90 seconds on the demo machine (or under 30 seconds with KVM enabled), reaching `READY` status with verified SSH connectivity. `foundry qemu deploy default ./demo/hello-qnx` completes in under 5 seconds. `foundry qemu test default ./demo/hello-qnx` produces a `PASS` verdict with captured output visible in under 10 seconds. `foundry qemu status` shows the running instance with correct details. `foundry qemu stop default` completes in under 5 seconds via QMP graceful shutdown. All five operations produce clean, visually polished terminal output suitable for the demo video's 0:55–1:30 segment.