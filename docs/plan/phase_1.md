# PHASE 1 — Core Infrastructure & Shared Services
### Deep Elaboration — All Sub-Phases, Algorithms, Technical Decisions & Everything You Need to Know

---

## PHASE 1.1 — Configuration System

### 1.1.1 — What the Configuration System Does
Every feature in QNX Foundry needs to know where QNX SDP is installed, what architecture to target, where the QEMU image lives, what SSH credentials to use, and many other settings. Without a central configuration system, every command would require the user to pass 10 flags every time. The configuration system solves this by reading settings from multiple sources, merging them in a defined priority order, and presenting a single resolved config object to all features.

### 1.1.2 — The Three-Layer Configuration Model
Configuration is resolved from three sources in strict priority order. Higher layers override lower layers:

**Layer 1 — Defaults (lowest priority)**
Built-in sensible defaults hardcoded into the application. If a user has never touched any configuration, the tool should still work for the most common setup. Examples: default architecture is `x86_64`, default QEMU memory is `2048MB`, default SSH port is `2222`, default output format is `human-readable colored text`.

**Layer 2 — Config File (middle priority)**
A TOML file stored in the user's standard config directory (`~/.config/qnx-foundry/` on Linux, `~/Library/Application Support/qnx-foundry/` on macOS). This is where the user's persistent preferences live. If the file doesn't exist, the system silently falls back to defaults — it never errors on a missing config file.

**Layer 3 — Environment Variables (high priority)**
Any setting can be overridden by an environment variable. This is essential for CI/CD pipelines where you cannot have a config file. Environment variable names follow the pattern `FOUNDRY_<SETTING_NAME>` in uppercase.

**Layer 4 — CLI Flags (highest priority)**
Flags passed directly on the command line override everything else. This is for one-off overrides: "just for this one command, use aarch64 instead of x86_64."

### 1.1.3 — Configuration Schema (What Settings Exist)
The full set of configuration settings the system must support, grouped by domain:

**QNX SDP Settings**
- Path to the QNX SDP 8.0 installation root
- Path to the QNX host tools directory (derived from SDP root, but overridable)
- Path to the QNX target sysroot (derived from SDP root, but overridable)
- Path to the QNX license file
- Default target architecture (`x86_64` or `aarch64`)
- Default target variant (`le` for little-endian — the only variant used in QNX 8.0)

**QEMU Settings**
- Path to the QEMU x86_64 binary
- Path to the QEMU aarch64 binary
- Path to the default QNX disk image
- Amount of RAM to give QEMU instances (in MB)
- Default SSH port for QEMU instances
- Whether to show the QEMU window or run headless

**SSH/SCP Settings**
- Default username for SSH into QNX (default: `root`)
- Path to the SSH private key file
- SSH connection timeout (seconds)
- Number of SSH connection retries before giving up

**Port Feature Settings**
- Maximum number of auto-fix iterations before giving up
- Default fix strategy: `patch` (rewrite source) or `shim` (link against libqnxcompat)
- Whether to automatically boot QEMU after a successful port
- Whether to automatically run smoke tests after deployment

**Output Settings**
- Output format: `human` (colored text), `json`, `quiet` (errors only)
- Whether to use color (can also be controlled by `NO_COLOR` env var)
- Log verbosity level: `error`, `warn`, `info`, `debug`, `trace`
- Directory where reports are written (default: current directory)

**Git Settings**
- Author name for auto-generated commits (defaults to global git config)
- Author email for auto-generated commits (defaults to global git config)
- Whether to auto-push generated patch branches to origin

### 1.1.4 — Config File Format & Structure
- Format: **TOML** (chosen over YAML for config files because TOML is designed specifically for config files, is easier to edit by hand, has clear semantics for types, and is the Rust ecosystem standard)
- The file is organized into sections matching the domain groups above: `[qnx]`, `[qemu]`, `[ssh]`, `[port]`, `[output]`, `[git]`
- Every field is optional — the file only needs to contain the values that differ from defaults
- All paths in the config file support tilde expansion (`~/` becomes the actual home directory) and environment variable expansion (`$QNX_HOST/...`)
- Comments are supported (TOML allows `#` comments) — the auto-generated config template should include explanatory comments for every field

