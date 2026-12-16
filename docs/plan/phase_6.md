# Phase 6 — `foundry migrate` (QNX 7.x → 8.0 Migration Scanner)

---

## Purpose & Strategic Position

`foundry migrate` answers the single most urgent question every existing QNX developer faces the moment they open an SDP 8.0 release note: *"How broken is my codebase, and exactly what do I have to change?"* The documented reality of QNX 8.0 is unambiguous — binaries from earlier QNX versions do not run, the entire networking stack was replaced, shared IRQ semantics changed, QNET was removed entirely, the system logger was replaced, and the PCI driver model was rewritten. Without a scanner, a developer must audit their entire codebase manually, file by file, against a migration guide. `foundry migrate` replaces that manual audit with a single command that produces a complete, severity-ranked, location-precise, suggestion-rich migration report in under ten seconds for a typical codebase.

Strategically, this module is one of the strongest contributors to the **Best QNX-specific Tech bonus prize**. It encodes deep knowledge of QNX 8.0 internals — io-sock vs io-pkt, procnto-smp-instr, slogger2 buffer handles, InterruptAttachEvent pulse semantics — that no general-purpose tool can replicate. No other hackathon submission is known to include a structured migration scanner of this kind. It also directly serves the QNX Everywhere audience of 30,000+ non-commercial license holders who may be upgrading legacy projects to SDP 8.0 for the first time.

---

## Sub-Phase 6.0 — Command Interface & Invocation Modes

### Primary Invocation

The command takes one required positional argument: the path to the root of the codebase to scan. This can be a Git repository root, a Cargo or CMake workspace directory, or any arbitrary directory tree. The scanner recursively descends from that root, respecting ignore rules, and returns a report to stdout.

```
foundry migrate <path>
```

### Flags and Options

**`--format [terminal|markdown|html|json]`**
Selects the output format. Terminal is the default and uses ANSI color and emoji. Markdown produces GitHub-flavored output with fenced code blocks, suitable for committing into the repository as `MIGRATION_REPORT.md`. HTML produces a fully self-contained document with inline CSS, collapsible sections per category, and no external dependencies. JSON produces a fully structured machine-readable document for downstream tooling. Multiple formats can be requested simultaneously via repeated flags — non-terminal formats are written to automatically named files while terminal output continues to stdout.

**`--output <path>`**
Writes the primary report to a file at the specified path instead of stdout. When combined with `--format markdown`, this produces a report suitable for direct commit.

**`--severity [breaking|warning|info|all]`**
Filters findings to the specified severity level and above. Default is `all`. When set to `breaking`, only 🔴 BREAKING findings are shown — fast triage mode.

**`--category <name>`**
Restricts scanning to one of the ten named categories. Accepted values: `network`, `interrupt`, `qnet`, `utilities`, `libc`, `procnto`, `logging`, `audio`, `drivers`, `misc`. Can be specified multiple times for multi-category filtering. When omitted, all ten categories are active.

**`--ci`**
Activates CI/CD pipeline mode. Forces JSON output on stdout. Suppresses all decorative terminal output. Returns structured exit codes (defined in Sub-Phase 6.8). When the `CI` environment variable is set (GitHub Actions sets this automatically), emits `::error` and `::warning` annotation lines on stderr so findings appear as inline annotations on pull request diffs.

**`--fix-hints`**
Expands each finding's suggestion section to include a concrete before/after code illustration. These illustrations are drawn deterministically from the pattern database's replacement template — they are not synthesized or generated dynamically. Every suggestion is always correct for the matched pattern.

**`--include-comments`**
By default, pattern matches inside C/C++ comments are suppressed because they almost always represent documentation references rather than actual API usage. This flag enables comment-region matches, displayed with a distinct LOW CONFIDENCE marker.

**`--watch`**
Runs the scanner in continuous mode, re-triggering on every source file change detected within the scan root. After each re-scan, produces a delta report: N findings resolved, M new findings introduced. Maintains a session-start baseline so cumulative progress is visible throughout a migration work session.

**`--checklist`**
After the main findings report, emits a standalone migration checklist — a deduplicated, logically ordered set of action items as Markdown checkboxes — suitable for saving separately and tracking migration progress manually or in a project management tool.

---

## Sub-Phase 6.1 — Codebase Discovery & File Classification

### Traversal Engine

The scanner uses `walkdir` with the `ignore` crate for recursive directory traversal. The `ignore` crate automatically respects `.gitignore`, `.ignore`, and a project-local `.foundryignore` file if present. This means vendor directories, pre-built binaries, generated source, and third-party submodules the developer does not own are excluded from scanning by default, preventing false positives in code that the developer cannot change.

Symlinks are followed once per unique inode to prevent infinite loops in codebases that use symlinked include directories. Binary files (detected by presence of null bytes in the first 512 bytes) are silently skipped.

### File Classification

Every discovered file is classified into one of five categories before any scanning begins. Different categories require different scanner engines and different pattern sets.

**Source files** (.c, .cpp, .cc, .cxx, .C) are eligible for both Engine A (regex) and Engine B (AST tree-sitter). Engine B is authoritative when both engines fire at the same location — it has higher confidence because it has parsed the actual syntax tree.

**Header files** (.h, .hpp, .hh, .H) are eligible for both engines. Special behavior applies to header findings: when a header finding is confirmed, the report annotates it with a count of how many translation units in the scan root include that header (derived from the include graph built during discovery). A single fix in the header resolves all includers simultaneously.

**Build system files** (CMakeLists.txt, files matching `*.cmake`, `Makefile`, `*.mk`, `meson.build`, `configure.ac`, `*.m4`) are processed by Engine A only, using a dedicated build-system-specific pattern set that looks for linker flags, service names, and driver names embedded in build logic.

**QNX buildfiles** (files with `.buildfile` extension, files with `.ifs` extension, and any file detected to contain `[image]` or `[virtual]` section markers in the first 512 bytes) are processed by Engine A with a buildfile-specific pattern set covering service invocations, driver load directives, and syspage configuration entries.

**Script and configuration files** (.sh, .conf, .ini, .yaml, .yml, and `.json` files whose content references QNX-specific keys) are processed by Engine A with low-confidence patterns, primarily catching service names and binary paths in startup scripts.

### Include Graph Construction

During the discovery pass, the scanner builds an include graph covering all source and header files within the scan root. For each source file, it extracts all `#include "..."` directives (not system includes — those are not in the scan root) using a fast regex pass and records the edges. This graph is used in Sub-Phase 6.5 for header-cascade annotation and is also used by the confidence scoring system to adjust findings that appear in heavily-included headers.

### Discovery Statistics

