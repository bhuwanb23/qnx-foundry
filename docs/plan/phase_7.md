# Phase 7 — `foundry analyze` (Static Analysis Tools)

---

## Purpose & Strategic Position

`foundry analyze` delivers two analysis tools that target QNX-specific artifacts no generic static analysis tool understands: the QNX image buildfile and the slog2 structured log format. Generic tools like `clang-tidy`, `cppcheck`, or `shellcheck` have no model of a QNX buildfile's section grammar, capability declaration semantics, or service dependency ordering. They have no parser for `slog2info` output, no model of slog2 severity codes, and no concept of error burst detection in a real-time embedded log stream. `foundry analyze` fills both gaps with purpose-built analyzers that speak QNX natively.

Strategically, this module strengthens three prize categories simultaneously. For the **Category 4 Developer Tooling prize**, it demonstrates tooling depth beyond porting and scaffolding — covering the full development cycle through build image construction and production log analysis. For the **Best QNX-specific Tech bonus**, the buildfile linter encodes the ability declaration system, the slogger2 service dependency requirement, and QNX image section semantics — knowledge that is specific to QNX Neutrino RTOS and has no analogue in any other OS. For the **Best Codelab prize**, the buildfile linter is a natural checkpoint in the codelab's "Port spdlog to QNX 8.0 in 5 minutes" flow — after porting, the developer builds an image and runs `foundry analyze buildfile` to verify the image is correctly configured before deploying to QEMU.

The two tools are exposed as sub-commands under a single `foundry analyze` parent:

```
foundry analyze buildfile <path>
foundry analyze logs <path>
```

They share the common output infrastructure (four formats, shared verdict algorithm, shared report data model) established in Phase 1, but are otherwise independent tools with separate parsing engines, separate rule databases, and separate verdict systems.

---

## Sub-Phase 7.0 — Command Interface

### Parent Command

`foundry analyze` with no sub-command prints a help screen listing the two available sub-commands, their one-line descriptions, and an example invocation for each. It does not perform any analysis itself.

### Sub-Command 7A: `foundry analyze buildfile`

```
foundry analyze buildfile <path> [flags]
```

The required positional argument is the path to a single QNX image buildfile (conventionally ending in `.buildfile` or `.ifs`, but accepted regardless of extension). The scanner validates that the file is parseable as a QNX buildfile before running any rules; if it is not, it exits with a clear error message rather than producing false findings.

**`--format [terminal|markdown|html|json]`**
Same semantics as `foundry migrate`. Terminal is default.

**`--output <path>`**
Write the report to a file.

**`--severity [error|warning|info|all]`**
Filter findings by severity. Default `all`.

**`--rule <id>`**
Run only the specified rule. Accepts multiple `--rule` flags. Used for targeted checking or debugging a specific rule.

**`--ci`**
CI/CD mode. Forces JSON output. Exit code 0 = no ERROR findings, exit code 1 = ERROR findings present, exit code 2 = parser failure. Emits `::error` and `::warning` GitHub Actions annotations when `CI` environment variable is set.

**`--capabilities-db <path>`**
Path to a custom capabilities database file in TOML format, overriding or extending the built-in database. Allows teams to define project-specific required capabilities not in the built-in set. When omitted, only the built-in database is used.

**`--services-profile [minimal|standard|full]`**
Specifies which service-dependency profile to enforce. `minimal` checks only hard requirements (slogger2, random). `standard` adds pipe and proc. `full` adds all commonly-expected services. Default `standard`.

### Sub-Command 7B: `foundry analyze logs`

```
foundry analyze logs <path> [flags]
```

The required positional argument is the path to either a file containing `slog2info` text output, a raw `.kev` kernel event file (which is first converted via `traceprinter` if available on the host), or a directory, in which case all `.kev` and `.txt` files within it are discovered and analyzed together as a single log session.

**`--format [terminal|markdown|html|json]`**
Same as above.

**`--output <path>`**
Write the report to a file.

**`--window <seconds>`**
Duration of the sliding window used for burst detection. Default 60 seconds. The burst detector evaluates error density within every window of this width across the full log timeline.

**`--burst-threshold <n>`**
Minimum number of ERROR or CRITICAL messages within one window to declare a burst event. Default 10. Configurable because a system logging 1 message per second will naturally have more errors in 60 seconds than a system logging 1 message per minute.

**`--critical-threshold <n>`**
Minimum cumulative count of CRITICAL-severity messages in the entire log to automatically force a CRITICAL verdict regardless of burst analysis. Default 1 — a single CRITICAL message is enough to declare a CRITICAL system health verdict.

**`--component <name>`**
Filter analysis to messages from a specific slog2 component (buffer name). Can be specified multiple times. When omitted, all components are analyzed together and also broken down individually.

**`--since <timestamp>`**
Analyze only log entries after the given timestamp. Accepts ISO 8601 format. Useful for analyzing a time window after a known event.

**`--ci`**
CI/CD mode. Exit code 0 = HEALTHY, exit code 1 = DEGRADED, exit code 2 = CRITICAL, exit code 3 = parse failure.

---

## Sub-Phase 7.1 — Tool 7A: Buildfile Linter

### 7.1.0 — What Is a QNX Image Buildfile?

A QNX image buildfile is a domain-specific configuration file interpreted by `mkifs` (Make Image File System), the QNX tool that assembles a bootable system image. It is structured into named sections with bracketed headers, contains file inclusion directives, path assignments, executable invocation commands for startup services, and an attribute grammar for setting permissions, capabilities, and scheduling parameters on individual files. No generic parser understands this format because it is unique to QNX and undocumented in any public standard — it is defined entirely by `mkifs`'s behavior.

A buildfile that is syntactically valid but semantically wrong produces a boot image that either fails to boot at all, boots into a broken environment (services missing, permissions wrong, devices not found), or boots into an environment that is insecure (missing capability declarations, over-privileged processes). The linter catches all of these problems before `mkifs` runs and before the image is deployed to hardware or QEMU.

### 7.1.1 — Buildfile Parser

The buildfile parser is a hand-written single-pass recursive descent parser because tree-sitter does not have a QNX buildfile grammar, and the format's section structure, attribute grammar, and line-continuation rules are simple enough that a hand-written parser is the right choice for reliability and total control over error recovery.