### 1.1.5 — Config Initialization Flow
When the tool starts up, the configuration system runs through this algorithm:

1. Load built-in defaults into a config struct
2. Determine the config file path: check `FOUNDRY_CONFIG` env var first; if not set, use the platform-appropriate default location
3. If the config file exists, read and parse it; merge fields into the defaults (file values win over defaults)
4. Scan all environment variables matching `FOUNDRY_*`; merge them in (env vars win over file)
5. After argument parsing, merge any CLI flags passed by the user (CLI wins over everything)
6. Validate the final merged config: check that referenced paths actually exist on disk, check that required fields are set
7. If validation fails, produce a clear error message telling the user exactly which setting is missing or wrong and how to fix it
8. Return the final validated config struct to the calling feature

### 1.1.6 — The `foundry config` Command (not in original plan — add it)
A hidden bonus: a `foundry config` sub-command that helps users manage their config:
- `foundry config init` — creates a config file at the default location, pre-populated with all fields commented out and their default values shown
- `foundry config show` — prints the fully resolved config (all layers merged) so users can see exactly what the tool will use
- `foundry config validate` — runs the validation step and reports any issues
- This is useful for debugging ("why is foundry using the wrong QNX path?") and for getting new users set up quickly

### 1.1.7 — Config Struct Design Principles
- The config struct is **immutable** after initialization — no feature can modify config at runtime
- The config struct is **fully resolved** — no "maybe" values, no lazy loading; all paths are expanded and validated before the struct is handed to any feature
- The config struct is **cloneable and sendable across threads** — needed because tokio runs async tasks on a thread pool
- Every field has a documented type, default value, and description — this documentation doubles as the config file template

---

## PHASE 1.2 — QNX Compiler Wrapper

### 1.2.1 — Why a Wrapper Layer Exists
The QNX compiler (`qcc`) has a unique invocation model that is different from GCC or Clang. It is a wrapper around GCC that adds QNX-specific flags, sysroot configuration, and target multiplexing. Rather than having every feature in QNX Foundry know how to invoke `qcc` correctly, a single wrapper layer centralizes this knowledge. Every feature that needs to compile something calls this wrapper.

### 1.2.2 — What `qcc` Is and How It Works
- `qcc` is not a compiler itself — it is a driver that selects the right GCC cross-compiler for the target and adds the right QNX-specific flags automatically
- Target selection uses a "target tuple" in a QNX-specific format: `gcc_ntox86_64` for x86_64 or `gcc_ntoaarch64le` for 64-bit ARM little-endian
- The sysroot (where QNX headers and libraries live) is controlled by `$QNX_TARGET`
- `qcc` supports compilation, linking, and preprocessing — different modes are triggered by flags
- Library linking on QNX differs from Linux: `-lsocket` must be explicit, `-lpthread` / `-lrt` / `-ldl` must be removed (they are already in libc)

### 1.2.3 — The Compiler Wrapper Algorithm
The wrapper does the following every time a compile is requested:

**Step 1 — Environment Validation**
Before invoking anything, verify: `QNX_HOST` is set and points to a real directory, `QNX_TARGET` is set and points to a real directory, `qcc` binary exists and is executable. If any check fails, return a clear error immediately — do not attempt to invoke a broken toolchain.

**Step 2 — Command Construction**
Build the full command line:
- Binary: `$QNX_HOST/usr/bin/qcc`
- Target flag: `-Vgcc_ntox86_64` or `-Vgcc_ntoaarch64le` depending on configured arch
- Sysroot: automatically handled by qcc via `QNX_TARGET`
- Input files, output file, and additional flags passed by the caller
- Strip any Linux-incompatible flags the caller might have passed (this is a safety net — the porting rules handle this properly, but the wrapper is a last line of defense)

**Step 3 — Process Execution**
- Spawn `qcc` as a child process
- Capture both stdout and stderr separately (compiler errors go to stderr; some tools emit to stdout)
- Stream output in real-time to the terminal if in verbose mode (users should see compile progress, not just a frozen cursor)
- Also buffer the full output for programmatic parsing
- Set a configurable timeout (default: 5 minutes per compilation unit) — a hung compiler should not hang the entire tool