Before scanning begins, the discovery phase records: total file count by category, total line count (via byte-counting with newline detection, faster than a true line counter), and estimated scan duration based on a pre-calibrated throughput model. These figures appear in the report's executive summary.

---

## Sub-Phase 6.2 — Dual-Engine Scanner Architecture

Two independent analysis engines process each applicable file. Their outputs are merged and deduplicated in Sub-Phase 6.5. The two-engine design is deliberate: neither engine is complete on its own. Engine A provides coverage of build files, scripts, and string literals that Engine B cannot parse; Engine B provides context-aware, comment-free, false-positive-resistant detection of actual API usage in source code that regex cannot reliably distinguish.

### Engine A — Pattern Scanner

Engine A applies a database of regex patterns to raw file text. Each pattern in the database specifies:

- **Primary match regex:** The compiled pattern to search for
- **Match scope:** One of `full_file`, `code_region_only`, `string_literal_only`, `comment_region_only`
- **Context-confirmation regex:** An optional secondary pattern that must appear within N lines of the primary match to confirm it. This reduces false positives — for example, the `io-pkt` pattern in a source file is only confirmed if a `system(` call or string interpolation is nearby
- **File category scope:** Which of the five file categories this pattern applies to

Engine A's non-comment region detection uses a single-pass state machine that processes each character in sequence, tracking whether the current position is inside a `/* */` block comment, a `//` line comment, a `"string literal"`, or a `'character literal'`. This runs faster than a full parse while being sufficient for comment-suppression purposes. The state machine handles escaped characters, string continuation, and trigraphs.

All patterns for a given file category are compiled at startup into a combined `RegexSet`, allowing every pattern to be tested against each line in a single scan pass without backtracking repetition across patterns. The `RegexSet` returns the set of matching pattern indices for each line, then per-pattern detail extraction runs only for lines where the index matched.

### Engine B — AST Scanner

Engine B uses tree-sitter with the `tree-sitter-c` and `tree-sitter-cpp` grammars to construct a full concrete syntax tree for each source and header file. The grammar selection is based on file extension.

The key advantage over regex is **syntactic context awareness**:

- A `call_expression` query finds `InterruptAttach(...)` as an actual function call, not as a comment, a string, or a substring of `InterruptAttachCallback`
- A `preproc_include` query finds `#include <sys/slog.h>` as a confirmed preprocessor include directive, not as a commented-out example in documentation
- A `preproc_def` / `preproc_ifdef` query finds `SLOG_DEBUG` as a macro usage in live code, not as a name inside a larger token
- A `type_specifier` query finds `slog_severity_t` as an actual type reference, not as a documentation string

Each AST query returns findings with **node-precise location** (start line, start column, end line, end column) and a **node kind label** (e.g., `call_expression`, `preproc_include`, `identifier`, `initializer_pair`). The node kind label is used downstream to assign confidence and to generate more targeted suggestion text.

Engine B also constructs, for each file, a **preprocessor guard map** — a data structure recording which line ranges fall inside `#ifdef __QNX__`, `#ifndef __QNX__`, `#if defined(__QNX__)`, and `#if 0` blocks. This map is consumed by the confidence scoring system in Sub-Phase 6.6.

In watch mode (Sub-Phase 6.9), Engine B uses tree-sitter's incremental parse API. When a file changes, only the edited region of the syntax tree is re-parsed, bringing re-scan latency for typical edits to under 100ms per file.

---

## Sub-Phase 6.3 — The Ten Migration Categories (Complete Pattern Specifications)

Each category reflects a documented area of breaking change between QNX SDP 7.x and SDP 8.0. Patterns within each category are listed with their detection engine, severity, and the precise suggestion strategy.

---

### Category 1: Networking Stack — io-pkt → io-sock

**Background:** QNX 7.x used `io-pkt` (and its variants `io-pkt-v4`, `io-pkt-v4-hc`, `io-pkt-v6-hc`) as the network stack manager, backed by `devnp-*` driver modules loaded at startup. QNX 8.0 replaces this architecture entirely with `io-sock`, which uses a redesigned driver model, different startup flags, and different internal header paths. Any code, script, or buildfile that names `io-pkt` will not find the binary at runtime; `devnp-*` drivers may not exist or may need remapping.

**NET-001** — `io-pkt` service name reference in buildfiles or scripts. Engine A, buildfile/script scope. 🔴 BREAKING. Replacement: replace with the equivalent `io-sock` invocation. Flag mapping between io-pkt and io-sock is not 1:1; the `-d` driver flag value may also need updating.

**NET-002** — `devnp-*` driver module names in buildfiles or driver configuration. Engine A, buildfile scope. 🔴 BREAKING. Replacement: identify the corresponding io-sock driver for the same hardware. Some devnp drivers were renamed; some were replaced by new implementations. Requires checking the SDP 8.0 BSP documentation for the target hardware.

**NET-003** — `#include` of internal io-pkt headers (headers with path segments matching `netdrvr`, `nw_`, `qusbnet`, or `io-pkt`). Engine B, `preproc_include` query on source and header files. 🔴 BREAKING. Replacement: these internal headers do not exist in SDP 8.0; rewrite the driver against io-sock's driver development interface.

**NET-004** — `io-net` service name (predecessor to io-pkt, present in some QNX 7.0 or earlier codebases that were never fully updated). Engine A, buildfile/script scope. 🔴 BREAKING.

**NET-005** — `npt_*` function prefix (Network Protocol Transport API, the internal interface for io-pkt modules). Engine A + Engine B, source and header scope. 🔴 BREAKING. Replacement: no equivalent shim exists; this indicates a custom network driver that must be rewritten for io-sock.

**NET-006** — `mount` command invocations with `-t io-pkt` or `-t io-net` in scripts or buildfile startup sections. Engine A, script/buildfile scope. 🔴 BREAKING.

**NET-007** — `ifconfig` invocations referencing `en0` through `en9` where the codebase also contains `io-pkt` references (the network interface naming convention changed in some io-sock configurations). Engine A, with context-confirmation requiring co-located `io-pkt` reference. 🟡 WARNING — interface names should be verified against the io-sock configuration for the target BSP.

---

### Category 2: Interrupt API Changes

**Background:** `InterruptAttach()` allowed multiple drivers to share a single IRQ line by running interrupt handler functions in the kernel's fast interrupt path. This was removed in QNX 8.0 because shared IRQs create determinism hazards in real-time systems — the latency of any one handler affects all sharers. The replacement is `InterruptAttachEvent()`, which requires exclusive ownership of the IRQ and delivers a pulse or signal to a waiting thread rather than running code in the interrupt path. This is not a simple rename; the entire interrupt handling pattern must be restructured.

