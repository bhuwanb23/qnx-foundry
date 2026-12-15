# PHASE 3 — `foundry scaffold` (Project Generator)
### Deep Elaboration — All Sub-Phases, Algorithms, Technical Decisions & Everything You Need to Know

---

## PHASE 3.1 — Design Philosophy & Goals

### 3.1.1 — What `foundry scaffold` Is
`foundry scaffold` is a project generator that creates fully working, correctly structured QNX 8.0 projects from a single command. It is the answer to one of the most documented pain points in the QNX ecosystem: **there is no "hello world" for QNX that actually works out of the box**. Every new QNX project requires the developer to already know the right compiler flags, the right sysroot configuration, the right CMake toolchain setup, the right way to structure a resource manager, and the right way to boot a test image in QEMU. `foundry scaffold` packages all of that institutional knowledge into templates so a developer can go from zero to a running QNX program in under 5 minutes.

### 3.1.2 — The Core Value Proposition
The value is not just generating files. Any developer can copy files. The value is that every generated project:
- **Compiles immediately** with `qcc` out of the box — no manual flag tweaking
- **Runs immediately** in QEMU with the included boot script — no manual QEMU configuration
- **Is idiomatic QNX 8.0** — uses `slogger2` instead of `printf`, uses correct ability declarations, uses correct process model
- **Is annotated** — every non-obvious line of generated code has a comment explaining why it is written that way, turning the scaffold output into a learning tool

### 3.1.3 — The Four Template Families
Four fundamentally different types of QNX projects, each with its own template:

| Template | Use Case | Complexity |
|----------|----------|------------|
| `app` | Standalone application, process that starts and runs | Low |
| `resmgr` | Resource manager, appears as a filesystem path, handles open/read/write/close | High |
| `service` | Background service, runs at boot, communicates via pulse/message passing | Medium |
| `port` | Scaffold for porting an existing Linux project to QNX | Medium |

### 3.1.4 — Design Goals
- **Instant gratification** — every generated project must compile and run on its first attempt, with zero manual intervention from the developer
- **Annotated, not minimal** — the generated source is not the smallest possible program; it is the most educational. Every QNX-specific construct is explained.
- **QNX 8.0 idiomatic** — generated code follows QNX 8.0 best practices, not QNX 6.5 patterns that happen to work
- **Opinionated but overridable** — the defaults are well-chosen and work for most cases, but every default can be changed via command-line flags
- **Self-documenting** — the generated README explains what was generated, what it does, how to build it, how to run it, and what to try next

### 3.1.5 — Template Engine Choice: Tera
- Tera is a Rust-native template engine modeled after Jinja2 (the Python template engine used by Ansible, Flask, etc.)
- Templates use `{{ variable }}` for substitution, `{% if %}` for conditionals, `{% for %}` for loops
- Templates are stored as text files in the `templates/` directory — they are human-readable and editable
- Template variables are populated from a context object built from the user's command-line arguments and configuration
- Why Tera over alternatives: Rust-native (no subprocess needed), Jinja2-compatible (familiar to most developers), supports template inheritance (share common boilerplate across template families), well-maintained

---

## PHASE 3.2 — Command Interface Design

### 3.2.1 — The `scaffold` Command Structure
The command has this form:
```
foundry scaffold <template> <project-name> [options]
```

Where:
- `<template>` is one of: `app`, `resmgr`, `service`, `port`
- `<project-name>` is the name of the project to create (becomes the directory name and the binary name)
- Options modify the generated output