**Step 4 — Result Parsing**
Produce a structured `BuildResult` containing:
- Success/failure (based on exit code — 0 is success, anything else is failure)
- Full stdout and stderr as strings
- Exit code
- Duration of the compilation
- List of parsed diagnostics (see below)

**Step 5 — Diagnostic Extraction**
Parse the stderr output to extract structured diagnostics. `qcc` output follows a GCC-compatible format: `filename:line:column: severity: message`. The parsing algorithm:
1. Split stderr into lines
2. For each line, attempt to match the pattern `^(.+):(\d+):(\d+): (error|warning|note): (.+)$`
3. If matched, create a `Diagnostic` struct with: file path, line number, column number, severity, and message text
4. If not matched, treat the line as a continuation of the previous diagnostic (GCC often emits multi-line diagnostics)
5. Accumulate all diagnostics and return them as part of `BuildResult`

### 1.2.4 — Build System Abstraction
Not all projects are compiled with a direct `qcc` invocation. Some use CMake, some use Make, some use Autotools. The wrapper must handle all of these:

**Direct qcc invocation** — for simple single-file or Makefile projects: construct and run a qcc command directly

**CMake build** — for CMake projects:
1. Run `cmake` with the QNX toolchain file (generated by the porting feature) to configure the build
2. Run `cmake --build` to actually compile
3. Capture and parse the build output the same way as direct qcc

**Make build** — for plain Makefile projects:
1. Set environment variables that Makefile reads: `CC=qcc`, `CXX=q++`, `AR=ntox86_64-ar`, etc.
2. Run `make` with these environment variables injected
3. Capture and parse output

**Autotools build** — for configure-script projects:
1. Run `./configure` with cross-compilation flags (`--host`, `--build`, `CC=qcc`, etc.)
2. Run `make`
3. Capture and parse output

The wrapper exposes a unified interface regardless of which build system is underneath — callers don't need to know the difference.

### 1.2.5 — Incremental Build Tracking
For the porting feature's auto-fix loop, the wrapper needs to track whether a rebuild actually changed anything:
- After each build attempt, record a hash of all source files that were compiled
- On the next build attempt, compare hashes
- If no source files changed but the error list is identical to the previous run, the auto-fix loop is stuck and should stop
- This prevents infinite loops where a fix rule applies but doesn't actually resolve the error

### 1.2.6 — Compiler Version Detection
On startup, the wrapper runs a quick `qcc --version` to:
- Confirm qcc is working
- Extract and store the compiler version string
- This version is included in reports and in the `foundry doctor` output

---

## PHASE 1.3 — QEMU Process Manager

### 1.3.1 — Why QEMU Management Is Non-Trivial
QEMU is a long-running background process. The user might start it, then run several foundry commands across multiple terminal sessions, then stop it. The challenge is: how does foundry know if QEMU is already running? How does it find the right SSH port? How does it avoid starting a second QEMU if one is already up? The process manager solves this with a state file system.

### 1.3.2 — The State File Model
When foundry boots a QEMU instance, it writes a **state file** to a known location (`~/.local/share/qnx-foundry/instances/<instance-name>.json`). The state file contains:
- The QEMU process ID (PID)
- The architecture (x86_64 or aarch64)
- The SSH port being used
- The path to the disk image that was booted
- The timestamp when it was booted
- The current status (BOOTING, READY, STOPPED)

Every subsequent foundry command that needs QEMU reads this state file instead of trying to discover QEMU processes by scanning the process table.

### 1.3.3 — Port Allocation Algorithm
When booting a new QEMU instance, foundry must pick an SSH port that is not already in use. The algorithm:
1. Start with the configured default port (e.g., 2222)
2. Attempt to bind a TCP listener on that port
3. If the bind succeeds, that port is free — release the listener and use that port for QEMU
4. If the bind fails (port in use), increment by 1 and try again
5. Try up to 20 consecutive ports before failing with an error
6. Write the chosen port to the state file

This algorithm is used because simply picking a random port can lead to confusing behavior; starting from a known base and incrementing is predictable and debuggable.