**INT-001** — `InterruptAttach(` function call. Engine B, `call_expression` query. 🔴 BREAKING. Replacement: redesign as `InterruptAttachEvent()` with a `struct sigevent` configured for pulse delivery. The interrupt handler function argument is eliminated; instead, a thread blocks on `MsgReceivePulse()` or `InterruptWait()` and responds when a pulse arrives after each interrupt fires.

**INT-002** — `SIGEV_INTR` used as the event type in a `sigevent` struct initializer, co-located with an `InterruptAttach` finding at file scope. Engine B, `initializer_pair` query + proximity analysis to INT-001 finding. 🔴 BREAKING. This signals that the entire interrupt delivery pattern needs restructuring — not just an API rename — because `SIGEV_INTR` was specifically designed for use with the removed `InterruptAttach()` model.

**INT-003** — `InterruptWait(` paired with `InterruptAttach(` in the same file. Engine B, dual `call_expression` query. 🔴 BREAKING. The semantics of `InterruptWait` changed when `InterruptAttach` was removed; the two must be migrated together.

**INT-004** — `SIGEV_INTR` used in isolation (without an `InterruptAttach` co-location match), which may indicate legacy pulse/interrupt delivery patterns in need of review. Engine B, `identifier` query for the constant. 🟡 WARNING. The pattern exists legitimately in SDP 8.0 but was often used in ways tied to the removed interrupt model.

**INT-005** — `InterruptAttachArray(` function call. Engine B. 🔴 BREAKING. Same rationale as INT-001; the array variant was also removed.

---

### Category 3: QNET Removal

**Background:** QNET was QNX's transparent distributed computing layer, implemented as a network manager module (`npm-qnet`) that exposed remote nodes under `/net/<nodename>/` in the filesystem namespace. Any process could open files, send messages, or invoke resource managers on remote nodes as if they were local. This entire subsystem was removed in QNX 8.0. Code that relies on QNET — including path strings starting with `/net/`, APIs for node management, and node directory operations — will fail silently at runtime because `/net/` simply will not exist.

**QNET-001** — `#include <sys/qnet.h>` or any header with `qnet` as a path component. Engine B, `preproc_include` query. 🔴 BREAKING. Replacement: no equivalent exists in SDP 8.0; distributed communication must be re-implemented using TCP/IP sockets, QNX message passing over a manually established channel, or a middleware layer.

**QNET-002** — Function calls with the `Qnet*` naming prefix. Engine B, `call_expression` query matching identifier prefix. 🔴 BREAKING. These are QNET management API calls with no SDP 8.0 equivalents.

**QNET-003** — String literals containing the `/net/` path prefix pattern (e.g., `"/net/remotenode/dev/ser1"`). Engine A, string-literal scope. 🔴 BREAKING. These paths will silently fail at runtime — `open()` will return `ENOENT` because the `/net/` namespace is not mounted. Replacement: redesign the distributed access pattern using an explicit socket connection or a name-service-based lookup.

**QNET-004** — `ND_LOCAL_NODE`, `nd_alloc`, `nd_free`, `nd_query`, `nd_resolve` identifier usage. Engine B, `identifier` query. 🔴 BREAKING. These are the node descriptor management APIs used to work with remote QNET nodes.

**QNET-005** — `netmgr_*` API function calls (the QNET network manager API). Engine B, `call_expression` query matching `netmgr_` prefix. 🔴 BREAKING. No SDP 8.0 equivalent.

**QNET-006** — `npm-qnet` or `lsm-qnet` module names in buildfiles or startup scripts. Engine A, buildfile/script scope. 🔴 BREAKING. These modules do not exist in SDP 8.0 images.

---

### Category 4: Removed Utilities & Services

**Background:** Several utilities and services present in QNX 7.x were removed or substantially changed in QNX 8.0.

**UTIL-001** — References to `qtalk` as an executable name in scripts, Makefiles, documentation strings, or string literals. Engine A, all file scopes. 🔴 BREAKING for runtime scripts and buildfiles; 🟡 WARNING for documentation strings and comments. `qtalk` was a QNX-native terminal emulator and serial communication tool; it no longer ships with SDP 8.0.

**UTIL-002** — References to `qconn` service or the qconn port number 8000 in configuration, scripts, or hardcoded constants. Engine A. 🟡 WARNING. `qconn` is not reliably available in all SDP 8.0 configurations; SSH-based access is the preferred mechanism.

**UTIL-003** — `devi-*` input driver references in buildfiles. Engine A, buildfile scope. 🔴 BREAKING. The `devi-*` input driver model was replaced; the io-hid subsystem is used instead.

**UTIL-004** — `io-hid` service name used with legacy configuration syntax incompatible with SDP 8.0. Engine A, buildfile/script scope. 🔴 BREAKING where old syntax is detected.

**UTIL-005** — `io-blk` references with legacy startup flags or configuration blocks in buildfiles. Engine A, buildfile scope. 🟡 WARNING. The block I/O service changed startup parameters between SDP versions.

**UTIL-006** — `pidin` command invoked with flags that were removed or changed in SDP 8.0 (`pidin -p` behavior changed). Engine A, script scope. 🟡 WARNING.

---

### Category 5: Library ABI Changes

**Background:** The C library's shared object version changed from `libc.so.5` to `libc.so.6` in QNX 8.0. Any code that hardcodes the library version will fail to find the library. The ELF runtime linker (`ldqnx.so`) path also changed for 64-bit targets. Code that performs runtime dynamic loading using explicit library version strings will fail.

**LIBC-001** — String `libc.so.5` anywhere in source, build files, scripts, or linker scripts. Engine A, all file scopes. 🔴 BREAKING. Replacement: use `libc.so.6` or, better, avoid hardcoding the version and rely on standard linker flags.

**LIBC-002** — `ldqnx.so.2` dynamic linker path (old runtime loader path, changed in SDP 8.0 for 64-bit targets). Engine A, all file scopes. 🔴 BREAKING. The ELF interpreter path embedded in binaries must reference the new linker path, which is controlled by the toolchain; do not hardcode it.

**LIBC-003** — `__LIBC_MINOR__` version comparisons using values ≤ 5 in preprocessor conditionals (indicating code written to target QNX 7.x libc). Engine B, `preproc_if` / `preproc_elif` query. 🟡 WARNING. These compile-time guards may exclude SDP 8.0 from code paths that are actually valid for it.

**LIBC-004** — Explicit `-lc` in linker flags in Makefiles or CMake files. Engine A, build-system scope. 🟡 WARNING. Explicitly linking libc was unnecessary on QNX 7.x and can cause link-order issues with the changed libc on SDP 8.0.

**LIBC-005** — `dlopen("libc.so.5", ...)` or any `dlopen` call with an explicit versioned libc name as the string argument. Engine B, `call_expression` query with string-argument analysis. 🔴 BREAKING. Replacement: use `dlopen(NULL, ...)` to access symbols in the already-loaded libc.

