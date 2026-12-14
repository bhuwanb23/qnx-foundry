# PHASE 2 — `foundry doctor` (Environment Health Checker)
### Deep Elaboration — All Sub-Phases, Algorithms, Technical Decisions & Everything You Need to Know

---

## PHASE 2.1 — Design Philosophy & Goals

### 2.1.1 — What `foundry doctor` Is
`foundry doctor` is the first command any user runs when they install QNX Foundry. Its job is to inspect the host machine from top to bottom and answer one question: **"Is this machine ready to build, port, and run QNX 8.0 software?"** It is the trust-building handshake between QNX Foundry and the developer. If doctor passes, the developer knows every other foundry command will work. If doctor fails, it tells them exactly what to fix and how.

### 2.1.2 — Design Goals
- **Zero false positives** — a check should never say ✅ when something is actually broken. It is better to show a warning than to silently pass a broken setup.
- **Zero ambiguity on failure** — every failed check must tell the user: what is missing, why it matters, and the exact steps to fix it. "Not found" is not an acceptable error message. "qcc not found — install QNX SDP 8.0 from https://blackberry.qnx.com and run `source $QNX_HOST/../qnxsdp-env.sh`" is acceptable.
- **Fast** — the entire doctor run should complete in under 10 seconds. Checks that require network calls are run last and have aggressive timeouts. Checks that only read the filesystem run first and are near-instant.
- **Non-destructive** — doctor only reads and probes. It never creates files, never modifies the environment, never starts processes (except for version queries). Running doctor on a production machine should be completely safe.
- **Composable with CI** — every piece of information doctor produces must be available in machine-readable JSON so CI pipelines can gate on specific checks.

### 2.1.3 — The User Experience Model
When a user runs `foundry doctor`, they see a live checklist building up in real time — each check appears as it completes, with a spinner while it is running. The experience is modeled after `brew doctor`, `flutter doctor`, and `rustup check` — tools that are beloved specifically because they make complex environment diagnosis feel simple.

The output has three zones:
1. **The checklist** — every check with its status icon and a one-line summary
2. **The detail section** — only shown for failed/warning checks; explains what is wrong and how to fix it
3. **The verdict banner** — a large, colored summary at the bottom: READY, PARTIAL, or NOT READY

### 2.1.4 — Check Severity Model
Not all checks are equally important. A missing optional tool should not block work, but a missing QNX compiler absolutely does. Each check has a severity level:

- **REQUIRED** — if this fails, QNX Foundry cannot function at all; contributes to `NOT READY` verdict
- **RECOMMENDED** — if this fails, most features work but some are degraded; contributes to `PARTIAL` verdict
- **OPTIONAL** — nice to have; failure is noted but does not affect verdict