### 1.3.4 — QEMU Boot Sequence Algorithm
Booting QEMU and knowing when it is actually ready to accept SSH connections is the core challenge:

**Step 1 — Pre-flight checks**
- Verify the disk image exists
- Verify the QEMU binary exists
- Verify the chosen SSH port is free (run port allocation)
- Verify no existing instance is already running (check state file)

**Step 2 — Construct QEMU command**
The QEMU command line varies by architecture but always includes:
- The disk image to boot
- Memory amount
- Network configuration (user-mode networking with SSH port forwarding)
- Serial console (so foundry can optionally watch boot messages)
- Headless mode (no GUI window, unless configured otherwise)
- KVM acceleration if available on the host (dramatically speeds up boot)

**Step 3 — Write initial state file**
Write the state file with status `BOOTING` and the PID of the QEMU process before the instance is ready. This prevents duplicate boots if the user runs foundry in another terminal while QEMU is starting.

**Step 4 — Wait for SSH readiness**
This is a polling loop — QEMU does not signal when it is ready, so foundry must probe:
1. Sleep 2 seconds (let QEMU initialize before attempting anything)
2. Attempt a TCP connection to `localhost:<ssh-port>`
3. If the connection is refused, wait 1 second and retry
4. If the connection succeeds, attempt a minimal SSH handshake
5. If the SSH handshake succeeds, the instance is ready
6. Repeat with exponential backoff: waits of 1s, 2s, 4s, 4s, 4s... (capped at 4s to avoid long waits)
7. Timeout after a configurable total wait time (default: 60 seconds)
8. If timeout is reached, kill the QEMU process, delete the state file, and return an error

**Step 5 — Update state file**
Update the state file status from `BOOTING` to `READY`.

**Step 6 — Report**
Print the instance name, SSH command the user can use to connect manually, and the time it took to boot.

### 1.3.5 — QEMU Shutdown Algorithm
Clean shutdown is important — an abruptly killed QEMU can corrupt the disk image:

**Graceful path:**
1. SSH into the instance
2. Run the QNX shutdown command (`shutdown` or `slay procnto`)
3. Wait up to 15 seconds for the QEMU process to exit naturally
4. Delete the state file

**Forced path (if graceful fails or times out):**
1. Send SIGTERM to the QEMU process (PID from state file)
2. Wait 5 seconds
3. If still running, send SIGKILL
4. Delete the state file

**Stale state file detection:**
If the state file exists but the PID is no longer running (checked via `/proc/<pid>/` on Linux or `kill -0` on macOS), the state file is stale — delete it and report that the instance was already stopped.

### 1.3.6 — Multi-Instance Support
Foundry supports multiple named QEMU instances simultaneously (useful for testing on both x86 and ARM at the same time). Each instance has a unique name (default: `default`). All commands that interact with QEMU accept an optional `--instance <name>` flag. The state file naming convention encodes the instance name. The status command lists all instances from all state files.

### 1.3.7 — KVM/Hypervisor Detection
On Linux, QEMU can use KVM hardware acceleration for dramatically faster VMs. The process manager checks:
- Does `/dev/kvm` exist?
- Does the current user have read/write permission to `/dev/kvm`?
- If yes to both: add KVM acceleration flags to the QEMU command
- If no: boot without acceleration but warn the user (QNX may be very slow without KVM)
On macOS, check for HVF (Hypervisor.framework) availability for Apple Silicon.

---

## PHASE 1.4 — SSH/SCP Remote Executor

### 1.4.1 — Role of This Component
Once QEMU is running, foundry needs to execute commands on the QNX instance and transfer files to/from it. This component wraps SSH and SCP into a clean programmatic interface. Every other feature that needs to interact with a live QNX instance calls this component — they never construct SSH commands themselves.

### 1.4.2 — Connection Model
- Connections are **ephemeral** — a new SSH connection is made for each command
- Why not persistent connections: QNX SSH may not support SSH multiplexing reliably; ephemeral connections are simpler and more robust for scripted use
- Each connection attempt uses a **timeout** — if SSH doesn't connect within the timeout, it is a failure, not a hang
- Connection parameters (host, port, username, key) all come from the configuration system