---

### Category 6: Process Manager Changes

**Background:** The standard process manager binary changed from `procnto` to `procnto-smp-instr` in SDP 8.0, reflecting the mandatory SMP support and built-in instrumentation. Single-core configurations are no longer the default. Code or buildfiles that reference the old binary name, or that assume single-processor operation, need updating.

**PROC-001** — `procnto` as a standalone token in buildfiles (the executable name being referenced at startup). Engine A, buildfile scope. 🔴 BREAKING. The binary name is `procnto-smp-instr` in SDP 8.0.

**PROC-002** — `procnto-smp` without the `-instr` suffix. Engine A, buildfile scope. 🟡 WARNING. The instrumented variant is the standard in SDP 8.0; the non-instrumented variant may not be available.

**PROC-003** — `_SYSPAGE_ENTRY()` macro accessing syspage entries that were removed or restructured between SDP 7.x and 8.0. Engine B, macro usage query. 🟡 WARNING. The specific syspage entries accessed need manual verification against the SDP 8.0 syspage reference.

**PROC-004** — `POSIX_SPAWN_SETSCHEDULER` used without `POSIX_SPAWN_SETSIGDEF` in the same `posix_spawnattr_setflags()` call context. Engine B, proximity analysis of `call_expression` nodes. 🟡 WARNING. The interaction between these flags changed in SDP 8.0 and can produce unexpected scheduler behavior.

**PROC-005** — `sysconf(_SC_NPROCESSORS_ONLN)` return value compared via equality with the integer literal `1`. Engine B, `binary_expression` query. 🟢 INFO. This pattern indicates a single-CPU assumption that should be reviewed in an SMP environment.

**PROC-006** — Hard-coded CPU affinity masks as integer literals in `ThreadCtl(_NTO_TCTL_RUNMASK, ...)` calls where the mask assumes fewer than 4 CPUs. Engine B, `call_expression` with argument value analysis. 🟢 INFO. SMP configurations in SDP 8.0 commonly have 4 or more CPUs; bitmask literals may need widening.

---

### Category 7: Logging — slogger1 → slogger2

**Background:** QNX's original system logger (`slogger`) used a simple API: `slogf()` with a facility code and a severity constant from `<sys/slog.h>`. `slogger2`, introduced in QNX 7.0 and made exclusive in QNX 8.0, requires callers to first register a named buffer set via `slog2_register()`, receiving buffer handles that are subsequently passed to every logging call. The header, constants, function names, severity values, and registration model are entirely different. `slogger` (the binary) does not exist in SDP 8.0 images.

**LOG-001** — `#include <sys/slog.h>`. Engine B, `preproc_include` query. 🔴 BREAKING. The header does not exist in SDP 8.0. Replacement: `#include <sys/slog2.h>`.

**LOG-002** — `slogf(` function call. Engine B, `call_expression`. 🔴 BREAKING. Replacement: register a buffer via `slog2_register()` then use `slog2f()` with the buffer handle.

**LOG-003** — `openlog(` / `syslog(` / `closelog()` POSIX syslog API calls. Engine B, `call_expression`. 🟡 WARNING. These calls routed through slogger1 on QNX 7.x; routing behavior in SDP 8.0 changed and messages may not appear in `slog2info` output.

**LOG-004** — `SLOG_DEBUG`, `SLOG_INFO`, `SLOG_WARNING`, `SLOG_ERROR`, `SLOG_CRITICAL` constants (the slogger1 severity constants). Engine B, `identifier` query. 🔴 BREAKING. These constants are not defined in SDP 8.0 headers. Replacement: `SLOG2_DEBUG`, `SLOG2_INFO`, `SLOG2_WARNING`, `SLOG2_ERROR`, `SLOG2_CRITICAL` — with different numeric values, so direct integer substitution is incorrect.

**LOG-005** — `slog_init(` or `slog_set_verbose(` function calls. Engine B, `call_expression`. 🔴 BREAKING. No slogger2 equivalent exists for these initialization functions; slogger2 uses `slog2_register()` with a buffer configuration structure instead.

**LOG-006** — `slogger` as a service name in buildfiles or startup scripts. Engine A, buildfile/script scope. 🔴 BREAKING. The slogger binary is absent from SDP 8.0. Replace with `slogger2` in buildfiles, noting that the buffer configuration syntax is also different.

**LOG-007** — `_SLOG_SETCODE(` macro usage. Engine B, `call_expression` / macro expansion. 🔴 BREAKING. slogger2 uses a different facility and buffer code scheme; `_SLOG_SETCODE` is not defined in SDP 8.0 headers.

**LOG-008** — `#include <sys/slogcodes.h>`. Engine B, `preproc_include`. 🔴 BREAKING. This slogger1 header does not exist in SDP 8.0.

---

### Category 8: Legacy Audio Subsystem

**Background:** The audio driver model changed between QNX 7.x and 8.0. Legacy `deva-ctrl-*` driver names, the internal Audio Driver Object (ADO) development API headers, and certain `io-audio` configuration formats changed. This category is primarily relevant to teams that build custom audio drivers or have buildfiles that load specific audio controller drivers.

**AUD-001** — `deva-ctrl-*` driver names in buildfiles (the legacy audio controller driver naming convention). Engine A, buildfile scope. 🟡 WARNING. Verify whether the named driver has a QNX 8.0 equivalent in the target BSP's audio driver package.

**AUD-002** — `#include <ado_*.h>` family of internal audio driver development headers. Engine B, `preproc_include` query. 🟡 WARNING. The ADO internal API changed between SDP versions; custom audio drivers will need API-level review.

**AUD-003** — `io-audio` service configuration blocks in buildfiles with legacy options syntax (specifically, options flags documented only in pre-8.0 BSP manuals). Engine A, buildfile scope, with context-confirmation requiring legacy flag names. 🟡 WARNING.

---

### Category 9: Driver Model Changes

**Background:** The PCI device attachment API changed significantly between QNX 7.x and 8.0. The old API — `pci_attach()` / `pci_attach_device()` — allowed drivers to interact with the PCI subsystem directly. SDP 8.0 uses a PCI server model where drivers connect to a running `pci-server` process and use a new API to enumerate and claim devices. All four major functions and all header paths changed.

**DRV-001** — `pci_attach(` function call. Engine B, `call_expression`. 🔴 BREAKING. Replacement: establish connection to `pci-server` via `pci_server_connect()`, then enumerate devices via `pci_device_find()`, then attach via `pci_device_attach()`.

**DRV-002** — `pci_attach_device(` function call. Engine B, `call_expression`. 🔴 BREAKING. Same replacement path as DRV-001.