### 2.1.5 — Verdict Calculation Algorithm
After all checks complete:
- If ANY `REQUIRED` check fails → verdict is `NOT READY`
- If ALL `REQUIRED` checks pass but ANY `RECOMMENDED` check fails → verdict is `PARTIAL`
- If ALL `REQUIRED` and ALL `RECOMMENDED` checks pass → verdict is `READY` (optional failures are still shown but don't affect the verdict)

---

## PHASE 2.2 — Check Categories Overview

There are **9 check categories**, each containing multiple individual checks. They run in this order (fastest and most fundamental first, slowest and most network-dependent last):

1. Environment Variables
2. QNX SDP 8.0 Installation
3. QNX Compiler (`qcc`)
4. QNX Build Utilities
5. Rust Toolchain & QNX Targets
6. QEMU Installation
7. Host System Tools
8. System Resources
9. Network Connectivity

Total individual checks: **32**

---

## PHASE 2.3 — Category 1: Environment Variables

### 2.3.1 — Why Environment Variables Are Checked First
Everything else depends on environment variables. If `QNX_HOST` and `QNX_TARGET` are not set, every subsequent check that relies on them will fail with confusing path-not-found errors. By checking env vars first and failing fast, the user gets one clear message instead of 15 cascading failures.

### 2.3.2 — Check 1: `QNX_HOST` Is Set
- **What it checks:** The environment variable `QNX_HOST` exists and is a non-empty string
- **Severity:** REQUIRED
- **Pass condition:** Variable exists and is non-empty
- **Fail message:** "`QNX_HOST` is not set. This variable points to the QNX host tools directory and is required for all compilation. Source the QNX environment script: `source <sdp-install-path>/qnxsdp-env.sh`"
- **Implementation note:** Use `std::env::var("QNX_HOST")` — do not read from any config file here; this check specifically verifies the shell environment

### 2.3.3 — Check 2: `QNX_TARGET` Is Set
- **What it checks:** The environment variable `QNX_TARGET` exists and is non-empty
- **Severity:** REQUIRED
- **Pass condition:** Variable exists and is non-empty
- **Fail message:** Same guidance as `QNX_HOST` — both are set by the same environment script

### 2.3.4 — Check 3: `QNX_HOST` Points to a Real Directory
- **What it checks:** The path in `QNX_HOST` actually exists on disk and is a directory
- **Severity:** REQUIRED
- **Pass condition:** `QNX_HOST` path exists on the filesystem
- **Fail message:** "`QNX_HOST` is set to `<value>` but that directory does not exist. Either QNX SDP is not installed at that path or the environment variable points to the wrong location."
- **Why separate from Check 1:** A variable can be set but pointing to a stale path (e.g., after reinstalling SDP to a different location)

### 2.3.5 — Check 4: `QNX_TARGET` Points to a Real Directory
- Same logic as Check 3 but for `QNX_TARGET`
- **Severity:** REQUIRED

### 2.3.6 — Check 5: `PATH` Contains QNX Host Bin Directory
- **What it checks:** The directory `$QNX_HOST/usr/bin` is present in the system `PATH`
- **Severity:** REQUIRED
- **Why this matters:** Even if `QNX_HOST` is set correctly, if the bin directory is not in `PATH`, commands like `qcc`, `mkifs`, and the other build tools will not be found
- **Pass condition:** Split `PATH` by `:` and check that `$QNX_HOST/usr/bin` appears in the list
- **Fail message:** "`$QNX_HOST/usr/bin` is not in your PATH. Add it: `export PATH=$QNX_HOST/usr/bin:$PATH`"

### 2.3.7 — Check 6: `QNX_LICENSE` Is Set (or License File Found)
- **What it checks:** Either `QNX_LICENSE` environment variable points to a valid `.lic` file, or the default license location (`~/.qnx/license/licenses`) contains a license file
- **Severity:** REQUIRED
- **Pass condition:** A license file is found at the env var path OR at the default path
- **Fail message:** "No QNX license file found. Register for a free QNX Everywhere license at https://blackberry.qnx.com/en/forms/sdp8-community"
- **Implementation note:** Do not validate the license content (that would require calling the license server) — just verify the file exists

---

## PHASE 2.4 — Category 2: QNX SDP 8.0 Installation

### 2.4.1 — Purpose
Confirm that the QNX Software Development Platform 8.0 (not 7.x, not 6.x) is installed and structurally complete — that all the expected subdirectories, headers, and libraries are present.

### 2.4.2 — Check 7: SDP Version Is 8.0
- **What it checks:** The installed QNX SDP version is 8.0, not an older version
- **Severity:** REQUIRED
- **How to detect version:** Read the `version.xml` or `version.info` file inside the SDP installation root (the SDP installer always creates this file)
- **Algorithm:**
  1. Determine the SDP root: go up two levels from `QNX_HOST` (since `QNX_HOST` = `<sdp-root>/<host-os>/x86_64`)
  2. Look for a version file in the SDP root
  3. Parse the version string
  4. Verify major version is 8 and minor is 0
- **Pass condition:** Version string begins with `8.0`
- **Fail message:** "QNX SDP version `<detected-version>` is installed, but QNX Foundry requires SDP 8.0. Download SDP 8.0 from the QNX developer portal."
- **Why strict about version:** QNX 8.0 changed internal APIs, removed features, and changed binary formats — a tool built for 8.0 simply cannot work correctly with 7.x

### 2.4.3 — Check 8: Target Sysroot Contains Expected Headers
- **What it checks:** Key QNX 8.0 headers are present in `$QNX_TARGET`
- **Severity:** REQUIRED
- **Headers to check for:** `sys/neutrino.h` (QNX core), `sys/slog2.h` (slogger2), `hw/inout.h` (hardware I/O), `sys/iomsg.h` (IPC)
- **Pass condition:** All 4 headers exist under `$QNX_TARGET/usr/include/`
- **Fail message:** "QNX SDP target sysroot appears incomplete — expected headers are missing. Try reinstalling QNX SDP 8.0."

### 2.4.4 — Check 9: Target Libraries Are Present
- **What it checks:** Key QNX libraries are present in the target sysroot
- **Severity:** REQUIRED
- **Libraries to check for:** `libc.so`, `libsocket.so`, `libm.so` (for both x86_64 and aarch64 target directories)
- **Pass condition:** All libraries exist under `$QNX_TARGET/<arch>/lib/`
- **Fail message:** "QNX target libraries are missing for `<arch>`. The SDP installation may be incomplete."

### 2.4.5 — Check 10: SDP x86_64 and aarch64 Targets Both Present
- **What it checks:** Both architecture targets are installed, not just one
- **Severity:** RECOMMENDED (not REQUIRED because a user might only need one arch)
- **Pass condition:** Both `$QNX_TARGET/x86_64` and `$QNX_TARGET/aarch64le` directories exist
- **Warning message if one is missing:** "Only the `<present-arch>` QNX target is installed. Install the `<missing-arch>` target from QNX SDP to use foundry with both architectures."

---

## PHASE 2.5 — Category 3: QNX Compiler (`qcc`)

### 2.5.1 — Purpose
Verify not just that `qcc` exists and runs, but that it can actually produce a working QNX binary. This is the most important check in the entire doctor run — if `qcc` is broken, nothing else works.

### 2.5.2 — Check 11: `qcc` Binary Exists and Is Executable
- **What it checks:** The `qcc` binary is present at `$QNX_HOST/usr/bin/qcc` and has execute permission
- **Severity:** REQUIRED
- **Pass condition:** File exists AND is executable
- **Fail message:** "`qcc` not found at `$QNX_HOST/usr/bin/qcc`. Verify that QNX SDP 8.0 is installed correctly and `$QNX_HOST` points to the right location."

### 2.5.3 — Check 12: `qcc` Version Query Succeeds
- **What it checks:** Running `qcc --version` exits with code 0 and produces parseable output
- **Severity:** REQUIRED
- **Algorithm:**
  1. Run `qcc --version` with a 5-second timeout
  2. Check exit code is 0
  3. Parse version string from output (expected format: `QCC <version>`)
  4. Store the version string for display in the doctor output
- **Pass condition:** Exit code 0 and version string is parseable
- **Fail message:** "`qcc` exists but failed to run. This may indicate a corrupted SDP installation or a missing shared library dependency."
- **Display on pass:** Show the detected qcc version in the success line: "`qcc` version 8.0.0 ✅"

### 2.5.4 — Check 13: `qcc` Can Compile a Minimal C Program (x86_64)
- **What it checks:** `qcc` can actually compile a trivial C program for the x86_64 QNX target, end to end
- **Severity:** REQUIRED
- **Algorithm:**
  1. Write a minimal C program source to a temporary file (the simplest possible valid C: `int main(){return 0;}`)
  2. Run `qcc -Vgcc_ntox86_64 -o <temp-output> <temp-source>` with a 15-second timeout
  3. Check exit code is 0
  4. Check the output binary was created
  5. Clean up all temporary files
- **Pass condition:** Exit code 0 and output binary exists
- **Fail message:** "`qcc` is installed but failed to compile a minimal program for x86_64. Error output: `<captured stderr>`. This may indicate a corrupted sysroot or license issue."
- **Why this matters:** A passing version query does not mean compilation works. License issues, missing sysroot files, or corrupted installations can break compilation while leaving the version query working.

### 2.5.5 — Check 14: `qcc` Can Compile a Minimal C Program (aarch64)
- **Same as Check 13** but targeting `aarch64le`
- **Severity:** RECOMMENDED
- **Fail message:** Same as above but for aarch64 — suggests installing the aarch64 target if missing

### 2.5.6 — Check 15: `q++` (C++ Compiler) Is Available
- **What it checks:** The C++ compiler (`q++`) is present and responds to `--version`
- **Severity:** RECOMMENDED
- **Why RECOMMENDED not REQUIRED:** Most porting work involves C++; without `q++`, the porter cannot handle C++ projects
- **Pass condition:** `q++` exists at `$QNX_HOST/usr/bin/q++` and exits with code 0 on `--version`

---

## PHASE 2.6 — Category 4: QNX Build Utilities

### 2.6.1 — Purpose
Several QNX-specific command-line tools beyond the compiler are needed for different features. This category checks each one.

### 2.6.2 — Check 16: `mkifs` Is Available
- **What it checks:** The `mkifs` tool (make image filesystem — creates QNX boot images) is present and callable
- **Severity:** RECOMMENDED
- **Why RECOMMENDED:** The analyze feature's buildfile linter uses mkifs concepts; the scaffold feature generates buildfiles. Actual mkifs invocation is not required for core functionality.
- **Pass condition:** `mkifs` exists in PATH and responds to `--help` or `--version` without crashing
- **Fail message:** "`mkifs` not found. The buildfile linter and image analysis features require mkifs. It should be installed as part of QNX SDP 8.0."

### 2.6.3 — Check 17: QNX Archiver and Related Bintools Are Available
- **What it checks:** The QNX binutils are present: `ntox86_64-ar`, `ntox86_64-objdump`, `ntoaarch64le-ar`, `ntoaarch64le-objdump`
- **Severity:** RECOMMENDED
- **Why these matter:** Building `libqnxcompat` as a static library requires the QNX archiver. Without it, only the shared library variant can be built.
- **Pass condition:** All 4 tools exist and are executable
- **Fail message:** "QNX binutils not found. Static library builds require the QNX archiver. These tools should be in `$QNX_HOST/usr/bin/`."

### 2.6.4 — Check 18: `usemsg` Is Available
- **What it checks:** The `usemsg` tool (embeds usage messages in QNX binaries) exists
- **Severity:** OPTIONAL
- **Why optional:** Only needed for the resmgr scaffold template to generate the most idiomatic QNX code

### 2.6.5 — Check 19: `pidin` Is Not Expected on Host (Educational Check)
- **What it checks:** This is an educational check that explicitly notes `pidin` and other QNX runtime tools are **target-side only** and are NOT expected on the host
- **Severity:** INFO (not a real check — just a note in the output)
- **Purpose:** New QNX developers often look for `pidin` on the host and get confused. By explicitly noting this, doctor proactively answers a common confusion.
- **Display:** Shows as an ℹ️ info line: "`pidin` and other QNX runtime utilities are target-side tools — they run on QNX, not on the host."

---

## PHASE 2.7 — Category 5: Rust Toolchain & QNX Targets

### 2.7.1 — Purpose
QNX Foundry is itself written in Rust. Building it from source requires a correct Rust setup. Additionally, any Rust code that runs on QNX (workloads, future rust ports) requires the QNX cross-compilation targets.

### 2.7.2 — Check 20: Rust Is Installed
- **What it checks:** `rustc` and `cargo` are present in PATH
- **Severity:** REQUIRED
- **Algorithm:** Run `rustc --version` and `cargo --version` and verify both exit with code 0
- **Pass condition:** Both exit with code 0
- **Fail message:** "Rust is not installed. Install it via rustup: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`"
- **Display on pass:** Show detected Rust version

### 2.7.3 — Check 21: Rust Version Meets Minimum Requirement
- **What it checks:** The installed Rust version is at least the minimum version required by QNX Foundry (pinned in the toolchain file)
- **Severity:** REQUIRED
- **Algorithm:**
  1. Parse the version string from `rustc --version` output (format: `rustc X.Y.Z (hash date)`)
  2. Compare major.minor.patch against the minimum version
  3. Semantic version comparison: major first, then minor, then patch
- **Pass condition:** Installed version ≥ minimum required version
- **Fail message:** "Rust `<installed>` is older than the minimum required version `<minimum>`. Run `rustup update stable` to upgrade."

### 2.7.4 — Check 22: rustup Is Available
- **What it checks:** `rustup` is installed (required to manage toolchain components)
- **Severity:** RECOMMENDED
- **Why RECOMMENDED not REQUIRED:** Technically you can use Rust without rustup, but installing QNX targets requires rustup. Without it, QNX cross-compilation targets cannot be managed.
- **Pass condition:** `rustup --version` exits with code 0

### 2.7.5 — Check 23: QNX x86_64 Rust Target Is Installed
- **What it checks:** The `x86_64-pc-nto-qnx800` Rust target is installed
- **Severity:** RECOMMENDED
- **Algorithm:**
  1. Run `rustup target list --installed`
  2. Search the output for `x86_64-pc-nto-qnx800`
- **Pass condition:** Target appears in the installed list
- **Fail message:** "QNX x86_64 Rust target not installed. Run: `rustup target add x86_64-pc-nto-qnx800`"

### 2.7.6 — Check 24: QNX aarch64 Rust Target Is Installed
- **Same as Check 23** but for `aarch64-unknown-nto-qnx800`
- **Severity:** RECOMMENDED
- **Fail message:** "`rustup target add aarch64-unknown-nto-qnx800`"

### 2.7.7 — Check 25: Clippy and Rustfmt Are Installed
- **What it checks:** Both `clippy` and `rustfmt` components are installed via rustup
- **Severity:** OPTIONAL (needed for contributing to QNX Foundry, not for using it)
- **Algorithm:** `rustup component list --installed` and check for `clippy` and `rustfmt`
- **Display:** Shows as a combined single check line

---

## PHASE 2.8 — Category 6: QEMU Installation

### 2.8.1 — Purpose
QEMU is required for the qemu management feature, the porting auto-test step, and the codelab. This category verifies both QEMU variants are installed and functional.

### 2.8.2 — Check 26: QEMU x86_64 Is Installed
- **What it checks:** `qemu-system-x86_64` is in PATH and runs
- **Severity:** RECOMMENDED
- **Algorithm:**
  1. Try to find `qemu-system-x86_64` in PATH
  2. Run `qemu-system-x86_64 --version` with a 5-second timeout
  3. Parse version string from output
  4. Check version meets minimum (QEMU 7.0+)
- **Pass condition:** Found in PATH, version query succeeds, version ≥ 7.0
- **Fail message if not found:** "QEMU x86_64 not installed. Install it: Ubuntu: `sudo apt install qemu-system-x86`, macOS: `brew install qemu`"
- **Fail message if version too old:** "QEMU `<version>` is installed but QNX Foundry requires QEMU 7.0+. Upgrade QEMU."
- **Display on pass:** Show QEMU version

### 2.8.3 — Check 27: QEMU aarch64 Is Installed
- **Same as Check 26** but for `qemu-system-aarch64`
- **Severity:** RECOMMENDED

### 2.8.4 — Check 28: KVM Availability (Linux Only)
- **What it checks:** On Linux hosts, whether KVM hardware acceleration is available
- **Severity:** OPTIONAL (QEMU works without KVM but is very slow)
- **Algorithm:**
  1. Skip this check on macOS (it checks for HVF separately)
  2. Check if `/dev/kvm` exists
  3. Check if the current user can read and write `/dev/kvm`
- **Pass condition:** `/dev/kvm` exists AND current user has read/write access
- **Warning if kvm exists but no permission:** "`/dev/kvm` exists but you don't have permission. Add yourself to the `kvm` group: `sudo usermod -aG kvm $USER` (requires logout/login)"
- **Warning if no kvm at all:** "KVM is not available on this machine. QEMU will run without hardware acceleration — QNX boot times may be very slow (5+ minutes). Enable KVM in BIOS/UEFI settings."

### 2.8.5 — Check 29: QNX Disk Image Is Available
- **What it checks:** A QNX 8.0 bootable disk image exists at the configured image path
- **Severity:** OPTIONAL (the tool can function without it, but the qemu feature won't work)
- **Algorithm:**
  1. Check the configured image path in the config system
  2. If not configured, check a set of default locations (`~/qnx.img`, `~/.qnx/images/*.img`)
  3. If found, verify the file is non-empty (minimum size: a valid QNX image is at least several MB)
- **Pass condition:** An image file is found and is at least 10MB in size
- **Info if not found:** "No QNX disk image found. The `foundry qemu` feature requires a QNX 8.0 bootable image. Configure its path with: `foundry config set qemu.image_path <path>`"

---

## PHASE 2.9 — Category 7: Host System Tools

### 2.9.1 — Purpose
Several standard Unix tools are used by foundry as external programs. These are normally present on any developer machine but are worth checking — especially on minimal CI environments.

### 2.9.2 — Check 30: SSH Client Is Available
- **What it checks:** `ssh` is in PATH and responds to `--version` or `-V`
- **Severity:** RECOMMENDED
- **Why RECOMMENDED:** Without SSH, the qemu deploy, test, and shell commands don't work, and the porting auto-test pipeline can't run. Core analysis and porting (without auto-deploy) still work.
- **Pass condition:** `ssh -V` exits with output (SSH reports its version on stderr, not stdout — the check must accept output on either)
- **Fail message:** "SSH client not installed. Install OpenSSH: Ubuntu: `sudo apt install openssh-client`, macOS: included by default"

### 2.9.3 — Check 31: SCP Is Available
- **What it checks:** `scp` is in PATH
- **Severity:** RECOMMENDED
- **Note:** On modern OpenSSH, `scp` is the same package as `ssh` — if SSH passes, SCP almost certainly passes too. But check explicitly because some minimal environments have SSH without SCP.

### 2.9.4 — Check 32: Git Is Installed
- **What it checks:** `git` is in PATH and version ≥ 2.40
- **Severity:** REQUIRED
- **Why REQUIRED:** The porting feature uses git clone, branch, commit, and patch generation. Without git, the entire porting pipeline fails.
- **Algorithm:** Run `git --version`, parse the version number, compare
- **Fail message:** "Git not found or version too old. Install git 2.40+: Ubuntu: `sudo apt install git`, macOS: `brew install git`"

### 2.9.5 — Check 33: `cmake` Is Available
- **What it checks:** `cmake` is in PATH and version ≥ 3.21 (minimum version for proper QNX support in CMake)
- **Severity:** RECOMMENDED
- **Why RECOMMENDED:** Most Linux projects use CMake. Without CMake, the porter cannot handle CMake-based projects (the most common case).
- **Fail message:** "CMake not found or version too old. Install CMake 3.21+: `pip install cmake` or `sudo apt install cmake`"

### 2.9.6 — Check 34: `make` Is Available
- **What it checks:** `make` is in PATH
- **Severity:** RECOMMENDED
- **Why:** Many Linux projects (and QNX's own build system) use Make directly

### 2.9.7 — Check 35: Python ≥ 3.10 Is Available
- **What it checks:** Python 3.10+ is available as `python3` in PATH
- **Severity:** OPTIONAL
- **Why OPTIONAL:** Some helper scripts and the codelab use Python. The core tool is Rust and does not require Python.
- **Algorithm:** Run `python3 --version` and parse the version number

---

## PHASE 2.10 — Category 8: System Resources

### 2.10.1 — Purpose
Insufficient disk space or memory can cause mysterious failures during long builds. Proactively checking and warning about resource constraints prevents wasted time debugging fake errors.

### 2.10.2 — Check 36: Sufficient Free Disk Space
- **What it checks:** The filesystem containing the user's home directory has sufficient free space
- **Severity:** RECOMMENDED
- **Thresholds:**
  - `< 2 GB free` → FAIL (absolute minimum — a single QNX compilation can easily use 1GB in temp files)
  - `2–5 GB free` → WARNING (enough for basic use but tight for heavy porting work)
  - `> 5 GB free` → PASS
- **Algorithm:**
  1. Get the filesystem stats for the home directory using the OS's stat call
  2. Calculate free space in bytes
  3. Compare against thresholds
- **Fail message:** "Only `<X>GB` of disk space is free. QNX builds, QEMU images, and porting workspaces require at least 5GB. Free up disk space before proceeding."
- **Why check home directory:** QEMU images, build caches, and porting workspaces all go under `~/.local/share/qnx-foundry/` by default

### 2.10.3 — Check 37: Available RAM (Informational)
- **What it checks:** Total system RAM
- **Severity:** INFO only (never FAIL or WARNING — RAM is not something the user can easily change)
- **Display:** Shows system RAM as a note: "System RAM: 16GB — QEMU will be allocated 2GB (configurable)"
- **Algorithm:** Read from `/proc/meminfo` on Linux or `sysctl hw.memsize` on macOS

---

## PHASE 2.11 — Category 9: Network Connectivity

### 2.11.1 — Why Network Checks Are Last
Network checks are the most likely to be slow (due to timeouts on firewalled machines). By putting them last, the user sees all the fast checks complete quickly and only waits at the end. Also, network failures are almost never showstoppers — the tool works fine offline for most operations.

### 2.11.2 — Check 38: QNX License Server Reachability
- **What it checks:** The QNX license server is reachable over the network
- **Severity:** RECOMMENDED
- **Target:** The BlackBerry/QNX license validation server (the same server that qcc contacts when it starts)
- **Algorithm:**
  1. Attempt a TCP connection to the license server host on port 443
  2. Use a **hard timeout of 3 seconds** — do not wait longer than this
  3. If the connection is refused or times out, that is a failure
- **Pass condition:** TCP connection established within 3 seconds
- **Warning message if unreachable:** "QNX license server is unreachable. This may cause `qcc` to fail when compiling. Check your network connection or firewall. If you are on a corporate network, verify that outbound connections to the QNX license server are allowed."
- **Note:** Do not make an HTTP request — just a TCP connect. This is the lightest possible probe and does not send any data to the server.

### 2.11.3 — Check 39: GitHub Reachability
- **What it checks:** `github.com` is reachable over TCP port 443
- **Severity:** OPTIONAL
- **Why:** The porting feature clones from GitHub. If GitHub is unreachable, the porter will fail. Flagging this in doctor helps diagnose CI environments with restricted internet access.
- **Algorithm:** Same TCP connect approach as Check 38, with 3-second timeout
- **Info message if unreachable:** "GitHub is not reachable. The `foundry port` command requires GitHub access to clone repositories. This may be expected in air-gapped environments."

---

## PHASE 2.12 — Execution Architecture

### 2.12.1 — Parallel Check Execution
Not all checks are sequential. Many checks are independent of each other and can run concurrently for speed. The execution model uses three layers:

**Layer 1 — Sequential (must run first):**
Environment variable checks (1–6) run sequentially and synchronously because every other check depends on them. If any fail, the subsequent checks that depend on them are automatically skipped (marked as SKIPPED, not FAILED).

**Layer 2 — Parallel (run concurrently after Layer 1):**
These groups run in parallel using tokio tasks:
- Group A: SDP installation checks (7–10)
- Group B: Compiler checks (11–15)
- Group C: Build utilities (16–19)
- Group D: Rust toolchain (20–25)
- Group E: QEMU checks (26–29)
- Group F: Host tools (30–35)
- Group G: System resources (36–37)

**Layer 3 — Sequential (run last, after all others):**
Network checks (38–39) run last and sequentially because they can be slow and their results don't affect other checks.

### 2.12.2 — Skip Logic Algorithm
When a prerequisite check fails, dependent checks are automatically skipped rather than failing. The skip dependency map:
- If Check 1 (`QNX_HOST` set) fails → skip Checks 3, 4, 5, 7, 8, 9, 10, 11-15, 16-19 (everything that uses `QNX_HOST`)
- If Check 2 (`QNX_TARGET` set) fails → skip Checks 8, 9, 10, 13, 14 (everything that uses the sysroot)
- If Check 11 (`qcc` binary exists) fails → skip Checks 12, 13, 14 (can't test compilation if binary missing)
- If Check 20 (Rust installed) fails → skip Checks 21, 22, 23, 24, 25

Skipped checks appear in the output with a ⏭️ icon and "Skipped — requires `<check name>` to pass first." This prevents the user from being overwhelmed by 15 failures when the root cause is one missing environment variable.

### 2.12.3 — Live Progress Display Algorithm
The terminal output is built dynamically as checks complete:

1. At startup, print the section header for Category 1 and begin the checks
2. For each check: show a spinner next to the check name while it is running
3. When the check completes: replace the spinner with ✅, ❌, ⚠️, ⏭️, or ℹ️ and append the one-line result
4. When a category finishes: print a blank line before the next category header
5. After all checks complete: print the detail section (expanded explanations for all failures/warnings)
6. Print the final verdict banner

**Spinner behavior:** Use a 10-frame spinning character animation updating at 10Hz. Because checks run in parallel, multiple spinners may be active simultaneously — each on its own line.

**Color rules:**
- ✅ Green text — check passed
- ❌ Red text — REQUIRED check failed
- ⚠️ Yellow text — RECOMMENDED check failed or WARNING threshold
- ⏭️ Gray text — skipped
- ℹ️ Blue text — informational

### 2.12.4 — Detail Section Algorithm
After the checklist, only checks that failed or warned get expanded detail. The detail section:
1. Print a separator line
2. For each failed/warned check (in the order they appeared in the checklist):
   - Print the check name in bold
   - Print the full failure explanation (what is wrong + why it matters)
   - Print the fix instructions as a numbered list
   - Print a blank line between checks
3. If there are no failures or warnings, skip the detail section entirely and just show the verdict

---

## PHASE 2.13 — JSON Output Mode

### 2.13.1 — When JSON Mode Is Active
JSON mode is activated by passing `--json` or by setting `FOUNDRY_OUTPUT=json`. In JSON mode:
- No spinner animations (they would corrupt the JSON)
- No color codes
- No human-readable text
- Only a single JSON object printed to stdout when all checks complete

### 2.13.2 — JSON Schema
The complete JSON output structure:

```
{
  "tool": "foundry-doctor",
  "version": "<foundry version>",
  "timestamp": "<ISO-8601 timestamp>",
  "verdict": "READY" | "PARTIAL" | "NOT_READY",
  "summary": {
    "total": <number>,
    "passed": <number>,
    "failed": <number>,
    "warned": <number>,
    "skipped": <number>
  },
  "checks": [
    {
      "id": <number>,
      "name": "<check name>",
      "category": "<category name>",
      "severity": "REQUIRED" | "RECOMMENDED" | "OPTIONAL",
      "status": "PASS" | "FAIL" | "WARN" | "SKIP" | "INFO",
      "message": "<one-line result message>",
      "detail": "<full explanation, only present on FAIL/WARN>",
      "fix": "<fix instructions, only present on FAIL/WARN>",
      "duration_ms": <number>
    }
  ],
  "environment": {
    "host_os": "<os name and version>",
    "host_arch": "<x86_64 or aarch64>",
    "qnx_sdp_version": "<version or null>",
    "qcc_version": "<version or null>",
    "rust_version": "<version or null>",
    "qemu_x86_version": "<version or null>",
    "qemu_aarch64_version": "<version or null>"
  }
}
```

### 2.13.3 — CI Integration Patterns
Document how CI systems should use the JSON output:

**Gate on verdict:**
```
foundry doctor --json | jq -e '.verdict == "READY"'
```
Exits with code 0 if READY, non-zero otherwise. Use this to gate CI pipeline stages.

**Gate on specific check:**
```
foundry doctor --json | jq -e '.checks[] | select(.name == "qcc compile x86_64") | .status == "PASS"'
```

**Extract detected versions for CI metadata:**
```
foundry doctor --json | jq '.environment.qnx_sdp_version'
```

Include these patterns in the documentation as a "CI Integration" section.

---

## PHASE 2.14 — The Verdict Banner

### 2.14.1 — READY Verdict
Displayed when all REQUIRED and RECOMMENDED checks pass:
```
╔══════════════════════════════════════════════════╗
║  ✅  QNX FOUNDRY — ENVIRONMENT READY             ║
║  All systems go. You can use all foundry          ║
║  features with this machine.                      ║
╚══════════════════════════════════════════════════╝
```
Rendered in bold green.

### 2.14.2 — PARTIAL Verdict
Displayed when all REQUIRED checks pass but some RECOMMENDED checks fail:
```
╔══════════════════════════════════════════════════╗
║  ⚠️   QNX FOUNDRY — ENVIRONMENT PARTIAL          ║
║  Core features work. Some features are limited.  ║
║  See above for what to fix.                       ║
╚══════════════════════════════════════════════════╝
```
Rendered in bold yellow. Followed by: "Run `foundry doctor --fix` to see exact fix commands."

### 2.14.3 — NOT READY Verdict
Displayed when any REQUIRED check fails:
```
╔══════════════════════════════════════════════════╗
║  ❌  QNX FOUNDRY — ENVIRONMENT NOT READY         ║
║  Critical issues found. Foundry will not work    ║
║  correctly until these are resolved.             ║
╚══════════════════════════════════════════════════╝
```
Rendered in bold red.

### 2.14.4 — Exit Code Convention
`foundry doctor` returns a meaningful exit code — this is essential for CI use:
- Exit code `0` → READY
- Exit code `1` → PARTIAL (all required pass, some recommended fail)
- Exit code `2` → NOT READY (at least one required check fails)

This three-way exit code lets CI scripts distinguish between "good enough to proceed" and "completely broken."

---

## PHASE 2.15 — The `--fix` Flag (Bonus Feature)

### 2.15.1 — What It Does
`foundry doctor --fix` does everything the regular doctor does, plus for each failed check that has an automatable fix, it offers to fix it:

**Automatable fixes:**
- Add `$QNX_HOST/usr/bin` to PATH → Modifies shell profile (`~/.bashrc` or `~/.zshrc`)
- Install missing Rust QNX targets → Runs `rustup target add <target>`
- Install missing Rust components → Runs `rustup component add <component>`

**Non-automatable fixes (shows instructions only):**
- QNX SDP not installed → Can't automate, show download link
- qcc compile fails → Can't automate, show diagnostic info
- QEMU not installed → Can't automate, show install command for detected OS

### 2.15.2 — Safety Model for `--fix`
Before making any change:
- Print exactly what it is about to do
- Ask for confirmation (yes/no) unless `--yes` flag is also passed
- Never modify system files (only user-space config like shell profiles)
- Always back up any file it modifies (append `.foundry-backup` copy)
- Report what was done after each fix

---

## PHASE 2.16 — Phase 2 Definition of Done

### How to know Phase 2 is complete and you are ready to move to Phase 3:

**Functional checks:**
- ✅ All 39 checks are implemented and produce correct results on a properly configured machine (all pass)
- ✅ All 39 checks produce correct failure messages on a machine with that specific thing removed/broken
- ✅ Skip logic works: breaking the first env var check skips all 15 dependent checks
- ✅ Parallel execution is confirmed working (total runtime ≤ 10 seconds on a normal machine)

**Output quality:**
- ✅ Terminal output is visually clear: spinner during checks, correct icons, correct colors
- ✅ Detail section only appears when there are failures or warnings
- ✅ Verdict banner renders correctly for all three verdicts

**JSON mode:**
- ✅ `--json` flag produces valid JSON
- ✅ JSON output validates against the defined schema
- ✅ Exit codes are correct: 0 for READY, 1 for PARTIAL, 2 for NOT READY

**CI integration:**
- ✅ The three documented jq patterns work against the JSON output
- ✅ GitHub Actions CI runs `foundry doctor --json` as part of the pipeline (mock mode — with QNX checks expected to fail on GitHub runners, which is documented)

**Edge cases:**
- ✅ Runs correctly on macOS (no `/proc/meminfo`, uses `sysctl` instead)
- ✅ Runs gracefully with no network (network checks time out cleanly within 3 seconds)
- ✅ Runs gracefully with no QNX installed at all (env var checks fail, all dependent checks skip — does not crash)
- ✅ The `--fix` flag works for all automatable fixes

> **Once all checks above are green, Phase 2 is done. The first user-facing feature is complete. Move to Phase 3 — `foundry scaffold`.**