### 1.4.3 — SSH Command Execution Algorithm
When a caller wants to run a command on the QNX instance:

1. Build the SSH command: `ssh -i <key> -p <port> -o StrictHostKeyChecking=no -o ConnectTimeout=<timeout> root@localhost <command>`
   - `StrictHostKeyChecking=no` is used because the QEMU instance's host key changes every time the disk image is booted — asking for confirmation would block automation
   - `ConnectTimeout` prevents indefinite hangs
2. Spawn the SSH process via the async process executor
3. Capture stdout and stderr separately
4. Wait for completion with an overall timeout (command-level timeout, not just connection timeout)
5. Return a structured `RemoteResult`: exit code, stdout, stderr, duration

**StrictHostKeyChecking note:** This is a security trade-off that is acceptable only for local QEMU instances (connecting to localhost). The process manager must enforce that this component is only ever used for localhost connections — never for remote network hosts.

### 1.4.4 — SCP File Transfer Algorithm
For deploying binaries and retrieving files from the QNX instance:

**Upload (host → QNX):**
1. Build the SCP command: `scp -i <key> -P <port> -o StrictHostKeyChecking=no <local-path> root@localhost:<remote-path>`
2. For large binaries, show a progress indicator (integrates with the `indicatif` progress bar)
3. After upload, verify the file exists on the remote by running `ls -la <remote-path>` via SSH
4. If verification fails, retry the upload once before failing

**Download (QNX → host):**
1. Same as upload but with reversed path order
2. After download, verify the local file exists and is non-empty
3. Used by the trace feature to pull `.kev` trace files back to the host

### 1.4.5 — Connection Health Check
A simple function that tests whether the QNX instance is reachable and responding:
- Attempt SSH and run `/bin/true` (the simplest possible command that always succeeds)
- Returns `Reachable` or `Unreachable` with an optional error message
- Used by: `foundry qemu status`, `foundry doctor`, the boot wait loop, and the porting auto-deploy step

### 1.4.6 — Retry Logic
Network operations fail transiently. The retry policy:
- Maximum 3 retries for connection failures
- No retry for command failures (the command ran but returned a non-zero exit code — retrying is wrong)
- Exponential backoff between retries: 1s, 2s, 4s
- Each retry is logged at the `debug` level so users can see it when verbose mode is on