**DRV-003** — `#include <hw/pci.h>` or `#include <hw/pci_devices.h>` — the old PCI header paths that changed in SDP 8.0. Engine B, `preproc_include`. 🔴 BREAKING. The new header paths are different; check the SDP 8.0 PCI driver development guide.

**DRV-004** — `pci_read_config8/16/32/64` and `pci_write_config8/16/32/64` function family. Engine B, `call_expression` query matching the prefix pattern. 🔴 BREAKING. The PCI server model provides equivalent capability via different API calls.

**DRV-005** — `devnp-*` references in source files or CMake logic outside of buildfiles (indicating driver build infrastructure tied to the old network driver model). Engine A, source/build scope. 🔴 BREAKING when in source; 🟡 WARNING when in comments.

**DRV-006** — `pci_server_lookup_next(` from the old PCI server lookup API (changed between SDP 7.1 and 8.0 iterations of the PCI server model). Engine B, `call_expression`. 🟡 WARNING.

---

### Category 10: Miscellaneous Changed APIs

**Background:** A set of smaller API behavioral changes, removed constants, and modified semantics that do not fit cleanly into the larger categories above.

**MISC-001** — `mmap()` calls using `MAP_NOSYNC` or `MAP_LAZY` flags. Engine B, `call_expression` with flag argument analysis. 🟡 WARNING. Flag availability and behavior changed in SDP 8.0; verify at runtime.

**MISC-002** — `ClockCycles()` used without `SYSPAGE_ENTRY(qtime)->cycles_per_sec` scaling anywhere in the same translation unit. Engine B, `call_expression` for `ClockCycles` with absence check for the scaling constant. 🟢 INFO. The relationship between `ClockCycles()` and wall-clock time is hardware-dependent in SDP 8.0 and must always be calibrated via the syspage entry.

**MISC-003** — `ThreadCtl(_NTO_TCTL_IO_PRIV, ...)` calls. Engine B, `call_expression`. 🟡 WARNING. I/O privilege requests changed behavior under SDP 8.0's enhanced security model; applications requesting I/O privilege may require updated process capabilities in the image buildfile's ability declarations.

**MISC-004** — `ChannelCreate()` with `_NTO_CHF_FIXED_PRIORITY` flag. Engine B, `call_expression` with flag argument analysis. 🟡 WARNING. The semantics of this flag changed in SDP 8.0 to interact differently with the scheduler.

**MISC-005** — `name_open(` / `name_close(` / `name_attach(` GNS (Global Name Service) API calls. Engine B, `call_expression`. 🟡 WARNING. GNS availability and routing behavior changed in SDP 8.0; names registered via `name_attach()` may not be visible across the system under all configurations.

**MISC-006** — Hard-coded absolute paths to QNX system utilities that moved between SDP 7.x and 8.0 (e.g., `/usr/bin/qconn`, `/bin/io-pkt*`, `/boot/sys/procnto`). Engine A, string-literal scope. 🟡 WARNING. These paths will produce `ENOENT` at runtime.

**MISC-007** — `spawn()` or `spawnl()` QNX-specific spawn API variants used with arguments or flags that changed semantics in SDP 8.0. Engine B, `call_expression`. 🟡 WARNING. `posix_spawn()` is preferred and its behavior is better documented for SDP 8.0.

---

## Sub-Phase 6.4 — Pattern Database Internal Structure

Every pattern in the migration database is stored as a structured record. Using structured records rather than raw regex strings enables the report renderer, the CI adapter, the fix-hints generator, and the watch-mode delta system to all operate on a consistent, queryable data model.

Each record carries the following fields:

**Identity:**
A unique, permanent pattern ID in the format `MIGRATE-<CATEGORY>-<NNN>` (e.g., `MIGRATE-NET-001`). This ID is exposed in every output format, in CI annotations, in `--fix-hints` output, and in the JSON schema. IDs are stable across versions — once assigned, an ID is never reused, renumbered, or recycled, even if the pattern it represents is deprecated. Deprecated patterns are marked with a `deprecated_since` version field and silently suppressed at runtime.

**Match specification:**
- `primary_pattern`: the regex string (Engine A) or the tree-sitter query string (Engine B)
- `engine`: `A`, `B`, or `AB` (run both)
- `scope`: `full_file`, `code_region`, `string_literal`, `comment_region`, `any`
- `file_categories`: list of applicable file categories (source, header, build, buildfile, script)
- `context_confirmation_pattern`: optional secondary regex and line-radius for Engine A confirmation
- `ast_node_kinds`: list of tree-sitter node kinds this pattern queries (for Engine B)

**Severity:** `BREAKING`, `WARNING`, or `INFO`. Determined at database authoring time.

**Human-facing content:**
- `short_description`: one sentence, what this pattern detects
- `impact_statement`: one sentence, what breaks at build or runtime if not fixed
- `replacement_strategy`: two to five sentences, the concrete migration path shown in the report's suggestion block and in `--fix-hints` expanded output
- `before_example`: a short illustrative code fragment showing the pattern that triggers the finding
- `after_example`: the corrected equivalent, shown in `--fix-hints` output

**Confidence base:** `HIGH`, `MEDIUM_HIGH`, `MEDIUM`, or `LOW`, assigned per pattern based on detection method and typical false-positive rate. Combined with runtime context modifiers in Sub-Phase 6.6.

**Category metadata:** Category name, category short code (NET, INT, QNET, UTIL, LIBC, PROC, LOG, AUD, DRV, MISC), and an index position within the category for display ordering.

---

## Sub-Phase 6.5 — Finding Deduplication & Ranking

After both engines complete their passes over all files, the raw finding set passes through a four-step deduplication and ranking pipeline before being handed to the report renderer.

### Step 1 — Location Normalization

Every finding is normalized to a canonical location tuple: `(canonical_path, start_line, start_col)`. Canonical path resolves symlinks and strips the scan root prefix so all report paths are relative to the scan root and portable across developer machines. Line and column numbers are 1-indexed in all user-facing output (they are 0-indexed internally and converted at render time).

### Step 2 — Intra-Location Deduplication

When multiple findings share the same canonical location (same file, overlapping or identical line range), only one finding is retained. The retention preference order is: Engine B finding over Engine A finding (syntactic certainty beats pattern matching); then highest severity; then lowest pattern ID number within the category (lower number = more specific, more authoritative pattern). The discarded finding's pattern ID is recorded as a `co_located_patterns` annotation on the retained finding, so the report can note that multiple patterns matched at this location.

### Step 3 — Header-Cascade Annotation