### 3.2.2 — Universal Options (apply to all templates)
- `--author <name>` — author name for copyright headers and README (defaults to git config user.name, then to system username)
- `--arch <arch>` — target architecture: `x86_64`, `aarch64`, or `both` (default: from foundry config, usually `x86_64` for new users)
- `--output <dir>` — where to create the project directory (default: current working directory)
- `--no-git` — do not initialize a git repository in the generated project (default: auto-init if git is available)
- `--no-readme` — skip README generation (for experienced users who don't need it)
- `--build-system <cmake|make>` — which build system to generate (default: `cmake` for all except `port` which defaults to whatever the upstream uses)

### 3.2.3 — Template-Specific Options

**For `app`:**
- `--with-slogger2` — include slogger2 logging setup (default: yes — always include it, this is an opt-out)
- `--with-signals` — include POSIX signal handling boilerplate
- `--with-args` — include command-line argument parsing boilerplate

**For `resmgr`:**
- `--device-path <path>` — the filesystem path where the resource manager will mount (default: `/dev/<project-name>`)
- `--with-attr` — include attribute store (per-open state management)
- `--with-notify` — include ionotify support (for clients that want change notifications)

**For `service`:**
- `--channel-name <name>` — the QNX channel name to attach to (default: project name)
- `--with-pulse` — include pulse message handling (default: yes)
- `--with-timer` — include periodic timer boilerplate

**For `port`:**
- `--source-url <url>` — the URL of the upstream repository being ported (optional — just documents the upstream source in the README)
- `--upstream-build-system <cmake|autotools|meson|make>` — the build system of the upstream project

### 3.2.4 — Project Name Validation
Before creating anything, validate the project name:
- Must be non-empty
- Must start with a letter or underscore (not a digit)
- Must contain only letters, digits, underscores, and hyphens
- Must not be a reserved word (C keywords, QNX reserved names like `procnto`, `io-sock`)
- Must not already exist as a directory in the output location (prompt user: overwrite? abort? use different name?)
- Maximum length: 64 characters (QNX filesystem and process name limits)
- If invalid: explain the exact rule that was violated and suggest a corrected version

---

## PHASE 3.3 — Template Context System

### 3.3.1 — What the Template Context Is
The template context is the complete set of variables that get substituted into every template. It is built once from user inputs and configuration, then passed to the Tera template engine for rendering all files in the template family.

### 3.3.2 — Universal Context Variables (available in all templates)
These variables are populated for every scaffold invocation regardless of template type:

**Project Identity:**
- `project_name` — the name as provided by the user
- `project_name_upper` — uppercase version for C preprocessor macros (e.g., `MY_APP`)
- `project_name_snake` — snake_case version (e.g., `my_app`)
- `project_name_camel` — CamelCase version (e.g., `MyApp`)
- `binary_name` — what the compiled binary will be called (usually same as project name)
- `author_name` — from `--author` flag or git config
- `year` — current year (for copyright headers)
- `date` — current date in ISO-8601 format (for README)

**QNX SDP Context:**
- `qnx_sdp_version` — detected SDP version (from doctor's detection logic, reused here)
- `target_arch` — `x86_64`, `aarch64`, or both
- `qnx_target_path` — the value of `$QNX_TARGET`
- `qnx_host_path` — the value of `$QNX_HOST`

**Build System Context:**
- `build_system` — `cmake` or `make`
- `cmake_minimum_version` — the minimum CMake version to declare (3.21 for QNX support)
- `c_standard` — C standard to use (default: `C11`)
- `cpp_standard` — C++ standard to use (default: `C++17`)

**QEMU Context:**
- `qemu_binary` — the QEMU binary to use (`qemu-system-x86_64` or `qemu-system-aarch64`)
- `qemu_arch_flags` — the architecture-specific QEMU flags
- `qemu_ssh_port` — the port to use for SSH forwarding (default: 2222)
- `qemu_memory_mb` — RAM to give the QEMU instance (default: 2048)

**Foundry Context:**
- `foundry_version` — the version of QNX Foundry that generated this project
- `foundry_scaffold_command` — the exact command that was run (for documentation)

### 3.3.3 — Template-Specific Context Variables

**For `app` only:**
- `with_slogger2` — boolean, whether to include slogger2 setup
- `with_signals` — boolean, whether to include signal handling
- `with_args` — boolean, whether to include argument parsing

**For `resmgr` only:**
- `device_path` — the filesystem mount point
- `resmgr_flags` — QNX resource manager flags to use at initialization
- `with_attr` — boolean for attribute store inclusion
- `with_notify` — boolean for ionotify inclusion
- `io_funcs` — list of I/O functions to generate handlers for (always: open, close, read, write; optional: lseek, stat, devctl)

**For `service` only:**
- `channel_name` — QNX channel name
- `with_pulse` — boolean for pulse handling
- `with_timer` — boolean for periodic timer
- `pulse_codes` — list of pulse code definitions to generate

**For `port` only:**
- `source_url` — upstream repository URL
- `upstream_build_system` — detected or specified upstream build system
- `porting_notes_placeholder` — instructional text for the porting notes section

### 3.3.4 — Context Build Algorithm
When the user runs a scaffold command:

1. Start with the base defaults for all universal variables
2. Load from foundry config (fills in QNX paths, default arch, default author)
3. Apply command-line arguments (override anything the user specified explicitly)
4. Run detection: detect SDP version, detect QEMU binary locations
5. Compute derived values: `project_name_upper`, `project_name_snake`, `project_name_camel` from `project_name` using transformation algorithms
6. Validate the complete context: check that all required variables are populated and valid
7. If any required variable is missing and cannot be defaulted: prompt the user interactively (if in a terminal) or fail with a clear error (if in a CI pipeline)
8. Return the finalized context object

### 3.3.5 — Name Transformation Algorithms
Several derived name variables are computed automatically:

**`project_name_upper` algorithm:**
- Replace all hyphens and spaces with underscores
- Convert all characters to uppercase
- Example: `my-cool-app` → `MY_COOL_APP`

**`project_name_snake` algorithm:**
- Replace all hyphens and spaces with underscores
- Convert all characters to lowercase
- Example: `MyCoolApp` → `my_cool_app`, `my-cool-app` → `my_cool_app`

**`project_name_camel` algorithm:**
- Split on hyphens, underscores, and spaces
- Capitalize the first letter of each word
- Join without separators
- Example: `my-cool-app` → `MyCoolApp`

**`binary_name` algorithm:**
- Same as `project_name` but with hyphens replaced by underscores
- Reason: some QNX utilities are picky about binary names with hyphens

---

## PHASE 3.4 — Template Family 1: `app` (Basic QNX Application)

### 3.4.1 — What This Template Generates
A complete, buildable, runnable standalone QNX 8.0 application. This is the QNX equivalent of `cargo new` or `create-react-app`. It demonstrates the minimum correct structure for a QNX process.

### 3.4.2 — What "Correct Structure" Means for a QNX App
A correct QNX 8.0 application is different from a Linux application in these ways:
- Uses `slogger2` for logging instead of `printf` to stdout (QNX processes typically have no terminal attached)
- Declares a `usage` message embedded in the binary using QNX conventions
- Handles `SIGTERM` and `SIGINT` gracefully (QNX process manager sends these on shutdown)
- Returns a meaningful exit code (QNX startup scripts check exit codes)
- Uses `slog2_open_buffer()` to initialize slogger2 before any logging
- Has a main function that returns `EXIT_SUCCESS` or `EXIT_FAILURE` from `<stdlib.h>` (not raw integers)

### 3.4.3 — Generated Project Contents
The template generates these artifacts (described by purpose, not name):

**Main source file:**
- `main()` function with proper QNX structure
- `slogger2` initialization block (buffer allocation, severity level setup)
- Conditional `SIGTERM`/`SIGINT` handler (if `--with-signals` was specified)
- Conditional command-line argument parsing block (if `--with-args` was specified)
- Main logic placeholder with an explanatory comment
- Graceful shutdown sequence (close slogger2 buffer, free resources)
- Every QNX-specific construct is annotated with a comment explaining what it does and why

**CMake build configuration (if `--build-system cmake`):**
- Minimum CMake version declaration (3.21 — minimum for QNX support)
- Project declaration with version
- C standard enforcement
- QNX toolchain file inclusion (with an explanatory comment about why a toolchain file is needed for cross-compilation)
- Target definition (the binary)
- QNX-specific compile definitions (`_QNX_SOURCE`, `__QNX__`)
- Correct library linking: `socket` explicitly, no `pthread`/`rt`/`dl`
- Install rules

**QNX CMake toolchain file:**
- Sets `CMAKE_SYSTEM_NAME` to `QNX`
- Sets `CMAKE_SYSTEM_PROCESSOR` to the target arch
- Points `CMAKE_C_COMPILER` to `qcc`
- Points `CMAKE_CXX_COMPILER` to `q++`
- Sets the sysroot to `$QNX_TARGET/<arch>/`
- Disables compiler detection caching (QNX requires this)
- Sets QNX-specific compile flags
- This file is the most valuable single artifact in the template — it is what most QNX developers struggle to write correctly

**Makefile (if `--build-system make`):**
- Variables for `QCC`, `QFLAGS`, `TARGET`
- All-target, clean-target, install-target
- Architecture-specific output directories
- Correct dependency tracking

**QEMU boot script:**
- Detects the architecture and selects the correct QEMU binary
- Constructs the full QEMU command with all required QNX-specific flags
- Enables SSH port forwarding with the configured port
- Runs in the background (not blocking the terminal)
- Writes the QEMU PID to a file so the companion stop script can kill it
- Companion stop script: reads PID file and gracefully stops QEMU

**README:**
- Project name and one-line description
- Prerequisites section (links to `foundry doctor`)
- Build instructions (how to compile for x86_64 and aarch64)
- Run instructions (how to boot QEMU, deploy the binary, run it)
- What the generated code demonstrates (a QNX learning guide)
- Suggested next steps (links to relevant QNX documentation)
- How this project was generated (the exact foundry command used)

**`.gitignore`:**
- Ignores build artifacts for both CMake and Make
- Ignores QEMU state files
- Ignores compiled binaries

### 3.4.4 — The slogger2 Integration Pattern
Every generated app uses slogger2 instead of printf. The pattern that is generated:

**Initialization phase:** Open a slogger2 buffer with the application name and a verbosity level that respects a command-line flag (`-v` for verbose). Set the buffer size appropriate for an embedded application (not too large — this is a resource-constrained environment).

**Logging macros:** Define convenience macros that wrap `slog2f()` with the buffer handle and appropriate severity levels. These macros make the actual logging calls look clean and familiar.

**Shutdown phase:** Flush and close the slogger2 buffer in the cleanup path. This ensures log messages are not lost if the process crashes or is killed.

**Why this matters for the template:** Developers who use `printf` in QNX won't see output if the process has no controlling terminal (which is true for services, resource managers, and processes started by the QNX startup script). slogger2 messages go to the system log and can be read with `slog2info` from any terminal. Teaching this correct pattern from the first scaffold is a key educational goal.

---

## PHASE 3.5 — Template Family 2: `resmgr` (Resource Manager)

### 3.5.1 — Why This Is the Most Complex Template
Resource managers are the most QNX-specific programming concept in the entire platform. They are how QNX implements device drivers and virtual filesystems — by creating processes that appear as entries in the filesystem namespace and handle POSIX I/O calls (open, read, write, close, stat, etc.). There is no equivalent in Linux. They are also notoriously difficult to implement correctly — the QNX resmgr framework has many moving parts and the documentation is sparse.

A correct, buildable resmgr scaffold is one of the highest-value things this tool can provide for the QNX ecosystem. This is exactly the kind of thing judges who know QNX will immediately recognize as impressive.

### 3.5.2 — What a Resource Manager Is (For Context)
When a process creates a QNX resource manager:
1. It allocates an I/O message dispatch structure
2. It attaches a pathname to the QNX pathname space (the equivalent of mounting something)
3. It registers handler functions for each POSIX operation (open, close, read, write, stat, devctl)
4. It enters an event loop waiting for client messages
5. When a client calls `open("/dev/mydevice")`, the kernel routes that call to the resource manager's open handler
6. The resource manager processes the call and replies with the result

This is the entire QNX driver model for character devices, block devices, network interfaces, and virtual filesystems.

### 3.5.3 — Generated Project Contents

**Main source file (more complex than app):**

The main source is structured in clearly separated sections:

*Section 1 — Global state and type definitions:*
- The device attribute structure (per-device state, shared by all opens)
- The open context structure (per-open state, unique to each client open)
- Global resource manager handle

*Section 2 — I/O Handler Functions:*
Generated for each of the following POSIX operations, each with the correct QNX handler signature and a minimal but correct implementation:
- `io_open` — called when a client opens the device path; allocates per-open context; validates permissions; returns the open context
- `io_close_ocb` — called when a client closes; frees per-open context; performs cleanup
- `io_read` — called when a client reads; copies data to the client's buffer; advances the read offset; uses `_IO_SET_READ_NBYTES()` to tell the framework how many bytes were returned
- `io_write` — called when a client writes; copies data from the client's buffer; uses `_IO_SET_WRITE_NBYTES()` to acknowledge bytes consumed
- `io_devctl` — called when a client calls `devctl()`; handles device-specific control operations; returns `ENOTSUP` for unimplemented commands (the correct behavior, not `EINVAL`)
- `io_stat` (optional, if `--with-attr`) — returns device metadata; fills in a `struct stat` correctly for a character device

*Section 3 — Initialization:*
- `dispatch_create()` — creates the message dispatch structure
- `resmgr_attr_init()` — initializes resource manager attributes with correct thread pool settings
- `iofunc_attr_init()` — initializes per-device attribute structure with correct device type, permissions, and ownership
- `resmgr_attach()` — attaches the resource manager to the specified pathname in the QNX namespace
- `dispatch_context_alloc()` — allocates dispatch context for the event loop
- Error handling for each initialization step (each can fail independently)

*Section 4 — Event Loop:*
- `dispatch_block()` — blocks waiting for the next message
- `dispatch_handler()` — dispatches the message to the correct I/O handler
- Signal handling for clean shutdown (detach from namespace, free resources)

*Section 5 — Cleanup:*
- `resmgr_detach()` — removes the device from the namespace
- `dispatch_destroy()` — frees the dispatch structure

**Attribute store (if `--with-attr`):**
- A second source unit dedicated to attribute management
- The attribute structure stores device state that persists across opens
- Implements per-attribute locking using QNX's `iofunc_lock_ocb()` model
- This is the correct QNX pattern for maintaining shared mutable state in a resource manager

**ionotify support (if `--with-notify`):**
- Implements `io_notify` handler
- Uses `iofunc_notify()` for the standard notification infrastructure
- Tracks which clients have requested notifications and of what type
- Triggers notifications correctly when device state changes

### 3.5.4 — The Correct QNX Resmgr Initialization Sequence
This is the most critical correctness element of the entire resmgr template. The initialization sequence has a specific required order that is not obvious from documentation:

**Step 1:** Create dispatch handle
**Step 2:** Initialize I/O function table (connect funcs and I/O funcs separately)
**Step 3:** Populate I/O function table with handler pointers (override defaults where needed; for operations not overridden, the default QNX implementations handle them correctly)
**Step 4:** Initialize attribute structure (this sets the device type — `S_IFCHR` for character device — and the POSIX permission bits)
**Step 5:** Call `resmgr_attach()` with both the connect function table and I/O function table
**Step 6:** Allocate dispatch context (must come AFTER attach, not before)
**Step 7:** Enter the dispatch loop

The common mistake that new developers make (and that breaks everything) is calling `dispatch_context_alloc()` before `resmgr_attach()`. The generated template has a comment at each step explaining why the order matters.

### 3.5.5 — Device Path Configuration
The `--device-path` flag specifies where the resource manager mounts. The default is `/dev/<project-name>`. The generated code documents:
- The device path is a command-line argument at runtime (not hardcoded) so the same binary can mount at different paths
- The path must start with `/dev/` for character devices following QNX conventions
- Multiple instances of the same resource manager can run simultaneously at different paths

---

## PHASE 3.6 — Template Family 3: `service` (Background Service)

### 3.6.1 — What a QNX Background Service Is
A QNX background service is a process that:
- Starts automatically at boot time (via the QNX image buildfile startup sequence)
- Runs indefinitely in the background
- Communicates with other processes via QNX native IPC (message passing and pulses)
- Does NOT appear in the filesystem namespace (unlike a resource manager)
- Handles both request-response interactions (messages) and one-way notifications (pulses)

This is the QNX equivalent of a Linux systemd service, but using QNX's native IPC model instead of D-Bus or sockets.

### 3.6.2 — QNX IPC Model: Messages vs Pulses
The generated service template demonstrates both IPC primitives:

**Messages:** Synchronous request-response. A client sends a message and blocks until the service replies. The service receives the message, processes it, and sends a reply. This is the fundamental QNX IPC building block.

**Pulses:** Asynchronous one-way signals. A client sends a pulse and immediately continues without waiting. The service receives the pulse in its event loop. Used for notifications, timer events, and signals. A pulse carries a code (8-bit integer) and a value (32-bit integer).

### 3.6.3 — Generated Project Contents

**Main source file:**

*Section 1 — IPC Setup:*
- `ChannelCreate()` — creates a QNX channel (the listening endpoint)
- Attaches the channel to a path in the QNX nameserver using `name_attach()` (how clients find the service)
- Sets channel flags correctly (pulse delivery policy, etc.)

*Section 2 — Message Type Definitions:*
- Defines the message header structure (all QNX messages must start with a `uint16_t type` and `uint16_t subtype`)
- Defines application-specific message structures for each operation the service supports
- Defines response structures
- Defines pulse code constants (using the user-defined channel name as a namespace prefix to avoid conflicts)

*Section 3 — Message Handlers:*
- One handler function per message type (generated with placeholder logic)
- Each handler has the correct signature: takes the message payload, returns a response
- Error handling: unrecognized message types reply with `ENOSYS` (the correct code for "operation not supported")

*Section 4 — Pulse Handlers (if `--with-pulse`):*
- `SIGTERM` pulse handler (QNX converts process signals to pulses in the channel model)
- Timer pulse handler (if `--with-timer`)
- Application-defined pulse handler placeholder

*Section 5 — Timer Setup (if `--with-timer`):*
- `timer_create()` with pulse delivery (the correct QNX way to do periodic work in a service)
- `timer_settime()` to configure the interval
- Cleanup in the shutdown path

*Section 6 — Main Event Loop:*
- `MsgReceive()` — blocks waiting for the next message or pulse
- Dispatch: check if received item is a message or a pulse (via the message header type field)
- Route to appropriate handler
- For messages: call `MsgReply()` or `MsgError()` after handler returns
- For pulses: call handler, no reply needed
- Loop until shutdown flag is set

*Section 7 — Graceful Shutdown:*
- Sets a shutdown flag when `SIGTERM` pulse is received
- Detaches from nameserver (`name_detach()`)
- Destroys the channel (`ChannelDestroy()`)
- Logs shutdown via slogger2

### 3.6.4 — The Client Example
The service template also generates a minimal client program in a separate subdirectory. This client:
- Looks up the service using `name_open()` (how QNX clients find named services)
- Sends a sample message
- Receives and prints the response
- Closes the connection with `name_close()`

**Why include a client:** Without a working client, the developer has no way to test the service. The client makes the template immediately interactive and demonstrable.

### 3.6.5 — Buildfile Snippet for Autostart
The service template also generates a snippet (not a full buildfile — a code comment with the relevant section) showing how to add the service to the QNX image buildfile so it starts automatically at boot. This is the bridge between the generated service and the `foundry analyze` buildfile linter — the same buildfile format.

---

## PHASE 3.7 — Template Family 4: `port` (Linux-to-QNX Porting Scaffold)

### 3.7.1 — What This Template Is For
This template creates the scaffolding for manually porting a Linux C/C++ project to QNX 8.0. It is different from `foundry port` (the automated porter) — where `foundry port` does the work automatically, the `port` template sets up the structure for a developer to do the porting work manually with the best possible starting point.

**When would someone use this instead of `foundry port`?**
- The project is too complex for automated patching (uses many Linux-specific frameworks)
- The developer wants full control over how the porting is done
- The project is already partially ported and needs scaffolding for the remaining work
- The developer is learning QNX and wants to do the porting by hand to understand it

### 3.7.2 — Generated Project Contents

**QNX CMake Toolchain File:**
The most carefully crafted artifact in this template. A complete, correct CMake toolchain file for QNX 8.0 cross-compilation. This is the single file that most QNX porting attempts fail to get right.

The toolchain file includes:
- `CMAKE_SYSTEM_NAME QNX` — signals to CMake that it is building for QNX
- Correct compiler paths pointing to `qcc` and `q++`
- Sysroot configuration pointing to `$QNX_TARGET`
- Target tuple setup for the selected architecture
- Disabling of CMake's compiler feature detection cache (required for QNX — the cache gets confused by qcc)
- Correct `CMAKE_FIND_ROOT_PATH` mode settings (find headers and libraries in the QNX sysroot, not the host)
- Flags to suppress warnings about unknown QNX-specific compiler flags (reduces noise during porting)
- Correct C and C++ standard flags for qcc (different syntax than GCC)

**Porting Notes Document:**
A structured Markdown document that serves as a porting workbook:
- Project name and upstream URL (from `--source-url`)
- Porting status table (a checklist of common porting tasks)
- Known issues section (pre-populated with common issues for the detected upstream build system)
- Build system notes (specific guidance for the upstream build system type)
- QNX-specific API replacements reference (a quick-reference table of common Linux→QNX API mappings)
- Testing notes section
- Upstream PR tracking section

**Build System Integration:**

For CMake upstreams:
- A wrapper `CMakeLists.txt` that includes the upstream's CMakeLists.txt and applies QNX-specific overrides
- Instructions for passing the toolchain file to the upstream's CMake

For Autotools upstreams:
- A configure invocation script with the correct cross-compilation flags (`--host`, `--build`, `CC=qcc`, etc.)
- Environment variable setup script

For Meson upstreams:
- A Meson cross-compilation file for QNX
- Meson requires a different format than CMake for cross-compilation definitions

For Make upstreams:
- A variable override file that can be included in the upstream Makefile
- Correct `CC`, `CXX`, `AR`, `STRIP` variable assignments

**libqnxcompat Integration:**
- Instructions and scaffolding for linking against `libqnxcompat` (the compatibility library from Phase 4)
- Include path setup
- Link flag setup
- Decision guide: when to use libqnxcompat shims vs when to patch the source directly

**QEMU Build-and-Test Script:**
A script that:
1. Runs the build with the QNX toolchain
2. If build succeeds, boots QEMU (or uses an existing instance)
3. Copies the compiled binary to QEMU via SCP
4. Runs the binary and captures output
5. Reports pass/fail
This script is the bridge between the port scaffold and the porting validation workflow.

### 3.7.3 — The Porting Status Checklist
The generated porting notes document includes a pre-populated status checklist based on the upstream build system. The checklist items are derived from the 37-rule database — each rule that might apply is listed as a checkbox. This turns the porting notes into a systematic tracking document rather than freeform notes.

For each potential issue:
- What to look for (the error pattern)
- Where it typically appears (which files or build stages)
- The recommended fix
- Status checkbox (TODO / IN PROGRESS / DONE / N/A)

---

## PHASE 3.8 — The Scaffold Engine Algorithm

### 3.8.1 — End-to-End Scaffold Execution Flow
When `foundry scaffold <template> <project-name>` is run:

**Step 1 — Input Validation:**
1. Validate the template name is one of the four valid values; if not, show the list of valid templates with descriptions
2. Validate the project name against all rules (see Section 3.2.4)
3. Validate the output directory exists and is writable
4. Check that the target directory (`<output>/<project-name>`) does not already exist; if it does, ask the user what to do

**Step 2 — Environment Checks:**
1. Run a lightweight subset of the doctor checks (just the essential ones: QNX SDP present, qcc accessible, QEMU present)
2. If a critical check fails, offer to continue anyway (the scaffold can be generated even if the environment is incomplete — the developer can fix the environment and build later)
3. This is not a full doctor run — it is a quick sanity check

**Step 3 — Context Building:**
1. Gather all inputs (command-line args, config file, environment)
2. Run the name transformation algorithms (upper, snake, camel)
3. Detect QNX SDP version for the context
4. Detect QEMU binary paths for the boot scripts
5. Run any template-specific context building (device path for resmgr, channel name for service)
6. Validate the complete context

**Step 4 — Directory Creation:**
1. Create the project root directory: `<output>/<project-name>/`
2. Create all subdirectories needed by the template (source dir, build dir placeholder, scripts dir, docs dir)
3. If any directory creation fails (permissions issue, disk full): report the failure, do not leave a partial directory structure — clean up and exit

**Step 5 — Template Rendering:**
1. Load the template family from the `templates/` directory
2. For each template file in the family:
   a. Render the template with the context using Tera
   b. Apply any post-render transformations (e.g., Unix line endings, trailing newline)
   c. Determine the output file path (some template files have their names generated from context variables — e.g., the main source file is named after the project)
   d. Write the rendered content to the output path
3. If any template rendering fails (bad template syntax, missing variable): report the specific template and variable that failed; this is a foundry bug, not a user error — give a clear message asking them to file an issue

**Step 6 — Post-Generation Steps:**
1. Set executable permissions on script files (the QEMU boot/stop scripts must be executable)
2. If `--no-git` was not specified: initialize a git repository in the generated project directory, stage all generated files, make an initial commit with message "chore: initial scaffold via foundry"
3. Run a quick build test: attempt to compile the generated project (this is optional but powerful — it confirms the template actually works in the current environment)

**Step 7 — Success Output:**
Print a structured success summary:
- What was generated: list each artifact with its type (source, build config, script, docs)
- What to do next: numbered list of the exact commands to run (cd into the directory, run the build, run the QEMU boot script, deploy and run)
- Where to find help: link to the relevant section of the documentation

### 3.8.2 — Build Test Algorithm (Step 6 Optional Compile)
After generating the project, run a compile to verify the template produces buildable code:

1. Run the build command for the generated project (cmake + make, or just make)
2. Capture output
3. If build succeeds: add a ✅ "Generated project compiles successfully" line to the output
4. If build fails: show the build output and a warning "Template generated but compile failed — this may indicate an environment issue. Run `foundry doctor` to check your setup." (The scaffold is still usable — the user may be able to fix the issue.)
5. Clean up build artifacts after the test (do not leave a dirty generated directory)

This build test is the highest-value quality gate in the entire scaffold pipeline — it ensures the user gets a working project, not just generated files.

---

## PHASE 3.9 — Template Versioning & Maintenance

### 3.9.1 — Template Version Tracking
Every generated project records which version of the QNX Foundry templates was used to generate it. This is stored as a comment in the generated README and as a metadata file in the project directory.

**Why this matters:** As QNX 8.0 evolves and as the template improves, users may want to know if their scaffolded project is based on outdated templates. The version record makes this answerable.

### 3.9.2 — Template File Organization
Templates are organized in the `templates/` directory by family, then by build system variant:
- Each template family has its own subdirectory
- Within a family, there are build-system-specific variants (CMake vs Make)
- Shared content (content that is identical across all templates) lives in a `common/` subdirectory and is included by other templates via Tera's template inheritance feature
- This avoids duplication — the QEMU boot script logic, for example, is the same for all four template families and lives in `common/`

### 3.9.3 — Adding New Templates (Future Extensibility)
Document the process for adding a new template so the community can contribute:
- Create a new subdirectory in `templates/`
- Add the template files using Tera syntax
- Register the new template name in the template registry
- Add template-specific context variables if needed
- Add validation for any new command-line flags
- Write a test that generates the template and verifies it compiles

---

## PHASE 3.10 — Interactive Mode

### 3.10.1 — When Interactive Mode Triggers
If `foundry scaffold` is run without a template name or project name (just `foundry scaffold`), it enters interactive mode — a guided wizard that walks the user through the choices.

### 3.10.2 — Interactive Mode Flow

**Step 1 — Template Selection:**
Show a numbered menu of the four templates with one-line descriptions:
```
Which type of QNX project do you want to create?

  1. app      — Standalone application (start here if you are new to QNX)
  2. resmgr   — Resource manager (device driver / virtual filesystem)
  3. service  — Background service with IPC message passing
  4. port     — Scaffold for porting a Linux project to QNX

Enter a number (1-4):
```

**Step 2 — Project Name:**
Prompt for the project name with real-time validation. As the user types, show whether the name is valid or not. Display the derived names (upper, snake, camel) so the user can confirm they look right.

**Step 3 — Architecture:**
```
Target architecture:
  1. x86_64 (most common for development and QEMU)
  2. aarch64 (ARM, common for embedded targets)
  3. both

Enter a number (1-3) [default: 1]:
```

**Step 4 — Template-Specific Questions:**
Ask the template-specific questions (device path for resmgr, channel name for service, etc.) one at a time with defaults shown.

**Step 5 — Summary and Confirm:**
Before generating anything, show a complete summary of what will be generated:
```
Ready to generate:

  Template:      resmgr
  Project name:  my-driver
  Device path:   /dev/my-driver
  Architecture:  x86_64
  Build system:  CMake
  Output:        /home/user/projects/my-driver/

  Files to be created:
  - Main source (resource manager with open/close/read/write handlers)
  - CMake build configuration
  - QNX toolchain file
  - QEMU boot script
  - README

Proceed? [Y/n]:
```

This confirmation step prevents accidents and shows the user exactly what will happen before it happens.

---

## PHASE 3.11 — Phase 3 Definition of Done

### How to know Phase 3 is complete and you are ready to move to Phase 4:

**Template correctness:**
- ✅ `foundry scaffold app myapp` generates a project that compiles with `qcc` for x86_64 with zero errors
- ✅ `foundry scaffold app myapp --arch aarch64` compiles for aarch64 with zero errors
- ✅ `foundry scaffold resmgr mydriver` generates a resource manager that compiles and mounts at `/dev/mydriver` on a running QNX instance
- ✅ `foundry scaffold service mysvc` generates a service that compiles, starts, and receives messages from the generated client
- ✅ `foundry scaffold port myport` generates a porting scaffold with a working toolchain file

**Input validation:**
- ✅ Invalid project names are rejected with clear messages and suggestions
- ✅ Existing directory conflict is handled gracefully (prompt to overwrite, abort, or rename)
- ✅ Unknown template names show the list of valid templates

**Context system:**
- ✅ All name transformations (upper, snake, camel) are correct for hyphenated, underscored, and mixed-case inputs
- ✅ Template variables are correctly substituted in all files
- ✅ Author name, year, date are correctly populated

**Post-generation:**
- ✅ Script files are executable
- ✅ Git repository is initialized with an initial commit (when git is available)
- ✅ Build test correctly reports success/failure after generation
- ✅ Success output shows the exact commands to run next

**Interactive mode:**
- ✅ Running `foundry scaffold` with no arguments enters interactive mode
- ✅ All 4 templates are selectable and generate correctly from interactive mode
- ✅ Summary/confirm step shows accurate information before generating

**Output quality:**
- ✅ All generated source files have annotated comments on every QNX-specific construct
- ✅ All generated READMEs are complete (prerequisites, build, run, next steps)
- ✅ The resmgr initialization sequence is in the correct order with comments explaining why
- ✅ The service template includes both the service and the client program

> **Once all checks above are green, Phase 3 is done. Two user-facing features are complete. Move to Phase 4 — `libqnxcompat`.**