### 1.4.7 — Binary Stripping Before Deploy
QNX binaries compiled in debug mode are very large. Before SCP upload, optionally strip debug symbols to reduce transfer time:
- Check if `ntox86_64-strip` or `ntoaarch64le-strip` is available
- If available and strip mode is enabled, run the stripper on a copy of the binary before upload
- This is a configuration option — always strip, never strip, or ask (default: strip in release mode, don't strip in debug mode)

---

## PHASE 1.5 — Git Integration

### 1.5.1 — Why Git Integration Is a Core Service
The porting feature needs to: clone repositories, create branches, stage changes, commit them, generate patch files, and produce upstream PR descriptions. The migration feature needs to report what files changed. These are not trivial operations — building them on top of a proper git library (rather than shelling out to `git` commands) gives structured access to the repository object model.

### 1.5.2 — The Underlying Library: libgit2
- All git operations use `libgit2` via its Rust bindings (`git2` crate)
- Why libgit2 and not shelling out to `git`: structured error handling, no dependency on git being in PATH, consistent behavior across platforms, access to the full git object model
- libgit2 has the same behavior as command-line git for all the operations needed here

### 1.5.3 — Clone Operation
When the porting feature is given a GitHub URL:

**Algorithm:**
1. Validate the URL is a valid git remote URL (supports `https://` and `git@` formats)
2. Determine the clone destination: a temporary directory under `~/.local/share/qnx-foundry/workspaces/<repo-name>-<timestamp>/`
3. Begin clone with progress reporting — show a progress bar as objects are downloaded
4. If the target directory already exists (user ran the same URL before), offer to reuse it or re-clone fresh
5. After clone, verify the repository is valid (has at least one commit, has a working tree)
6. Detect the default branch name (`main` or `master` or other — do not assume)
7. Return the path to the cloned repository

**Shallow clone optimization:** For large repositories, use a shallow clone (depth=1) to only get the latest commit. This dramatically reduces download time. The user can override to a full clone if they need full history (e.g., for bisection).

### 1.5.4 — Branch Management
For the porting workflow, the git integration manages branches:

**Create porting branch:**
1. From the cloned repository's default branch, create a new branch named `qnx-port/<timestamp>` (e.g., `qnx-port/2026-12-10`)
2. Check out that branch
3. All subsequent patches will be committed to this branch
4. This preserves the original source unchanged on the original branch

**Branch naming convention:**
- Porting branches: `qnx-port/<date>`
- Migration branches: `qnx-migrate/<date>`
- These names are intentional — they are what an upstream project would want to see in a PR

### 1.5.5 — Staging and Committing Changes
After the patcher modifies source files, those changes must be committed:

**Algorithm:**
1. Run `git diff` on the repository to get the list of modified files
2. Stage only the files that were modified by the patcher (do not `git add .` — be surgical)
3. Construct a commit message following the Conventional Commits format:
   - Subject: `fix(qnx): port to QNX 8.0 - iteration N`
   - Body: list each rule that was applied, what file it touched, and what change was made
   - Footer: `QNX-Foundry-Version: <version>` (traceability)
4. Commit with the configured author name and email
5. Each iteration of the auto-fix loop creates one commit — the history becomes a readable record of what was fixed and in what order

### 1.5.6 — Patch Generation Algorithm
After all fixes are committed on the porting branch, generate a patch set for upstream submission:

**Algorithm:**
1. Find the merge base between the porting branch and the original default branch (this gives the set of commits that represent the porting work)
2. For each commit in the porting branch (since the merge base), generate a `.patch` file using the `format-patch` algorithm
3. Patch files are numbered sequentially: `0001-fix-qnx-epoll.patch`, `0002-fix-qnx-timerfd.patch`, etc.
4. Each patch file includes: commit message, author, date, diff
5. Write all patch files to a `patches/` subdirectory in the report output location
6. These patch files can be submitted directly to an upstream project's mailing list or attached to a GitHub PR

### 1.5.7 — Upstream PR Description Generator
The most valuable deliverable for the open-source community: an auto-generated PR description that an upstream maintainer can actually understand:

**Template sections:**
1. **Title:** "Add QNX 8.0 support"
2. **Problem description:** "This project does not currently build on QNX 8.0 due to N portability issues"
3. **Changes made:** Auto-generated list of every fix applied, written in human-readable prose: "Replace `epoll` usage with POSIX `poll` for compatibility with QNX 8.0 which does not provide `sys/epoll.h`"
4. **Testing:** "Built successfully with qcc (QNX 8.0 compiler) targeting x86_64 and verified with a smoke test on QEMU"
5. **QNX context:** Brief explanation of what QNX is and why the project might want to support it
6. **References:** Links to QNX documentation for each change made

**Algorithm for generating the changes section:**
- For each applied fix rule, map the rule ID to a human-readable prose template
- Fill in file names, line numbers, and specific API names
- Group related fixes together (all header fixes together, all API fixes together, etc.)
- Write the output as a Markdown document

### 1.5.8 — Repository State Detection
Before operating on a repository, the git integration must understand its current state:
- Is there a dirty working tree (uncommitted changes)? If yes, warn the user — foundry's patches will be mixed with their existing changes
- Is the repository in a mid-rebase or mid-merge state? If yes, refuse to operate and tell the user to clean up first
- Are there untracked files that might conflict with generated files? Warn but do not block

---

## PHASE 1.6 — Report Renderer

### 1.6.1 — Why a Shared Report Renderer
Three features produce reports: the porter, the migration scanner, and the analyzer. Without a shared renderer, each would implement its own ad-hoc output formatting — resulting in inconsistent style, duplicated code, and reports that look different from each other. The shared renderer ensures all reports look like they come from the same tool.

### 1.6.2 — The Three Output Formats

**Format 1 — Human-Readable Terminal Output**
Colored, formatted text designed for direct terminal reading. Uses:
- Color coding by severity: 🔴 red for errors/breaking, 🟡 yellow for warnings, 🟢 green for info/success
- Box-drawing characters for tables
- Indentation for hierarchy
- Bold for emphasis
- Progress indicators during long operations
- A summary section at the end (always): total counts, verdict, suggested next steps

**Format 2 — Markdown Report File**
A `.md` file written to disk. Designed for:
- Reading on GitHub (renders natively)
- Including in documentation
- Attaching to bug reports or PRs
Structure: title → summary table → executive verdict → detailed findings (each with file, line, severity, description, suggestion) → appendix with full rule reference

**Format 3 — HTML Report File**
The Markdown report converted to a self-contained HTML file (all CSS inlined, no external dependencies). Designed for:
- Sharing with people who don't use a Markdown viewer
- Including in the submission demo
- Opening directly in a browser
Uses `pulldown-cmark` to convert Markdown → HTML, then wraps it in a minimal but professional CSS template.

**Format 4 — JSON (for CI integration)**
Structured JSON output to stdout (not to a file). Every report can be emitted as JSON with `--json` flag. The JSON schema is consistent across all reports: `{ "tool": "...", "version": "...", "timestamp": "...", "result": { ... } }`. CI systems can consume this to fail pipelines on critical findings, track metrics over time, or feed results into dashboards.

### 1.6.3 — Report Data Model
Before rendering, every report is built as a structured data object (not strings). The rendering step takes this object and produces the desired output format. This separation means:
- The same data object can be rendered in any format without logic duplication
- The data object can be serialized to JSON trivially (it is already structured)
- Tests can verify the data content independently of the visual presentation

The common report structure:
- **Header**: tool name, version, timestamp, target (what was scanned/ported)
- **Summary**: counts by severity, overall verdict
- **Findings**: ordered list of individual findings, each with: ID, severity, category, file, line, message, suggested fix
- **Metadata**: duration, rule database version, QNX SDP version used

### 1.6.4 — Severity Levels
All findings across all features use a consistent severity taxonomy:
- **CRITICAL** — will prevent compilation or runtime; must fix
- **BREAKING** — API or behavior change; must address for correctness
- **WARNING** — potential issue; should address
- **INFO** — informational; good to know but no action required
- **PASS** — explicitly verified as correct

### 1.6.5 — The Verdict Algorithm
Every report produces a single overall verdict:
- If any `CRITICAL` findings exist → verdict is `FAILED`
- If no `CRITICAL` but any `BREAKING` findings exist → verdict is `ACTION REQUIRED`
- If no `CRITICAL` or `BREAKING` but any `WARNING` findings exist → verdict is `WARNINGS PRESENT`
- If only `INFO` or `PASS` findings exist → verdict is `CLEAN`
This verdict is the first thing shown in the report and the first field in the JSON output — CI systems can check this single field without parsing the full findings list.

### 1.6.6 — Report Deduplication
The porter might apply the same fix rule to 50 different files. Listing all 50 as separate findings makes the report unreadable. The deduplication algorithm:
- Group findings by rule ID
- For each rule, show: the rule description once, then a collapsed list of all affected files
- In the terminal output: show the rule once with a count ("applied to 23 files") and a `--verbose` flag to expand
- In the Markdown/HTML output: use an expandable `<details>` block for large groups

### 1.6.7 — Report Persistence
- Reports are written to a `reports/` directory in the current working directory by default
- File naming convention: `<tool>-<target>-<timestamp>.<ext>` (e.g., `port-spdlog-2026-12-10T14-30-00.md`)
- Both Markdown and HTML versions are always written simultaneously (not a choice — write both)
- JSON is only written if `--json` is explicitly passed (it goes to stdout for piping, not to a file)
- After writing, print the report file path so the user knows where to find it

---

## PHASE 1.7 — Cross-Cutting Concerns

### 1.7.1 — Logging Architecture
All six components above use a unified structured logging system:
- Logging levels: `error`, `warn`, `info`, `debug`, `trace`
- Default level in production: `warn` (quiet by default)
- Log output goes to stderr (not stdout — stdout is reserved for actual output that might be piped)
- In verbose mode (`-v`): level drops to `info`
- In very verbose mode (`-vv`): level drops to `debug`
- In trace mode (`-vvv`): level drops to `trace` (extremely detailed, for debugging foundry itself)
- Log format: `[LEVEL] <component>: <message>` (human-readable) or JSON (when `--json` is active)

### 1.7.2 — Error Handling Philosophy
- All errors are either **recoverable** or **unrecoverable**
- Recoverable errors: a single file fails to parse → log a warning and continue with the rest
- Unrecoverable errors: `qcc` is not found → stop immediately with a clear error message
- Error messages must always answer: what went wrong, in what component, what the user should do about it
- Error messages must never expose internal implementation details (stack traces are logged at `debug` level, never shown to the user unless `--debug` is explicitly set)
- Chain errors: when an error occurs deep in a component, it is wrapped with context as it propagates up: "Failed to run porting pipeline → Failed to build project → qcc exited with code 1 → undefined reference to `epoll_create1`"

### 1.7.3 — Async Concurrency Model
All six components are designed to work in an async context (tokio):
- All I/O operations (file reads, process spawning, network) are async
- CPU-bound work (tree-sitter parsing, error message parsing) runs on a thread pool via `tokio::spawn_blocking`
- The configuration system is synchronous (it completes before any async work begins)
- The report renderer is synchronous (it runs at the end after all async work is done)
- This design allows the dashboard to show live progress while the port loop is running in the background

### 1.7.4 — Testability Design
Every component in Phase 1 is designed to be testable without a real QNX environment:
- The compiler wrapper accepts an injectable "executor" — in tests, the executor is a mock that returns pre-canned build output instead of invoking `qcc`
- The QEMU manager reads state files from an injectable directory — in tests, a temporary directory is used
- The SSH executor accepts an injectable transport — in tests, the transport is a mock that returns pre-canned command output
- The git integration works against real local git repos — tests create temporary repos as fixtures
- The report renderer is pure (no I/O side effects) — tests compare rendered output against expected strings

---

## PHASE 1.8 — Phase 1 Definition of Done

### How to know Phase 1 is complete and you are ready to move to Phase 2:

**Configuration System:**
- ✅ All 4 layers (defaults → file → env vars → CLI) resolve correctly
- ✅ Config validation catches missing/invalid settings with clear messages
- ✅ Tilde and env var expansion works in path fields

**Compiler Wrapper:**
- ✅ Correctly builds a simple "Hello World" C program for QNX 8.0 x86_64
- ✅ Correctly builds for aarch64 target
- ✅ Diagnostic extraction correctly parses all error/warning/note lines from qcc output
- ✅ Returns structured `BuildResult` with correct success/failure flag

**QEMU Manager:**
- ✅ Boots a QNX QEMU instance and waits for SSH readiness
- ✅ Writes correct state file with PID and SSH port
- ✅ Detects and rejects duplicate boot attempts
- ✅ Cleanly shuts down instance with graceful then forced path
- ✅ Stale state file detection works correctly

**SSH/SCP Executor:**
- ✅ Runs a remote command and returns stdout/stderr/exit code
- ✅ Uploads a file and verifies its existence on the remote
- ✅ Retry logic correctly retries on connection failure but not on command failure
- ✅ Health check returns correct status for running and stopped instances

**Git Integration:**
- ✅ Clones a public GitHub repository successfully
- ✅ Creates a correctly-named porting branch
- ✅ Stages and commits modified files with correct commit message format
- ✅ Generates valid `.patch` files from commits
- ✅ Generates a Markdown PR description document

**Report Renderer:**
- ✅ Renders a sample report in all 4 formats (terminal, Markdown, HTML, JSON)
- ✅ Deduplication groups multiple findings for the same rule correctly
- ✅ Verdict algorithm produces correct verdict for all 4 severity combinations
- ✅ JSON output validates against the defined schema

**Cross-Cutting:**
- ✅ All components log at the correct levels
- ✅ All components have unit tests that run without a real QNX environment (using mocks)
- ✅ All 6 components are exercised by the CI pipeline

> **Once all checks above are green, Phase 1 is done. The engine is ready. Move to Phase 2 — `foundry doctor`.**