For every finding in a header file, the include graph constructed during discovery is queried to find all source files in the scan root that include this header (directly or transitively). If the count is greater than 1, the finding is annotated: *"This header is included by N source files — fixing here resolves all instances."* This prevents the report from appearing to contain N independent problems when there is in fact one fix point.

### Step 4 — Cross-Category Deduplication

Findings from different categories at the same location are legitimate separate findings and are retained. However, within the same category, if two patterns fire at the same location, the lower-priority one is absorbed into the retained finding's `co_located_patterns` annotation. The only exception is patterns with different AST node kinds at the same line — these can represent genuinely distinct problems (e.g., both a macro usage and a function call on the same line) and are retained as separate findings with adjacent line positions.

---

## Sub-Phase 6.6 — Confidence Scoring System

Every finding in the final deduplicated set receives a displayed confidence score. Confidence is computed by combining the pattern's base confidence (from the database record) with a set of runtime context modifiers derived from the preprocessor guard map (built by Engine B) and the match scope (from Engine A's state machine).

### Base Confidence Values

| Detection method | Base confidence |
|---|---|
| Engine B: `call_expression` match | HIGH |
| Engine B: `preproc_include` match | HIGH |
| Engine B: `identifier` or `type_specifier` match | MEDIUM-HIGH |
| Engine A: match in confirmed code region | MEDIUM |
| Engine A: match in string literal | LOW |
| Engine A: match in comment region | VERY LOW |

### Runtime Context Modifiers

**Inside `#ifdef __QNX__` guard block:** Upgrade confidence by one level. This is intentional, deliberate QNX-specific code. The developer knows they are writing for QNX; the usage is real and not incidental.

**Inside `#ifndef __QNX__` block (inverted guard):** Downgrade confidence by two levels. This code will NOT compile on QNX. The developer may have already handled this elsewhere, or the pattern is in a Linux-only code path. Finding is shown with a `(guarded — may already be handled)` qualifier.

**Inside `#if defined(__linux__)` or `#ifdef __linux__` block:** Downgrade by two levels. Same reasoning.

**Inside `#if 0` block:** Suppress entirely. Dead code — not shown at any confidence level, even with `--include-comments`.

**Inside a `#if` block whose condition references `__QNX_MAJOR__` or `__QNX_MINOR__` with a value condition:** Mark as `REVIEW REQUIRED` — the developer is already doing version-conditional logic; the finding may or may not apply depending on the version range.

### Display in Report

**HIGH and MEDIUM-HIGH** findings are shown without a confidence qualifier — they are presumed accurate.

**MEDIUM** findings include a small ⚠️ in the finding header with the note "confidence: medium — verify this is active code."

**LOW** findings are rendered in a visually distinct condensed format with "(low confidence — may be documentation or path string)" noted.

**VERY LOW** findings are hidden by default and only shown with `--include-comments`.

---

## Sub-Phase 6.7 — Report Structure & Rendering

The report has five sections rendered in sequence. All five sections are present in all formats; the HTML format additionally wraps each category's finding block in a `<details>/<summary>` collapse element for navigability on large reports.

---

### Section 1 — Executive Summary

Designed to be read in under thirty seconds and answer the question *"How much work do I have?"*

**Scan statistics block:**
- Files scanned: total, with per-category breakdown
- Lines analyzed: total
- Scan duration: milliseconds
- Scan root: relative path

**Finding counts:**
- 🔴 BREAKING: N
- 🟡 WARNING: N
- 🟢 INFO: N
- Total: N

**Category breakdown table:**

| Category | BREAKING | WARNING | INFO |
|---|---|---|---|
| Networking (io-pkt→io-sock) | 3 | 1 | 0 |
| Interrupt API | 2 | 1 | 0 |
| QNET | 0 | 0 | 0 |
| … | … | … | … |

**Effort score:**
An integer computed as `(BREAKING_COUNT × 5) + (WARNING_COUNT × 2) + (INFO_COUNT × 0)`.

Effort band assignment:
- 0 → **CLEAN**
- 1–10 → **MINOR** *(hours of work)*
- 11–50 → **MODERATE** *(days of work)*
- 51–150 → **SIGNIFICANT** *(weeks of work — consider a phased migration plan)*
- 151+ → **MAJOR** *(architectural review recommended before beginning)*

**Verdict line:**
One of four values, printed large and prominently:
- 🔴 **MIGRATION REQUIRED** — one or more BREAKING findings
- 🟡 **WARNINGS PRESENT** — no BREAKING, but warnings exist
- 🟢 **REVIEW RECOMMENDED** — INFO findings only
- ✅ **CLEAN** — zero findings across all categories

---

### Section 2 — BREAKING Findings

Grouped by category. Each category opens with a one-line contextual statement explaining *why* these findings are BREAKING — written at a level appropriate for a developer who may not have read the QNX 8.0 release notes in detail.

Each individual finding renders as a structured block:

```
━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
🔴 BREAKING  [MIGRATE-LOG-001]  slogger1 header include
   Confidence: HIGH  │  Engine: AST  │  Category: Logging
━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
   Location:  src/logger/qnx_logger.c  line 14, col 1
   Matched:   #include <sys/slog.h>
   
   Context:
     12 │ #include <stdlib.h>
     13 │ #include <string.h>
  →  14 │ #include <sys/slog.h>
     15 │ #include <sys/slogcodes.h>
     16 │
   
   Impact:    <sys/slog.h> does not exist in QNX SDP 8.0.
              This file will not compile.
   
   Replace:   Replace with #include <sys/slog2.h>. Rename all SLOG_*
              severity constants to SLOG2_* equivalents. Register a
              slog2_buffer_set_config_t via slog2_register() before
              logging. Pass the returned buffer handle to slog2f()
              instead of using slogf() directly.
```

The context window shows 3 lines before and 3 lines after the matched line, with the matched line indicated by `→`. In terminal mode, the matched text within the line is highlighted in red. In Markdown mode, the context block is a fenced code block with language tag. In HTML mode, the matched line's matched text is wrapped in a `<mark>` element.

---

### Section 3 — WARNING Findings

Same structure as Section 2, with 🟡 amber coloring and an additional qualifier line in each finding header:

```
   Behavior:  This may compile and link on QNX 8.0 but will produce
              incorrect runtime behavior because: [pattern-specific
              behavioral-change description from the database record]
```

This distinction matters: developers need to know that WARNING-class findings will not block their initial build but will cause subtle failures during testing.

---

### Section 4 — INFO Findings

Rendered in a condensed list format — no context window, just pattern ID, location, and a one-line description per finding. INFO findings do not affect the MIGRATION REQUIRED verdict. They are separated from the BREAKING and WARNING sections by a horizontal divider and labeled:

```
── Advisory Notes ─────────────────────────────────
   These findings require no immediate action but are worth
   noting before finalizing the SDP 8.0 migration.
```