#### Lexer Layer

The lexer produces a flat token stream from the raw file text. Token types:

- `SECTION_HEADER`: A line whose first non-whitespace character is `[` and whose content matches one of the known section names (`image`, `virtual`, `+script`, `+script_postload`, `+defaults`, `+module`, or any user-defined section name)
- `ATTRIBUTE_BLOCK`: A sequence of `[attribute=value]` or `[attr1 attr2]` inline attribute syntax on a file or executable line
- `ASSIGNMENT`: A line of the form `NAME=VALUE` at section scope, setting a buildfile variable
- `INCLUDE`: A line matching `%include <path>` or `%include "path"` — a preprocessor-like inclusion directive
- `CONDITIONAL_START` / `CONDITIONAL_END`: Lines matching `%ifdef`, `%ifndef`, `%else`, `%endif` — buildfile conditional compilation
- `COMMENT`: A line or end-of-line segment beginning with `#` (after attribute parsing)
- `FILE_ENTRY`: A line in a `[image]` or `[virtual]` section that maps a host path to a target path
- `EXECUTABLE_ENTRY`: A line in `+script` or `+script_postload` that invokes a service or utility
- `CONTINUATION`: A `\` character at end of line indicating the next line is a continuation
- `BLANK`: Empty or whitespace-only line

The lexer handles line continuation by joining continuation lines into a single logical line before passing them to the parser. It tracks physical line numbers and logical line numbers separately so that error messages always report the physical line number visible in an editor.

#### Parser Layer

The parser consumes the token stream and produces an Abstract Buildfile Tree (ABT) — a structured in-memory representation of the buildfile with the following node types:

**`BuildfileRoot`** — the root node, containing a list of section nodes and a table of variable assignments at global scope.

**`ImageSection`** — represents a `[image]` or `[virtual <bootloader>]` section. Contains: a list of `FileEntry` nodes, a list of `ExecutableEntry` nodes, and a list of `AttributeDefault` nodes from inline attribute blocks.

**`ScriptSection`** — represents a `+script` or `+script_postload` section. Contains an ordered list of `ServiceInvocation` nodes representing the startup command sequence.

**`DefaultsSection`** — represents a `+defaults` section setting default attributes for subsequent entries.

**`FileEntry`** — a single host-to-target file mapping. Fields: target path (string), host path (optional string, defaults to target path), attribute block (parsed into a structured `AttributeSet`).

**`ServiceInvocation`** — a single startup command line. Fields: executable path (string), arguments (list of strings), attribute block (parsed `AttributeSet`), raw line text, logical line number.

**`AttributeSet`** — a parsed set of QNX buildfile attributes. Contains: `uid` (integer), `gid` (integer), `perms` (octal integer), `type` (executable/data/link), `abilities` (set of ability name strings), `priority` (integer), `scheduler` (string), `cpu` (integer or range), `optional` (boolean), `followlink` (boolean).

#### Error Recovery

The parser implements error recovery using the panic-mode strategy: when it encounters an unexpected token, it records a parse error (with the physical line number and a description of what was expected vs. what was found), then advances the token stream until it reaches the next recognizable boundary (a section header, a blank line, or end of file) and resumes parsing. This allows the linter to report multiple parse errors in a single pass rather than stopping at the first malformed line. Parse errors are always reported as 🔴 ERROR severity because a line the parser could not interpret is a line the linter cannot analyze.

#### Include Resolution

When the parser encounters a `%include` directive, it recursively parses the included file and grafts its AST nodes into the current ABT at the include site. The include path is resolved relative to the directory containing the including file, then relative to a list of configured search paths. Circular includes are detected via a stack of currently-open file paths and produce an error rather than infinite recursion. Included files are individually tracked in the ABT so that findings can report their actual source file and line number, not the main buildfile's include site.

#### Conditional Processing

Buildfile conditionals (`%ifdef`, `%ifndef`, `%else`, `%endif`) referencing variables set by `%define` directives are evaluated during parsing. The linter evaluates both branches of a conditional and runs all rules against both, annotating findings from non-taken branches with a `(conditional branch — may not apply at build time)` qualifier. This prevents silent omission of linting rules that apply only in one conditional branch.

---

### 7.1.2 — Buildfile Rule Database

The rule database is a structured set of linting rules, each with an identity, a check algorithm, a severity, and human-facing content. Rules are organized into five categories.

#### Rule Category A: Deprecated and Removed Components

These rules detect references to components, services, utilities, or drivers that were removed or deprecated in SDP 8.0. They operate on the string values of `ExecutablePath` nodes, `ServiceInvocation` arguments, and `FileEntry` host paths in the ABT.

**BF-DEP-001** — `slogger` present in a `+script` section instead of `slogger2`. The rule checks all `ServiceInvocation` nodes whose executable path basename is `slogger`. 🔴 ERROR. Replacement: replace with `slogger2`. Note that `slogger2` requires a different startup argument format.

**BF-DEP-002** — `io-pkt` or any `io-pkt-*` variant in a `+script` section. 🔴 ERROR. Replacement: `io-sock` with updated driver and flags.

**BF-DEP-003** — Any `devnp-*` driver name in `FileEntry` paths or as a `-d` argument to a networking service. 🔴 ERROR. Replacement: identify the io-sock-compatible driver for the same hardware.

**BF-DEP-004** — `procnto` as the process manager entry (not `procnto-smp-instr`). The rule looks for a `virtual [cpu=...]` section that invokes `procnto` without the `-smp` and `-instr` suffixes in the SDP 8.0 expected form. 🔴 ERROR.

**BF-DEP-005** — `devi-*` input driver names. 🔴 ERROR.

**BF-DEP-006** — `npm-qnet` or `lsm-qnet` module references. 🔴 ERROR.

**BF-DEP-007** — `qtalk` referenced as an included binary or script command. 🔴 ERROR.

**BF-DEP-008** — `io-net` networking service (predecessor to even io-pkt). 🔴 ERROR.

**BF-DEP-009** — `deva-ctrl-*` audio driver entries. 🟡 WARNING — verify BSP 8.0 audio driver availability.

**BF-DEP-010** — Old PCI server binary name `pci-bkwd-compat` or similar compatibility bridges from SDP 7.x PCI model. 🟡 WARNING.

---

#### Rule Category B: Security — Ability Declarations

**Background:** QNX SDP 8.0 uses an ability-based security model. Executables that need elevated capabilities (I/O port access, interrupt attachment, shared memory creation, root filesystem access, etc.) must declare those abilities explicitly in the buildfile via the `abilities` attribute. An executable that attempts to use a capability it has not declared will receive a permission error at runtime — the binary will appear to malfunction without any obvious error message unless the developer knows to check for `EPERM` returns from capability-gated system calls.

This category is one of the highest-value contributions of the buildfile linter because the connection between buildfile ability declarations and runtime API behavior is completely invisible to the developer without QNX-specific knowledge, and no compiler or generic linter can detect the gap.

**The Capabilities Database**

The built-in capabilities database maps from executable names (or patterns) to their required, recommended, and commonly-forgotten abilities. It is defined as a structured table, queryable by executable basename and by argument patterns.

Entries in the database are of three kinds:

- **System service entries**: Well-known QNX system services and their canonical ability requirements. Example: `io-sock` requires `net_config`, `net_control`, `io_net`; `slogger2` requires `slog2_write`; `io-blk` requires `diskaccess`.

- **Driver pattern entries**: Pattern-matched entries for driver classes. Example: any executable whose path contains `devn-` or `devnp-` requires `net_config` and likely `io_net`.

- **Generic entries**: Rules that apply based on argument analysis. Example: any `ServiceInvocation` that passes `-p` (port) flags to a networking service likely needs `net_config`. Any service invoked with `nice -n -10` or below needs `setuid`.

**BF-SEC-001** — A system service known to require specific abilities is present in the image, but the corresponding ability or abilities are not declared in its `AttributeSet`. 🔴 ERROR per missing required ability. The finding names the specific missing ability, the service that requires it, and the exact attribute syntax to add: `[+abilities=<ability_name>]`.

**BF-SEC-002** — A system service is present without any ability declaration at all, and the capabilities database has a known entry for it. 🔴 ERROR. The finding lists all required abilities for that service and shows the complete corrected attribute block.

**BF-SEC-003** — An executable has `perms=0755` (world-executable) or runs with `uid=0` (root) but has no ability declarations. Any root-running executable without explicit abilities is suspicious in SDP 8.0's security model. 🟡 WARNING. The developer may intend this, but it should be explicitly verified.

**BF-SEC-004** — An executable has `+setuid` or `uid=0` in its attribute block, indicating it runs as root, combined with an overly permissive `perms` value (world-writable, e.g., `0777` or `0666`). 🔴 ERROR. World-writable setuid binaries are a security vulnerability.

**BF-SEC-005** — An ability name in an `AttributeSet` does not match any known ability name in the capabilities database. 🟡 WARNING — possible typo or custom ability that the database does not know about. The finding shows the closest known ability name (using Levenshtein distance, described in Sub-Phase 7.1.4) as a did-you-mean suggestion.

**BF-SEC-006** — `io_priv` ability is declared for an executable whose basename does not match any pattern known to legitimately require I/O port access. 🟡 WARNING. `io_priv` is a broad capability; unrecognized executables declaring it should be audited.

---

#### Rule Category C: Required System Services

**Background:** QNX images commonly fail to boot or boot into a degraded state because services that other services depend on are missing from the buildfile or are started in the wrong order. The startup sequence in `+script` is strictly ordered — if `slogger2` starts after the first service that tries to log, those early log messages are lost. If `pipe` is not included, any application using pipes (including `popen()`) will segfault or return unexpected errors. If `random` is not included, any call to `/dev/random` or `/dev/urandom` will fail.

**BF-SVC-001** — `slogger2` is not present in the `+script` section. 🔴 ERROR for `--services-profile standard` and above. Almost every real application uses `slog2f()` for logging; without `slogger2` in the image, all logging is silently lost.

**BF-SVC-002** — `slogger2` is present but is started after one or more other services that are known to log at startup (detected by cross-referencing the capabilities database's "logs at startup" flag). 🟡 WARNING. Any log messages emitted by those services before `slogger2` starts will be lost.

**BF-SVC-003** — `pipe` service is not present in the image. 🟡 WARNING for `--services-profile standard` and above. Applications using `popen()`, shell pipelines, or POSIX pipes require `pipe`.

**BF-SVC-004** — `random` service (providing `/dev/random` and `/dev/urandom`) is not present. 🟡 WARNING for `--services-profile standard` and above. Any application using random number generation, TLS, or secure hashing fails without it.

**BF-SVC-005** — `io-sock` is started before `random` in the script section. 🟡 WARNING. `io-sock` uses random number generation during initialization for port randomization; starting it before `random` can cause initialization failures.

**BF-SVC-006** — `mqueue` (POSIX message queues) is not present, and the image includes one or more executables that use the `mq_open` family of calls (detected by scanning the `FileEntry` list against a known list of libraries and utilities that use POSIX message queues). 🟡 WARNING.

**BF-SVC-007** — `devc-pty` (pseudo-terminal device) is not present, and the image includes `sshd` or any terminal emulator. 🟡 WARNING. Without `devc-pty`, SSH sessions cannot allocate pseudo-terminals.

**BF-SVC-008** — Duplicate service entries: the same executable appears in the `+script` section more than once at the same startup phase without differing arguments that would justify two instances. 🟡 WARNING — likely a copy-paste error.

---

#### Rule Category D: Structural and Ordering Issues

These rules analyze the structure and ordering of the buildfile independent of specific service knowledge.

**BF-STR-001** — A `+script_postload` section is present but the `+script` section is empty. 🟡 WARNING. `+script_postload` runs after the initial boot image is loaded but before userspace is fully up; it is unusual to use it without an accompanying `+script` sequence and may indicate an ordering confusion.

**BF-STR-002** — A `FileEntry` references a host file path that does not exist on the current build host. 🟡 WARNING. The file will be missing from the image, which will cause a boot failure or missing functionality at runtime. This check is skipped if the host path begins with `${` (a build variable) because variable values are not known at lint time.

**BF-STR-003** — A `FileEntry` or `ServiceInvocation` references a path under `${QNX_TARGET}` that does not exist within the installed SDP 8.0 target filesystem (checked by resolving the path against the detected `QNX_TARGET` environment variable). 🟡 WARNING. This catches references to utilities or libraries that existed in QNX 7.x but were removed in SDP 8.0.

**BF-STR-004** — The `virtual` section's CPU architecture specification does not match the detected target architecture from the surrounding build environment (inferred from the `QNX_HOST` path or from an optional `--arch` flag). 🟢 INFO. Cross-architecture builds are legitimate; this is a notification, not a problem.

**BF-STR-005** — A `%include` chain is deeper than 5 levels. 🟡 WARNING. Deep include chains make buildfiles hard to understand and maintain.

**BF-STR-006** — A service is invoked with `&` (background execution) in `+script` but no `waitfor` command appears before the next service that depends on it. 🟡 WARNING. Background-launched services are not ready when the next line executes; a `waitfor /dev/<device>` or `waitfor /dev/socket` is required to synchronize.

---

#### Rule Category E: Best Practices and QNX 8.0 Idioms

These rules enforce QNX 8.0 best practices that are not strictly errors but are strongly recommended by QNX documentation and community knowledge.

**BF-BP-001** — An executable is present in the image without a corresponding `perms` attribute, relying on the default permissions. 🟢 INFO. Explicit permission declarations are a best practice for security-critical embedded images.

**BF-BP-002** — `slogger2` is started without `-b` (buffer size) argument, using the default buffer allocation. 🟢 INFO. For production images, explicit buffer size tuning prevents slogger2 from either wasting memory or dropping messages under load.

**BF-BP-003** — A service is started with `nice -n -20` or lower (highest priority) without a corresponding `priority` attribute in the buildfile. 🟢 INFO. Priority should be set via the QNX scheduler attributes, not via the POSIX `nice` command, in a real-time environment.

**BF-BP-004** — The image does not include `ksh` or any other shell. 🟢 INFO. Shell-less production images are a legitimate hardening choice; this is noted as an advisory, not a warning.

**BF-BP-005** — A `FileEntry` for a shared library is present but the corresponding executable that uses it is not visible in the buildfile (the library appears to be unused). 🟢 INFO — false positive rate is high because library use is not always visible from the buildfile alone; shown at INFO level only.

---

### 7.1.3 — Rule Execution Engine

Rules are executed in category order: DEP → SEC → SVC → STR → BP. Within each category, rules are independent and can be executed in any order. All rules receive the full ABT as their input and return a list of zero or more `Finding` records.

The rule execution engine runs all applicable rules against the parsed ABT, collects the finding lists, deduplicates findings that point to the same ABT node and the same rule (possible when include resolution causes the same logical line to be analyzed twice), and passes the deduplicated finding set to the report renderer.

Each `Finding` record produced by a buildfile rule contains:

- `rule_id` (e.g., `BF-SEC-001`)
- `severity` (`ERROR`, `WARNING`, or `INFO`)
- `file_path` (the actual file, which may be an included file, not the main buildfile)
- `physical_line_number`
- `logical_line_number` (after continuation joining)
- `abt_node_kind` (what ABT node triggered this rule — `ServiceInvocation`, `FileEntry`, `AttributeSet`, etc.)
- `matched_text` (the specific token or value that triggered the finding)
- `description` (one sentence)
- `impact` (one sentence)
- `suggestion` (two to five sentences of concrete remediation)
- `fix_snippet` (optional: a corrected version of the matched line or attribute block, used by `--fix-hints`)

---

### 7.1.4 — Did-You-Mean Algorithm for Ability Names

Rule BF-SEC-005 fires when an ability name in a buildfile attribute block does not match any known ability in the capabilities database. To make the finding actionable rather than just flagging an unknown string, the rule computes the closest-matching known ability name using the Levenshtein edit distance algorithm.

The algorithm computes the edit distance between the unknown ability name and every ability name in the database (typically under 50 entries, so this is O(50 × max_len²) — trivially fast). If the minimum edit distance found is ≤ 2, the closest match is offered as a "did you mean" suggestion in the finding text. If the minimum is > 2, no suggestion is offered (the string is too different from any known ability to make a reliable suggestion).

The edit distance computation uses the standard dynamic programming recurrence on a two-row rolling array (space-efficient Levenshtein). Case-insensitive comparison is applied before distance computation because ability names in QNX documentation appear in both lowercase and uppercase forms across different versions.

---

### 7.1.5 — Buildfile Linter Report Structure

**Section 1 — Summary**
Buildfile path, include chain (list of all included files resolved), total logical lines parsed, parse error count, finding counts by severity (ERROR / WARNING / INFO), and verdict: **INVALID** (parse errors present), **UNSAFE** (ERROR-class findings present), **WARNINGS** (warnings but no errors), **CLEAN** (zero findings).

**Section 2 — Parse Errors** (if any)
Each parse error shown with physical line number, raw line text, and what the parser expected vs. found.

**Section 3 — Findings by Category**
Grouped into the five categories (DEP, SEC, SVC, STR, BP). Each category shows a one-line contextual header explaining why this category matters. Each finding shows: rule ID, severity emoji, description, file + line, matched text in a context window (3 lines before and after), impact, and suggestion. With `--fix-hints`, a before/after code block is added to each finding.

**Section 4 — Capability Summary Table**
A table listing every executable in the buildfile's `+script` section and its declared abilities, with a column indicating whether all required abilities from the database are declared (✅), some are missing (🔴), or the executable is not in the database (⚪ unknown). This table gives a single-glance security audit of the entire image's privilege configuration.

**Section 5 — Service Startup Order**
A numbered list of every service invocation in the `+script` and `+script_postload` sections, in order, with their arguments. This is not a findings section — it is informational, showing the developer exactly what sequence their image will execute at boot. Services with ordering-related findings (BF-SVC-002, BF-SVC-005, BF-STR-006) are highlighted in this list at their position.

---

## Sub-Phase 7.2 — Tool 7B: slog2 Log Analyzer

### 7.2.0 — What Is slog2 Output?

`slog2info` is the QNX utility that reads the slogger2 ring buffer and formats it as human-readable text. Its output format is a sequence of lines, each representing one log message, with a fixed structure:

```
<timestamp_ms> <component>:<thread_id> <severity_code> <message_text>
```

Where:
- `<timestamp_ms>` is milliseconds since system boot (a monotonic integer)
- `<component>` is the slog2 buffer name registered by the logging process
- `<thread_id>` is the thread ID that emitted the message
- `<severity_code>` is one of: `S` (SHUTDOWN), `C` (CRITICAL), `E` (ERROR), `W` (WARNING), `N` (NOTICE), `I` (INFO), `D` (DEBUG1), `D2` (DEBUG2)
- `<message_text>` is the free-form log text

No generic log analysis tool understands this format. Tools designed for syslog, journald, or Elastic Common Schema formats will fail to parse it correctly, misinterpret the severity codes, and produce garbage severity histograms.

### 7.2.1 — slog2 Parser

The slog2 parser is a single-pass line-by-line parser that processes `slog2info` text output into a structured sequence of `LogEntry` records.

#### Lexer and Line Classifier

Each line from the input is classified into one of four types:

**Standard entry line:** Matches the `slog2info` output format with all five fields present and parseable. Produces a `LogEntry`.

**Continuation line:** A line that begins with whitespace (indented), indicating it is the continuation of the previous message's text (long messages are wrapped by slog2info). The continuation text is appended to the previous `LogEntry`'s message text.

**Header/metadata line:** Lines produced by `slog2info` itself (not from the application) — such as lines marking buffer boundaries, ring buffer wraparound indicators, or file header lines when reading from a `.kev` file. These are parsed but not included in the `LogEntry` sequence; instead they populate the `LogSession` metadata.

**Unrecognized line:** Any line that does not match the expected format. These are recorded as `ParseWarning` records with the line number and content, then skipped. A parse warning does not cause the analyzer to stop — it continues processing subsequent lines. If more than 10% of lines produce parse warnings, the analyzer emits a `SessionWarning` noting potential format incompatibility and asking the user to verify the `slog2info` command line used to generate the file.

#### LogEntry Record

Each parsed `LogEntry` contains:

- `timestamp_ms` (u64): monotonic boot timestamp in milliseconds
- `wall_time` (Option\<DateTime\>): converted to wall time if the session's boot epoch is known (derived from the header metadata if present, or from a `--boot-epoch` flag if provided)
- `component` (String): the slog2 buffer name
- `thread_id` (u32)
- `severity` (enum: SHUTDOWN / CRITICAL / ERROR / WARNING / NOTICE / INFO / DEBUG1 / DEBUG2)
- `message` (String): full message text, with continuations joined

#### LogSession Record

The `LogSession` aggregates all parsed entries along with:

- `source_path`: the file or directory that was parsed
- `entry_count`: total entries parsed
- `parse_warnings`: list of `ParseWarning` records
- `time_span_ms`: duration from first to last entry timestamp
- `components_seen`: set of distinct component names
- `boot_epoch`: optional wall-clock timestamp of system boot

---

### 7.2.2 — Severity Histogram Builder

The histogram builder makes a single pass through the `LogSession`'s entries and builds two parallel structures.

**Global Histogram:**
A mapping from each severity level to its total entry count across all components and all time. Severity levels with zero entries are included in the histogram with a count of zero (not omitted) so that the display is always consistent in format.

**Per-Component Histogram:**
A mapping from component name to a per-severity count table. This allows the report to show that, e.g., the `io-sock` component is HEALTHY but the `myapp` component has 47 ERROR entries — isolating the problem to a specific component.

**Timeline Buckets:**
The full time span of the log session is divided into N equal-width buckets (default N=20, configurable). For each bucket, the count of entries at each severity level is recorded. This produces a time-series representation of message volume and severity distribution suitable for rendering as a simple bar chart in the terminal and as a table in Markdown/JSON.

The bucket width is computed as `ceil(total_time_span_ms / N)`. If the total time span is less than 1000ms, N is reduced to 10. If the total time span is 0 (all entries at the same timestamp — common with log files produced by redirecting `slog2info` output), the timeline is not generated and a `SingleTimestampSession` flag is set in the session metadata.

---

### 7.2.3 — Burst Detection Algorithm

An error burst is a concentration of ERROR and CRITICAL messages within a short time window that exceeds the expected background error rate. Burst detection is the most analytically significant feature of the log analyzer — it transforms a raw message count into a diagnosis of system stability.

#### Sliding Window Algorithm

The burst detector uses a sliding window algorithm over the timestamp-sorted sequence of `LogEntry` records. Only entries with severity ERROR or CRITICAL are considered for burst purposes; lower-severity entries are ignored in this phase.

**Algorithm:**

1. Extract all ERROR and CRITICAL entries as a sorted list by `timestamp_ms`. Call this list `E`.

2. Initialize two pointers `left = 0`, `right = 0` and an empty current-window list.

3. Advance `right` through `E`. For each element at `right`:
   a. Add the entry to the current window
   b. While `E[right].timestamp_ms - E[left].timestamp_ms > window_size_ms`, advance `left` and remove the entry at the old `left` from the current window
   c. If the current window size ≥ `burst_threshold`, record a burst event

4. When a burst event is detected, capture:
   - `burst_start_ms`: the timestamp of `E[left]` at the moment of detection
   - `burst_end_ms`: the timestamp of `E[right]` at the moment of detection
   - `burst_count`: the number of ERROR/CRITICAL messages in the window
   - `burst_peak_rate`: messages per second during the burst (count / window_duration_seconds)
   - `burst_components`: the set of distinct component names contributing entries to this window
   - `first_message`: the full text of `E[left]` — often the triggering event
   - `dominant_message_pattern`: the most common message text prefix in the window (computed by grouping messages by their first 40 characters and finding the mode — described below)

5. After a burst event is recorded, advance `left` past the entire detected burst window (to `burst_end + 1`) before continuing. This prevents the same burst from being reported multiple times as the window slides over it.

#### Dominant Message Pattern Extraction

Within a detected burst window, messages that are the same error repeating rapidly are more significant than a diverse scatter of different errors. The dominant pattern extraction works as follows:

For every ERROR/CRITICAL entry in the burst window:
- Extract the first 40 characters of the message text, stripped of numeric tokens (numbers are replaced with `<N>` using a simple digit-sequence replacement) and trailing punctuation
- Group entries by this normalized prefix
- The group with the highest count is the dominant pattern
- The finding reports: "Dominant message: '<pattern>' (N occurrences)" — this gives the developer an immediate indication of what the system was complaining about during the burst

The numeric token stripping (`errno 42` → `errno <N>`, `failed for fd 7` → `failed for fd <N>`) is essential because without it, messages that are functionally identical but differ in a numeric parameter would not group together.

#### Burst Event Record

Each detected burst produces a `BurstEvent` record containing all fields captured in step 4 above. The list of all `BurstEvent` records is passed to both the verdict engine and the report renderer.

---

### 7.2.4 — Health Verdict Algorithm

The health verdict is a single enumerated value — HEALTHY, DEGRADED, or CRITICAL — computed from the parsed log session using a decision tree with explicit, documented rules. The verdict is deterministic: the same log file always produces the same verdict regardless of when analysis is run.

**Step 1 — CRITICAL escalation triggers (any one is sufficient to force CRITICAL verdict):**

- The total count of SEVERITY=CRITICAL messages in the session is ≥ `critical_threshold` (default 1)
- The count of SEVERITY=SHUTDOWN messages is ≥ 1 (a SHUTDOWN message indicates the system was asked to shut down abnormally)
- The rate of ERROR messages in the last 10% of the log timeline (the most recent time window) exceeds 3× the rate in the first 10% (escalating error rate trend — the system is getting worse)
- The number of distinct components that have produced at least one ERROR message is ≥ 5 (systemic failure — multiple independent components failing simultaneously)

**Step 2 — DEGRADED triggers (any one, in absence of CRITICAL triggers):**

- Total ERROR message count ≥ 1 and < `critical_threshold` CRITICAL messages
- At least one `BurstEvent` was detected in the full session
- Any single component contributes more than 50% of all ERROR messages (component-specific degradation)
- The timeline shows a monotonically increasing ERROR rate across the first three timeline buckets (early-stage escalating trend)

**Step 3 — HEALTHY (default, when no CRITICAL or DEGRADED triggers are met):**

No ERROR or CRITICAL messages, or ERROR messages at negligible rate with no burst events, with flat or decreasing trend.

**Verdict Confidence:**

The verdict is additionally tagged with a confidence level:

- **HIGH CONFIDENCE:** session has ≥ 100 total entries, time span ≥ 60 seconds, and no parse warnings
- **MEDIUM CONFIDENCE:** session has ≥ 20 entries or time span ≥ 10 seconds, with minor parse warnings (< 5%)
- **LOW CONFIDENCE:** session has < 20 entries, time span < 10 seconds, or ≥ 10% parse warnings — the log may be too short or malformed to draw reliable conclusions

The confidence level is shown prominently in the report and in JSON output. A LOW CONFIDENCE CRITICAL verdict should prompt the developer to collect a longer log sample before taking action.

---

### 7.2.5 — Component-Level Analysis

In addition to the global severity histogram and burst detection, the analyzer produces a per-component breakdown. For each distinct component seen in the log:

**Component summary record:**
- `component_name`: the slog2 buffer name
- `entry_count`: total entries from this component
- `severity_distribution`: per-severity counts
- `error_rate_per_minute`: (ERROR + CRITICAL count) / (time span minutes) — normalized rate
- `first_seen_ms`: timestamp of first entry from this component
- `last_seen_ms`: timestamp of last entry from this component
- `component_verdict`: HEALTHY / DEGRADED / CRITICAL computed independently for each component using the same verdict algorithm but with only that component's entries as input
- `top_error_patterns`: the top 3 dominant error message patterns from this component (using the same normalization and grouping algorithm as burst detection's dominant pattern extraction)

The per-component analysis allows the developer to quickly identify whether a system-level DEGRADED verdict is caused by a single misbehaving component or by systemic failure across all components.

---

### 7.2.6 — Rate Trend Analysis

Beyond the burst detector (which finds short-duration spikes), the rate trend analyzer examines the overall trajectory of error rates across the full log session.

The timeline is divided into 10 equal time buckets (independent of the histogram's 20 buckets). For each bucket, the ERROR+CRITICAL message rate (messages per minute) is computed. A linear least-squares regression is fit to these 10 rate values, producing:

- `trend_slope`: the rate of change of error rate per minute, in (errors/minute)/minute. A positive slope indicates the system is degrading over time; a negative slope indicates recovery.
- `trend_direction`: INCREASING / STABLE / DECREASING based on slope magnitude thresholds (|slope| < 0.1 = STABLE; slope ≥ 0.1 = INCREASING; slope ≤ -0.1 = DECREASING)
- `r_squared`: goodness of fit (0.0 to 1.0). Low R² means the error rate is erratic rather than trending.

The trend is reported in the analysis summary and contributes to the verdict (INCREASING trend contributes to the DEGRADED → CRITICAL escalation check in the verdict algorithm).

The linear regression uses the standard closed-form formulas:
- `slope = (N·Σxy - Σx·Σy) / (N·Σx² - (Σx)²)`
- `intercept = (Σy - slope·Σx) / N`
- Computed on integer bucket indices (x = 0..9) and error rate values (y), using 64-bit floating point throughout

---

### 7.2.7 — Log Analyzer Report Structure

**Section 1 — Session Summary**
Source path, session time span (in ms and human-readable duration), total entries parsed, component count, parse warning count (if any), and the top-level verdict: ✅ **HEALTHY** / 🟡 **DEGRADED** / 🔴 **CRITICAL**, with confidence level and the specific trigger(s) that produced the verdict.

**Section 2 — Severity Histogram**
A table showing severity level, total count, percentage of total, and a simple ASCII bar proportional to count:

```
Severity    Count  Pct    Bar
CRITICAL        1   0.1%  █
ERROR          23   2.3%  ████
WARNING        67   6.7%  █████████████
NOTICE         44   4.4%  ████████
INFO          832  83.2%  ████████████████████████████████████████████████
DEBUG1         33   3.3%  ██████
DEBUG2          0   0.0%
```

**Section 3 — Timeline Chart**
A 20-bucket timeline chart rendered as an ASCII sparkline showing message volume per bucket, with ERROR/CRITICAL contributions highlighted:

```
Time →  [0s          15s          30s          45s          60s]
Total   ▁▂▃▃▄▄▄▅▅▅▆▆▆▆▅▅▄▄▄▃
Error   ░░░░░░░░░███████████░░
                 ↑ Burst detected: 14:23–14:38
```

(In terminal mode, ERROR bars are rendered in red; in Markdown/HTML, they are represented via table cells with intensity values.)

**Section 4 — Burst Events**
One block per detected burst event:

```
🔴 BURST EVENT  [14:23.045 – 14:38.112]
   Duration:    15,067 ms
   Error count: 23 messages (15.3 errors/second)
   Components:  myapp, io-sock
   First msg:   "connection refused: failed to connect to 10.0.0.1:8080"
   Dominant:    "connection refused: failed to connect to <N>:<N>" (19 occurrences)
   
   Impact:      High-frequency connection failure — likely network target
                unavailable or connection pool exhausted.
```

**Section 5 — Per-Component Analysis**
A summary table followed by per-component detail blocks for any component that is not HEALTHY:

```
Component       Entries  Errors  Rate/min  Verdict
io-sock          342       0      0.0      ✅ HEALTHY
slogger2          23       0      0.0      ✅ HEALTHY
myapp            634      23      3.8      🔴 CRITICAL
```

For each non-HEALTHY component, a detail block shows:
- Severity distribution table
- Top 3 error patterns (normalized message text + count)
- Component-level verdict trigger

**Section 6 — Rate Trend**
Trend direction, slope value, R² goodness of fit, and a one-line interpretation:

```
Error Rate Trend: 📈 INCREASING  (slope: +2.3 errors/min/min, R²: 0.87)
Interpretation:   Error rate is accelerating with high confidence.
                  The system may be approaching failure — collect a
                  longer log sample or restart the suspect component.
```

---

## Sub-Phase 7.3 — Shared Infrastructure Between 7A and 7B

Both tools share the following infrastructure components defined in Phase 1's core library:

### Report Data Model

Both tools serialize their findings and summaries into the same `Report` struct defined in the shared output module. The `Report` struct carries: a `tool_id` (string: `"analyze-buildfile"` or `"analyze-logs"`), a `verdict` (tool-specific enum serialized as string), a `summary` block (tool-specific key-value metadata), and a `findings` array (for 7A) or `analysis_sections` array (for 7B). The same four-format renderer (terminal, Markdown, HTML, JSON) handles both tools without modification.

### Verdict Display

Both tools use the shared verdict display algorithm: a large-print colored verdict line at the top of Section 1, followed by the specific triggers that caused the verdict. This consistent presentation across all `foundry` tools establishes a recognizable visual language for the judge demo.

### CI Mode Infrastructure

Both tools use the shared CI mode handler: JSON-only output, structured exit codes, GitHub Actions annotation emission. The only tool-specific element is the exit code mapping (defined in Sub-Phase 7.0 for each tool).

---

## Sub-Phase 7.4 — Integration With Other Foundry Modules

**Integration with `foundry scaffold`:**
When `foundry scaffold buildfile` is a supported scaffold type (or when any scaffold template generates a buildfile), the generated buildfile is automatically passed through the buildfile linter as the final step of scaffold generation. If linting produces any ERROR findings, the scaffold command fails with an explanation rather than delivering a broken buildfile silently. If it produces WARNINGs, they are shown with a note that the developer should address them before deploying to hardware.

**Integration with `foundry qemu`:**
When `foundry qemu boot` is invoked, if a buildfile was used to construct the image being booted (detected via a `.foundry-build-manifest` file created by the build step), `foundry qemu boot` optionally runs `foundry analyze buildfile` on that buildfile first and shows any ERROR findings as a boot-time warning. The developer can proceed anyway, but is informed.

**Integration with `foundry trace` (Phase 9):**
`foundry trace summary` pulls log data from the QEMU instance via SCP and passes it to `foundry analyze logs` for the full analysis rather than duplicating log analysis logic. The trace module is responsible for data collection; the analyze module is responsible for analysis. This division prevents logic duplication and means the log analysis quality in `foundry trace` is identical to what a user gets when calling `foundry analyze logs` directly.

**Integration with `foundry dashboard` (Phase 10):**
The dashboard's right panel (Build Results) shows the most recent buildfile analysis verdict and the most recent log analysis verdict as live-updating status cells. These are populated by running both analyzers on a schedule (every 30 seconds for log analysis in watch mode, once per build for buildfile analysis) and reading their JSON output.

---

## Sub-Phase 7.5 — Performance Architecture

### Buildfile Linter Performance

The buildfile parser and rule executor are single-threaded because buildfiles are small (typically under 500 lines for most embedded projects, rarely exceeding 2,000 lines even for complex multi-module images). The full parse + rule execution cycle for a 500-line buildfile with 10 included files and 50 rules completes in under 100ms. No parallelization is required.

The capabilities database lookup (used by Rule BF-SEC-001 and BF-SEC-002) uses a precomputed hash map keyed by executable basename for O(1) average-case lookup per service invocation. The did-you-mean Levenshtein computation (Rule BF-SEC-005) runs only when an unknown ability name is found, which is a rare event in correctly-written buildfiles.

### Log Analyzer Performance

The log parser reads the input file line by line using a buffered reader, processing each line in constant time. For a 10MB log file containing approximately 200,000 entries, the parse phase completes in under 2 seconds.

The burst detection sliding window algorithm runs in O(N) time where N is the number of ERROR+CRITICAL entries (typically a small fraction of total entries). For 10,000 error entries in a 200,000-entry log, burst detection completes in under 50ms.

The rate trend linear regression runs on 10 data points and is O(1). The per-component analysis makes a second pass through the entry list (O(N) where N = total entries) and is bounded by the same parse time.

For very large log files (>100MB), the analyzer streams entries through the histogram builder and burst detector without loading all entries into memory simultaneously. Only the burst detector's current sliding window (at most `burst_threshold` entries) and the per-component summary aggregation need to be held in memory at once.

---

## Definition of Done — Phase 7

Phase 7 is complete when every condition below is verified:

**Buildfile Parser:**
A synthetic buildfile containing all five section types (`[image]`, `[virtual]`, `+script`, `+script_postload`, `+defaults`), three `%include` directives, one `%ifdef` conditional block, and three line continuations is parsed without errors into a correct ABT. The ABT node count matches the expected structure. Include resolution correctly grafts the included file's nodes at the include site with correct physical line numbers.

**Buildfile Parser Error Recovery:**
A buildfile with 3 intentionally malformed lines produces 3 parse errors (one per malformed line) and continues to produce correct ABT nodes for all correctly-formed lines. The parser does not stop at the first error.

**All Rule Categories Implemented:**
All five rule categories (DEP, SEC, SVC, STR, BP) are implemented. Category DEP has ≥ 7 rules. Category SEC has ≥ 5 rules, including the capabilities database lookup. Category SVC has ≥ 6 rules. Category STR has ≥ 5 rules. Category BP has ≥ 4 rules.

**Capabilities Database Functional:**
The built-in capabilities database contains entries for at least: `slogger2`, `io-sock`, `io-blk`, `pipe`, `random`, `mqueue`, `devc-pty`, `sshd`, `pci-server`. Rule BF-SEC-001 correctly detects a missing ability for each of these services in a synthetic buildfile.

**Did-You-Mean Working:**
A synthetic buildfile containing the ability `net_cofig` (typo for `net_config`) triggers BF-SEC-005 with a "did you mean: net_config?" suggestion. An ability name more than 2 edit distances from any known ability produces no suggestion.

**Service Ordering Detection:**
A synthetic buildfile with `myapp` starting before `slogger2` in the `+script` section triggers BF-SVC-002 (slogger2 started too late). A synthetic buildfile with `io-sock` before `random` triggers BF-SVC-005.

**Buildfile Report — All Formats:**
`foundry analyze buildfile` on a synthetic buildfile with known findings produces correct output in all four formats. The terminal format shows the Capability Summary Table and Service Startup Order sections. The JSON format passes schema validation. The HTML format is self-contained with working `<details>/<summary>` collapse elements.

**Buildfile CI Mode:**
With `--ci`, a clean buildfile returns exit code 0. A buildfile with ERROR findings returns exit code 1. A completely unparseable file returns exit code 2.

**slog2 Parser:**
A synthetic `slog2info` output file containing all 8 severity levels, continuation lines, header lines, and 2 deliberately malformed lines is parsed correctly. All well-formed entries produce `LogEntry` records with correct fields. The two malformed lines produce `ParseWarning` records and do not cause the parser to stop. Continuation lines are appended to the previous entry's message text.

**Severity Histogram Correct:**
Running `foundry analyze logs` on a synthetic log file with known counts produces a histogram that matches the known counts exactly for all 8 severity levels. Severity levels with 0 entries appear in the histogram with count 0.

**Timeline Buckets Correct:**
A synthetic log file with 100 entries uniformly distributed over 100 seconds produces 20 timeline buckets each containing 5 entries (±1 for rounding). The bucket boundary computation correctly handles log files where the last entry is not at a round millisecond boundary.

**Burst Detection Correct:**
A synthetic log file with 20 ERROR entries clustered within a 30-second window (above the default burst threshold of 10), surrounded by sparse ERROR entries, produces exactly 1 burst event. The burst event's `first_message` matches the first entry in the dense cluster. The dominant pattern correctly identifies the most common normalized message prefix. Sparse background errors outside the window do not produce additional burst events.

**Dominant Pattern Extraction:**
A burst window containing 15 entries, 12 of which have the message "connection refused: failed to connect to 10.0.0.1:8080" (with varying port numbers), produces a dominant pattern of "connection refused: failed to connect to \<N\>:\<N\>" with count 12.

**Health Verdict Algorithm — All Branches Verified:**
- A log file with zero ERROR or CRITICAL messages → HEALTHY
- A log file with 1 ERROR message, no burst → DEGRADED
- A log file with 1 CRITICAL message → CRITICAL (critical_threshold=1)
- A log file with a detected burst event → DEGRADED (or CRITICAL if other triggers present)
- A log file with error rate accelerating across last 10% vs first 10% by 3× → CRITICAL
- A log file with ≥ 5 components each contributing at least 1 ERROR → CRITICAL

**Rate Trend Analysis:**
A synthetic log file with ERROR rates of [1, 2, 3, 4, 5, 6, 7, 8, 9, 10] errors/minute in 10 equal buckets produces `trend_slope ≈ 1.0` and `r_squared ≈ 1.0` (perfect linear fit). A log file with constant ERROR rate produces `trend_slope ≈ 0.0` and `trend_direction = STABLE`.

**Per-Component Analysis:**
A synthetic log with 3 distinct components, one of which has only INFO messages and two of which have ERROR messages, produces a component table where the INFO-only component is HEALTHY and the other two are DEGRADED. The top error patterns for each non-HEALTHY component are correct.

**Log Analyzer Report — All Formats:**
`foundry analyze logs` produces correct output in all four formats. The terminal format shows the ASCII histogram, timeline chart, and burst event blocks. The JSON output validates against the documented schema. The HTML output has collapsible sections.

**Log Analyzer CI Mode:**
Exit code 0 for HEALTHY, 1 for DEGRADED, 2 for CRITICAL, 3 for parse failure. Verified with synthetic inputs for each case.

**Integration with foundry trace:**
`foundry trace summary` calls `foundry analyze logs` on the collected log data and displays the result without duplicating analysis logic. Verified by tracing through the trace module's call path.

**Performance:**
Buildfile linter completes in under 100ms on a 500-line buildfile with 10 included files. Log analyzer completes in under 5 seconds on a 10MB log file (~200,000 entries). Both verified on the demo machine.

**Demo-ready:**
`foundry analyze buildfile ./demo/demo.buildfile` produces a report with at least 2 🔴 ERROR findings and 2 🟡 WARNING findings spanning at least 3 rule categories, completing in under 1 second, suitable for the 2:45–2:55 segment of the demo script. `foundry analyze logs ./demo/demo.log` produces a 🔴 CRITICAL verdict with at least 1 detected burst event and a correctly populated severity histogram, completing in under 2 seconds.