---

### Section 5 — Migration Checklist

A deduplicated, logically ordered list of unique action items. The ordering follows a recommended migration sequence that minimizes blocking dependencies:

1. Replace logging infrastructure (slogger1 → slogger2) — do this first because it affects every subsequent build and test cycle
2. Migrate networking stack and drivers (io-pkt → io-sock)
3. Restructure interrupt handling (InterruptAttach → InterruptAttachEvent)
4. Remove QNET distributed computing usage
5. Update library version references (libc.so.5 → libc.so.6)
6. Update process manager configuration (procnto → procnto-smp-instr)
7. Update driver model (PCI API rewrite)
8. Address audio driver changes
9. Address miscellaneous API behavioral changes
10. Review INFO-level advisory items

Each checklist item is a single actionable statement. Items are deduplicated — if the codebase has 47 `InterruptAttach(` findings, the checklist has exactly one item: *"Replace all InterruptAttach() calls with InterruptAttachEvent() and restructure interrupt handler threads to use pulse-based delivery."* The 47 specific file locations remain in the main findings body. The checklist is a progress-tracking tool, not a file list.

In Markdown format, each item renders as `- [ ] <action>`, producing ready-to-use GitHub issue checkboxes.

---

## Sub-Phase 6.8 — CI/CD Integration Mode

When invoked with `--ci`, the scanner adapts for automated pipeline use:

### JSON Output Schema

The root object contains:

```
scan_metadata:
  timestamp (ISO 8601)
  scan_root (string, relative)
  duration_ms (integer)
  file_counts (object: by category)
  line_count (integer)

verdict (enum: MIGRATION_REQUIRED | WARNINGS_PRESENT | REVIEW_RECOMMENDED | CLEAN)
effort_score (integer)
effort_band (string)

summary:
  breaking (integer)
  warning (integer)
  info (integer)
  by_category (object: category → {breaking, warning, info})

findings (array):
  each element:
    id (string: MIGRATE-NET-001)
    category (string)
    severity (enum: BREAKING | WARNING | INFO)
    confidence (enum: HIGH | MEDIUM_HIGH | MEDIUM | LOW)
    file (string)
    line (integer)
    col (integer)
    matched_text (string)
    description (string)
    impact (string)
    replacement (string)
    co_located_patterns (array of strings, may be empty)
    header_cascade_count (integer, 0 if not a header finding)
    guard_context (enum: NONE | IFDEF_QNX | IFNDEF_QNX | IF_ZERO)
```

No ANSI codes appear anywhere in JSON output. All string values are UTF-8. All numeric values are JSON numbers, not strings. Enum values are uppercase strings.

### GitHub Actions Annotation Protocol

When the `CI` environment variable is set (GitHub Actions sets this automatically on every workflow run), the scanner additionally writes annotation lines to stderr in GitHub's annotation format:

- BREAKING findings → `::error file=<path>,line=<line>,col=<col>::[MIGRATE-NET-001] io-pkt service reference — <short description>`
- WARNING findings → `::warning file=<path>,line=<line>,col=<col>::[MIGRATE-LOG-003] syslog routing changed — <short description>`

These appear as inline annotations on PR diff views and in the job log's problem matcher output with no additional workflow configuration required.

### Exit Codes

| Code | Condition |
|---|---|
| 0 | CLEAN or REVIEW_RECOMMENDED (no BREAKING or WARNING findings) |
| 1 | WARNINGS_PRESENT (warnings exist but no BREAKING — builds may succeed) |
| 2 | MIGRATION_REQUIRED (BREAKING findings present — builds will fail) |
| 3 | Scanner error (unreadable scan root, permission denied, parse failure on all files) |

The exit code distinction between 1 and 2 allows pipeline authors to gate merge blocking only on BREAKING findings (`foundry migrate . --ci; [ $? -ne 2 ]`) while still recording warnings as non-blocking annotations.

---

## Sub-Phase 6.9 — Watch Mode: Incremental Re-scan

Watch mode is designed for active use during a migration work session: the developer runs `foundry migrate . --watch` in a split terminal while editing files in their IDE.

### Change Detection

Filesystem changes are detected via periodic polling of modification timestamps (using `stat` on each previously discovered file at 500ms intervals), rather than inotify or FSEvents. This approach is chosen for host portability: `foundry migrate` runs on Linux, macOS, and Windows hosts, and inotify/FSEvents are OS-specific. The 500ms polling interval is fast enough that re-scans begin within one second of saving a file.

A debounce window of 500ms prevents rapid successive saves (from auto-formatters or build systems) from triggering multiple redundant scans.

### Incremental Re-scan Procedure

When a changed file is detected:
1. Only the changed file is re-scanned (both engines)
2. All findings from the previous scan associated with that file are removed from the working set
3. New findings from the current scan for that file are added to the working set
4. The delta is computed: findings resolved (in previous, not in current) and findings introduced (in current, not in previous)
5. The terminal display refreshes using ANSI cursor control to overwrite the existing summary in-place (no flash, no full clear)

New files discovered after session start (e.g., the developer adds a new `.c` file) are automatically added to the scan set on the next polling cycle.

### Session Progress Tracking

Watch mode maintains a **session-start snapshot** — the complete finding set from the initial scan when `--watch` was first invoked. After each re-scan, the terminal header shows:

```
Session progress:  🔴 12 → 9 (-3)   🟡 7 → 5 (-2)   🟢 3 → 3 (=)
  [████████░░░░░░░░] BREAKING: 25% resolved
  [██████░░░░░░░░░░] WARNING:  29% resolved
```

The progress bar is computed as `(original_count - current_count) / original_count` per severity level and renders as a fixed-width bar. This gives developers a tangible sense of migration completion throughout a work session.

---

## Sub-Phase 6.10 — Output Format Rendering

### Terminal Renderer

Uses `owo-colors` for ANSI coloring with graceful fallback when stdout is not a TTY (all color is stripped automatically). Emoji render directly (all modern terminal emulators on target host platforms support Unicode 9+). Box-drawing characters frame each finding block. During the scan phase, `indicatif` renders a progress bar showing current file being scanned and files-per-second throughput. The executive summary category table uses aligned columns with ANSI bold for headers.

### Markdown Renderer

Produces GitHub-flavored Markdown. Finding context windows are wrapped in fenced code blocks with the language identifier `c` or `cpp` based on the file extension of the finding's source file. Severity emoji render as colored circles in GitHub's Markdown rendering. The executive summary table uses GFM pipe-table syntax. Finding blocks use `> blockquote` indentation for context lines. The output is designed to render correctly on GitHub, GitLab, and Bitbucket without modification.

### HTML Renderer

`pulldown-cmark` renders the Markdown output to HTML, then the HTML renderer wraps it in a self-contained document with inline CSS (no external resources, no CDN dependencies, no JavaScript). Category sections in the BREAKING and WARNING portions are wrapped in `<details>/<summary>` collapse elements, allowing a developer to quickly open only the category they are currently working on. The document includes a floating sticky header showing the verdict and finding counts, so the summary is always visible while scrolling through findings. The file is fully usable offline and can be emailed, attached to a Jira ticket, or opened without internet access.

### JSON Renderer

Direct serialization of the internal findings data model via `serde_json`. Field ordering is deterministic (alphabetical within each object, matching the schema defined in Sub-Phase 6.8). No ANSI codes, no emoji in field values (emoji appear only in human-facing string fields where documented). All integer fields are JSON numbers. Enum fields are uppercase strings. The output validates against the documented JSON schema.

---

## Sub-Phase 6.11 — Performance Architecture

The scanner must complete in under ten seconds for a codebase of 100,000 lines of C/C++ on a modern development host. The performance model achieves this through parallelism at both the file and engine levels.

### File Discovery Phase

Single-threaded sequential directory walk using `walkdir` + `ignore`. This phase is I/O-bound and fast enough to not require parallelization — for 100,000 lines spread across ~50 files, discovery completes in under 50ms.

### Engine A Phase

Parallelized via a Rayon thread pool sized to the number of logical CPUs. Each file is dispatched to the pool as an independent task. All applicable patterns for a given file category are compiled at startup into a single combined `RegexSet`, allowing every pattern to be tested against each line in a single scan pass with no repeated backtracking. The `RegexSet` returns matching pattern indices; per-pattern detail extraction (capturing groups, context window lines) runs only for matched lines.

### Engine B Phase

Also parallelized via the same Rayon thread pool. tree-sitter parser objects are not `Send` (not safe to share across threads), so each worker thread maintains its own parser instance, initialized once at thread spawn time. Files are dispatched to workers as (path, file content, preprocessor guard map) tuples. All AST queries are compiled once per file category at startup and are immutable; they can be shared across threads read-only.

### Deduplication Phase

Single-threaded, runs after all parallel scan work is complete. For a 100,000-line codebase, the raw pre-deduplication finding count is bounded at a few thousand at most, making this phase trivially fast (under 10ms).

### Rendering Phase

Single-threaded, sequential. The bottleneck is terminal I/O for very large reports (thousands of findings), but this is acceptable because rendering latency is not part of the ten-second scan guarantee. The scan time and the render time are reported separately in the executive summary.

### Throughput Benchmark Target

- 100,000 lines of C/C++ across 50 files: scan completes in under 5 seconds
- 500,000 lines across 250 files: scan completes in under 10 seconds
- 1,000,000 lines across 500 files: scan completes in under 20 seconds (exceeds the guarantee, documented in README)

---

## Definition of Done — Phase 6

Phase 6 is complete when every condition below is verified:

**Pattern coverage:** All ten categories are implemented. Categories NET, INT, LOG, and DRV have a minimum of 5 patterns each. All other categories have a minimum of 3 patterns each. Total pattern count across all ten categories is at minimum 45.

**Dual engine operational:** Both Engine A and Engine B are functional. Engine B successfully parses valid C files and returns tree-sitter AST query results with correct node kind labels and precise source locations. File category assignment correctly routes files to the right engine(s).

**Confidence scoring:** Every finding displays a correct confidence level. A synthetic test file containing the same pattern inside a `#ifdef __QNX__` block and outside it produces two findings — one with upgraded confidence, one at base confidence. A finding inside a `#if 0` block is suppressed and does not appear in any output format.

**Deduplication correct:** A synthetic test file containing 10 patterns that all match at the same line produces exactly one retained finding (highest severity, most specific pattern), with all other pattern IDs in its `co_located_patterns` annotation.

**Header cascade annotation:** A finding in a header file that is `#include`-d by exactly 5 source files in the scan root is annotated with *"included by 5 source files"* in all output formats.

**All four output formats produce valid output:** Terminal output is correctly colored and emoji-rendered. Markdown output validates as GitHub-flavored Markdown and renders correctly on GitHub. HTML output is self-contained (no external resources), validates as HTML5, and all `<details>/<summary>` collapse elements function. JSON output validates against the documented schema and contains no ANSI codes.

**CI mode exit codes verified:** A clean synthetic codebase returns exit code 0. A codebase with only WARNING-class findings returns exit code 1. A codebase with at least one BREAKING finding returns exit code 2. An unreadable scan root returns exit code 3. All verified with integration tests.

**GitHub Actions annotations:** When `CI=true` is set in the environment, `::error` and `::warning` annotation lines appear on stderr for BREAKING and WARNING findings respectively.

**Migration checklist deduplication:** A synthetic codebase with 47 `InterruptAttach(` findings spread across 12 files produces exactly one checklist item for the interrupt category.

**Severity and category filters:** `--severity breaking` shows only BREAKING findings and no WARNING or INFO findings. `--category logging` shows only Category 7 findings. Combined `--severity warning --category logging` shows only WARNING-class findings from the logging category.

**Watch mode functional:** With `--watch` active, saving a change to a file triggers re-scan within 1 second. The delta report correctly shows resolved findings (present before, absent after the fix) and introduced findings (absent before, present after introducing a new pattern). Session progress bars update correctly on each re-scan.

**Performance target met:** Scanning a synthetic 100,000-line codebase (50 C files, 2,000 lines each, with planted instances of patterns from all 10 categories, totaling at least 100 planted findings) completes in under 5 seconds on a modern development host with 8 or more logical CPUs.

**Effort score and band correct:** The formula `(BREAKING × 5) + (WARNING × 2)` is correctly computed. All five band labels (CLEAN, MINOR, MODERATE, SIGNIFICANT, MAJOR) are correctly assigned for scores falling in their respective ranges. Verified with synthetic finding sets that hit each band boundary.

**Tested against representative patterns:** The scanner is run against a synthetic QNX 7.x-style codebase containing documented migration patterns (io-pkt startup in a buildfile, `InterruptAttach()` call in a driver source, `#include <sys/slog.h>` with `slogf()` calls, `pci_attach()` in a PCI driver, and `/net/remotenode/` path string). All five finding types are detected at the correct severity. No false BREAKING findings are produced for code inside `#ifndef __QNX__` guards.

**Demo-ready:** `foundry migrate ./demo/qnx7-app` runs in under 3 seconds on the demo machine and produces a report containing at least 3 🔴 BREAKING findings and 2 🟡 WARNING findings spanning at least 3 different categories. The terminal output is visually clean and self-explanatory for the 2:45–2:55 segment of the 3-minute demo script.