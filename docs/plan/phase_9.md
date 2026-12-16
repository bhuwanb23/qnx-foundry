# Phase 9 — `foundry trace` (Tracelogger Integration)

---

## Purpose & Strategic Position

`foundry trace` is a deliberately scoped module. It does exactly three things: starts a tracelogger capture session on a live QNX target, retrieves the resulting kernel event file, and produces a concise analysis. It does not attempt to be a full-featured trace analysis workbench. That is the lane with 11+ near-identical submissions competing for the same prize. This module's strategic purpose is different and precise: it demonstrates that QNX Foundry understands and integrates with QNX-specific kernel tracing infrastructure — knowledge that earns qualification for the **Best QNX-specific Tech bonus prize** — while deliberately stopping short of the depth that would require competing head-to-head with submissions whose entire project is a trace analyzer.

The qualification logic is sound. The Best QNX-specific Tech bonus rewards submissions that demonstrate genuine QNX-native technical knowledge not replicable with generic tools. `foundry trace` does this by: invoking `tracelogger` correctly on a live QNX Neutrino target with the right flags for the right duration, retrieving a binary `.kev` file (a format entirely specific to QNX's kernel event trace subsystem), invoking `traceprinter` to decode the binary format, parsing the resulting output with a parser that understands QNX trace event codes, and producing a verdict based on event-type distribution. No one writing a Linux tool, a Python wrapper, or a generic performance monitor can claim this. The bonus is earned by breadth of genuine QNX knowledge across the platform, not by depth in a single narrow lane — and `foundry trace` contributes to that breadth without changing the competitive positioning.

The module is exposed as three sub-commands under `foundry trace`:

```
foundry trace capture [name] [flags]
foundry trace summary <kev-file> [flags]
foundry trace check   <kev-file> [flags]
```

---

## Sub-Phase 9.0 — Command Interface

### Parent Command

`foundry trace` with no sub-command prints help listing all three sub-commands, their one-line descriptions, and an example showing the common end-to-end usage pattern: `foundry trace capture`, then `foundry trace check` on the retrieved file.

### Sub-Command A: `foundry trace capture`

```
foundry trace capture [instance-name] [flags]
```

Starts a tracelogger session on the named QEMU instance (or a physical target specified via `--host`), runs it for the configured duration, retrieves the resulting `.kev` file to the host, and prints the local path of the retrieved file. The retrieved file is what `foundry trace summary` and `foundry trace check` consume.

**`[instance-name]`** (optional positional): The foundry QEMU instance to capture from. When omitted, uses `default`. When `--host` is specified, this argument is ignored.

**`--host <user@host:port>`** (optional): Instead of reading SSH connection details from the foundry QEMU state file, connect to this explicitly specified target. Format is `user@hostname:port` or `user@hostname` (port 22). This allows `foundry trace` to work against a physical QNX board or a manually-managed VM, not just foundry-managed QEMU instances.

**`--duration <seconds>`** (optional): How long to run tracelogger before stopping. Default 10 seconds. Minimum 1. Maximum 300 (5 minutes — longer captures produce files too large for the summary and check commands to process interactively). When the duration exceeds 60 seconds, a warning is shown: "Long captures produce large .kev files. Consider using --duration 10 for initial diagnostic captures."

**`--events <event-spec>`** (optional, repeatable): Tracelogger event class filter. Each value corresponds to a tracelogger event class (described in Sub-Phase 9.1). When omitted, the default event set is used. Can be specified multiple times to enable multiple non-default classes.

**`--output-dir <path>`** (optional): Directory on the host where the retrieved `.kev` file is saved. Default: the current working directory. The filename is auto-generated as `trace-<instance-name>-<timestamp>.kev`.

**`--remote-path <path>`** (optional): Path on the QNX target where tracelogger writes its `.kev` file. Default: `/tmp/foundry-trace.kev`. This path must be writable without root on a standard QNX 8.0 image — `/tmp` satisfies this requirement.

**`--no-retrieve`** (optional flag): Run tracelogger on the target and leave the `.kev` file there without retrieving it. Used when the developer wants to retrieve the file manually or when the file is too large to SCP efficiently.

**`--traceprinter-path <path>`** (optional): Override the path to the `traceprinter` binary on the host. By default, `traceprinter` is expected to be on `PATH` or at a known location within the QNX SDP installation (`$QNX_HOST/usr/bin/traceprinter`).

### Sub-Command B: `foundry trace summary`

```
foundry trace summary <kev-file> [flags]
```

Reads a `.kev` file (either previously captured or provided directly) and produces a statistical summary: event count, session duration, top event types by count, and a simple timeline view.

**`<kev-file>`** (required positional): Path to the `.kev` file to analyze. Must exist and be readable. If the file is not a valid QNX kernel event file (detected by magic bytes), the command fails immediately with a clear error rather than producing garbled output.

**`--format [terminal|markdown|json]`**: Output format. Terminal is default. HTML is not offered for `summary` — this is a quick-look command, not a report generator.

**`--top-n <n>`** (optional): Number of top event types to show in the event type breakdown. Default 10.

**`--traceprinter-path <path>`** (optional): Override path to the `traceprinter` binary.

### Sub-Command C: `foundry trace check`

```
foundry trace check <kev-file> [flags]
```

Reads a `.kev` file and runs the anomaly detection algorithm, returning one of three verdicts: NORMAL, WARNING, or ANOMALY. This is the primary output that qualifies the module for the Best QNX-specific Tech bonus — it demonstrates understanding of what QNX kernel event patterns indicate system health.

**`<kev-file>`** (required positional): Path to the `.kev` file to analyze.

**`--format [terminal|json]`**: Output format. JSON is the primary machine-readable format for CI integration. Terminal is default for interactive use.

**`--ci`**: Forces JSON output. Exit code 0 for NORMAL, exit code 1 for WARNING, exit code 2 for ANOMALY, exit code 3 for parse failure.

**`--traceprinter-path <path>`** (optional): Override path to `traceprinter`.

---

## Sub-Phase 9.1 — QNX Tracelogger Background

### What Tracelogger Is

The QNX Neutrino RTOS kernel contains an instrumented path — `procnto-smp-instr` — that can emit kernel events into a ring buffer as the system runs. These events cover scheduler decisions (context switches, thread state changes), interrupt arrivals and completions, kernel call entries and exits, timer expirations, and pulse deliveries. The `tracelogger` utility controls this capture subsystem: it sets the ring buffer size, enables specified event classes, starts capture, runs for a specified duration or until stopped, and writes the ring buffer contents to a binary `.kev` file on the target filesystem.

`.kev` files are in a binary format defined entirely by QNX. The format is not publicly documented in a machine-readable schema — it is understood only by `traceprinter`, the QNX-provided tool that reads `.kev` files and produces human-readable or structured text output.

`traceprinter` runs on the host (as a QNX SDP host tool, available in `$QNX_HOST/usr/bin/`), not on the target. The workflow is always: capture on target → transfer `.kev` to host → run `traceprinter` on host → parse `traceprinter` output for analysis.

### Event Classes Relevant to This Module

Tracelogger organizes events into named classes. The ones relevant to `foundry trace` are:

**SCHEDULER class** (`_NTO_TRACE_CLASSTIME`): Covers context switches, thread state transitions (READY → RUNNING → BLOCKED), and CPU idle entry/exit. These events are the most informative for detecting system-level issues — high context switch rates indicate over-scheduling, long thread blocking periods indicate resource contention.

**INTERRUPT class** (`_NTO_TRACE_CLASSINTR`): Records interrupt arrivals (which IRQ, at what timestamp) and interrupt handler completions (duration of interrupt service). Long interrupt handler durations are the most common source of real-time latency violations.

**PROCESS class** (`_NTO_TRACE_CLASSPROC`): Process creation, destruction, and exec events. High rates of process creation and destruction indicate unexpected subprocess spawning.

**SYSTEM class** (`_NTO_TRACE_CLASSSYSTEM`): System calls (kernel call entries and exits), timer events, and pulse deliveries. High system call rates from a single thread indicate a busy-wait or polling anti-pattern.

**KER class** (`_NTO_TRACE_CLASSKER`): Kernel error events — invalid memory accesses intercepted by the kernel, capability violations, and other kernel-detected faults. Any event in this class is a signal requiring investigation.

### Default Event Set

When `--events` is not specified, `foundry trace capture` enables the following event classes by default:

- SCHEDULER: enabled — provides the essential context switch and thread state data
- INTERRUPT: enabled — provides interrupt timing data
- KER: enabled — catches kernel errors
- SYSTEM: disabled by default (verbose — enables system call tracing which produces very high event volumes for typical workloads, potentially dominating the ring buffer)
- PROCESS: disabled by default (low event rate, less informative for short captures)

The rationale for this default: a 10-second default capture with SCHEDULER + INTERRUPT + KER enabled produces a `.kev` file of approximately 1–10MB depending on system activity level, which is fast to transfer via SCP and fast to process with `traceprinter`. Enabling SYSTEM would multiply file size by 5–20× for a typical active system.

---

## Sub-Phase 9.2 — `foundry trace capture` — Full Capture Sequence

The capture sub-command orchestrates five sequential stages. Each stage must complete before the next begins — unlike some other foundry modules, there is no parallelism here because each stage depends on the output of the previous one.

### Stage 1: SSH Connection Resolution

Determine the SSH connection parameters for the target:

**QEMU instance path:** Read the state file for the named instance from the foundry instances directory (as described in Phase 8, Sub-Phase 8.1). Extract `ssh_port`. The host is always `127.0.0.1` for QEMU instances. The user is from the state file's configured user (default `root`). If the state file does not exist or the instance status is not `READY`, fail immediately with: "Instance '<name>' is not running. Start it with `foundry qemu boot <name>`."

**Explicit host path:** When `--host` is specified, parse the `user@host:port` string directly. No state file is consulted. The user, host, and port are used exactly as specified.

Verify connectivity before proceeding by attempting a lightweight SSH command: `ssh <flags> <target> "echo foundry-trace-ready"`. If this command does not return the string `foundry-trace-ready` within 5 seconds, the capture fails at Stage 1 with: "Cannot connect to target. Check that SSH is available on the target and that the connection details are correct."

### Stage 2: Remote Capability Check

Before starting a trace, verify that the target environment supports tracelogger. Run via SSH:

```
ssh <flags> <target> "ls /proc/boot/tracelogger && echo OK"
```

This checks whether `tracelogger` is present in the boot image. If it is not found, fail with:

```
❌ Capture failed: tracelogger not found in /proc/boot/ on the target.

   The QNX image must include tracelogger and must use an instrumented
   process manager (procnto-smp-instr) to support kernel event capture.

   Add to your buildfile:
     [+script]
     ...
     /proc/boot/tracelogger = /bin/tracelogger
```

Also verify that the running process manager is instrumented by checking:

```
ssh <flags> <target> "pidin info | grep procnto"
```

Parse the output for `procnto-smp-instr`. If the non-instrumented `procnto` or `procnto-smp` is running instead, the kernel will not emit trace events — emit a WARNING in the capture output but do not fail: "Target is running a non-instrumented process manager. Kernel event capture requires procnto-smp-instr. Continuing — the .kev file may be empty."

### Stage 3: tracelogger Invocation on Target

Construct and execute the tracelogger command on the target via SSH. The command must:
- Enable the specified event classes
- Set an appropriate ring buffer size
- Run for exactly `--duration` seconds
- Write output to `--remote-path`
- Exit cleanly

#### tracelogger Command Construction

The base command structure:

```
tracelogger -f <remote-path> -s <buffer-size> <event-class-flags> -S <duration-ms>
```

Where:

**`-f <remote-path>`**: Output file path. Uses the value of `--remote-path` (default `/tmp/foundry-trace.kev`).

**`-s <buffer-size>`**: Ring buffer size in kilobytes. Computed as `max(512, duration_seconds × 128)`. The 128 KB/second rate is calibrated for the default event set (SCHEDULER + INTERRUPT + KER) on a moderately active QNX system. This heuristic prevents the ring buffer from filling before the capture duration elapses (which causes tracelogger to overwrite old events) while not allocating more memory than needed.

**Event class flags**: Translated from the enabled event class list:
- SCHEDULER enabled → `-E sched` or the equivalent tracelogger flag for the class
- INTERRUPT enabled → `-E intr`
- KER enabled → `-E ker`
- SYSTEM enabled → `-E system`
- PROCESS enabled → `-E proc`

The specific tracelogger flag names are version-dependent across QNX SDP releases. The module maintains a small mapping table from canonical class names (SCHEDULER, INTERRUPT, etc.) to the flag string used in SDP 8.0's tracelogger. If the QNX version on the target differs from 8.0 (detected during Stage 2 via `uname -r`), the mapping table has fallback entries for SDP 7.1 tracelogger flag syntax.

**`-S <duration-ms>`**: Stop after `duration_seconds × 1000` milliseconds. This is the tracelogger flag for timed capture. The `-S` flag is preferred over sending SIGINT after a timeout because SIGINT can race with the final ring buffer flush — `-S` causes tracelogger to flush the buffer before exiting.

The full SSH invocation wraps the tracelogger command in a timeout guard on the host side as well, to ensure the SSH subprocess does not hang indefinitely if tracelogger itself fails:

```
ssh -o ConnectTimeout=5 <other-flags> <target> \
  "tracelogger -f /tmp/foundry-trace.kev -s 1280 -E sched -E intr -E ker -S 10000"
```

The SSH subprocess has a host-side timeout of `duration_seconds + 15` seconds (the extra 15 seconds allows for tracelogger startup, ring buffer flush, and file write before the host-side timeout fires).

#### Progress Display During Capture

While the SSH subprocess is running, the terminal shows a live countdown using `indicatif`:

```
⏱  Capturing kernel events on instance 'default' (10 seconds)
   [████████████░░░░░░░░] 7.3s / 10.0s
   Target: root@127.0.0.1:10022
   Output: /tmp/foundry-trace.kev
   Events: SCHEDULER, INTERRUPT, KER
```

The countdown updates every 100ms by computing elapsed time since the SSH subprocess was spawned. It does not read back any data from the target during the capture — the progress is purely time-based.

#### Capture Completion Detection

After the SSH subprocess exits:

- **Exit code 0**: tracelogger completed successfully and the `.kev` file should be present on the target. Proceed to Stage 4.
- **Exit code non-zero**: tracelogger failed. The SSH subprocess's captured stderr is shown verbatim. Common causes: permission denied writing to `/tmp`, process manager not instrumented (kernel returns errors on tracelogger start), or insufficient memory for the ring buffer. The command fails here with the tracelogger stderr included.
- **Host-side timeout triggered**: The SSH subprocess was killed by the host-side timeout. This indicates tracelogger did not exit cleanly. Attempt Stage 4 (file retrieval) anyway — a partial `.kev` file may still be useful, and `traceprinter` handles truncated files with a warning.

### Stage 4: `.kev` File Retrieval

After tracelogger has exited, retrieve the `.kev` file from the target to the host using SCP. This uses the same SSH infrastructure as Phase 8's deploy operation:

```
scp -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
    -o LogLevel=ERROR -P <ssh_port> \
    root@127.0.0.1:<remote-path> <local-output-path>
```

Where `<local-output-path>` is constructed as:
`<output-dir>/trace-<instance-name>-<YYYYMMDD-HHMMSS>.kev`

The timestamp is the UTC time when the capture started (from before Stage 3), not the retrieval time. This makes the filename meaningful: it describes when the trace was taken.

**File size check before retrieval:** Run `ssh <target> "ls -la <remote-path>"` to get the file size before SCP. If the file size is 0 bytes, fail with: "tracelogger produced an empty .kev file. The process manager may not be instrumented or the event classes produced no events in <duration> seconds." If the file size is > 100MB, warn: "Large .kev file (<size> MB) — SCP transfer may take a moment."

**Retrieval progress**: For files > 1MB, display an SCP transfer progress bar using `indicatif`. SCP progress is captured by parsing SCP's output (SCP with `-v` suppressed by `-o LogLevel=ERROR`, but SCP writes transfer progress to stderr in a parseable format when the destination is not a pipe — when this is unreliable, fall back to periodic `stat` calls on the destination file to show growing size).

**After successful retrieval**: Optionally clean up the remote file by running `ssh <target> "rm -f <remote-path>"`. This cleanup is done by default to avoid accumulating stale `.kev` files in `/tmp` on the target. The `--no-retrieve` flag also implies `--no-cleanup` — when not retrieving, the file is left for the developer to manage.

### Stage 5: Verification and Output

After retrieval:

1. Verify the local file is not empty and begins with the QNX kernel event file magic bytes. The magic bytes for QNX `.kev` files are the first 4 bytes of the traceprinter-readable format — a known sequence that identifies the file as a valid binary event trace. If verification fails, report: "Retrieved file does not appear to be a valid QNX kernel event file. The capture may have been corrupted or incomplete."

2. Print the success summary:

```
✅ Capture complete
   Duration:    10.0 seconds
   File:        ./trace-default-20261216-091423.kev
   Size:        2.3 MB (2,412,544 bytes)
   Retrieved:   0.84s via SCP

   Next steps:
     foundry trace summary ./trace-default-20261216-091423.kev
     foundry trace check   ./trace-default-20261216-091423.kev
```

3. If `--format json` was specified, the output is a JSON object:

```json
{
  "status": "success",
  "kev_file": "./trace-default-20261216-091423.kev",
  "size_bytes": 2412544,
  "capture_duration_s": 10,
  "instance": "default",
  "target": "root@127.0.0.1:10022",
  "event_classes": ["SCHEDULER", "INTERRUPT", "KER"],
  "capture_start_utc": "2026-12-16T09:14:13Z",
  "capture_end_utc": "2026-12-16T09:14:23Z",
  "retrieval_duration_ms": 840
}
```

---

## Sub-Phase 9.3 — traceprinter Invocation and Output Parsing

Both `foundry trace summary` and `foundry trace check` need to analyze the `.kev` file. Neither can read the binary format directly — that is `traceprinter`'s job. Both sub-commands invoke `traceprinter` as a subprocess and parse its text output. This sub-phase defines that invocation and parsing layer, shared between both sub-commands.

### traceprinter Binary Resolution

`traceprinter` is located by checking in this order:

1. The `--traceprinter-path` flag value (if provided)
2. The `QNX_TRACEPRINTER` environment variable
3. `$QNX_HOST/usr/bin/traceprinter` (the standard SDP installation path, using the `QNX_HOST` environment variable)
4. `traceprinter` on the system `PATH`

If none of these locations yields an executable `traceprinter`, both sub-commands fail with:

```
❌ traceprinter not found.

   traceprinter is a QNX SDP host tool required to decode .kev files.
   It is included with QNX SDP 8.0 at: $QNX_HOST/usr/bin/traceprinter

   Run `foundry doctor` to check your QNX SDP installation.
   Or specify the path explicitly: --traceprinter-path /path/to/traceprinter
```

### traceprinter Invocation

`traceprinter` is invoked as:

```
traceprinter -l <kev-file>
```

The `-l` flag produces a detailed listing of all events in the file, one per line, in a text format. Without `-l`, traceprinter produces a summary format that lacks the per-event detail needed for counting and anomaly detection.

The subprocess is run with stdout captured (piped to the foundry process) and stderr discarded (traceprinter emits version information and warnings on stderr that are not part of the event data). The stdout stream is processed line by line as it arrives — the subprocess output is not fully buffered in memory before processing begins. This is important for large `.kev` files where traceprinter output can be hundreds of megabytes.

### traceprinter Output Format

`traceprinter -l` produces lines in a fixed format. Each event line has the structure:

```
<timestamp_ns>  <cpu-id>  <event-class>  <event-type>  [<payload...>]
```

Where:
- `<timestamp_ns>`: nanosecond-precision monotonic timestamp since system boot (a 64-bit integer)
- `<cpu-id>`: which CPU core emitted this event (0-indexed)
- `<event-class>`: the class name (e.g., `SCHED`, `INTR`, `KER`, `SYSTEM`)
- `<event-type>`: the specific event within the class (e.g., `RUNNING`, `WAIT`, `ENTER`, `EXIT`, `HANDLER_ENTER`, `HANDLER_EXIT`)
- `<payload...>`: class-and-type-specific fields (thread ID, process name, IRQ number, etc.)

Non-event lines include: file header lines (beginning with `#`), section separator lines (blank lines or lines containing only dashes), and traceprinter error lines (beginning with `Error:` or `Warning:`).

### Line-by-Line Parser

The parser processes traceprinter output line by line through a state machine with two states: `IN_HEADER` (before the first event line) and `IN_EVENTS` (after the first event line). The transition from `IN_HEADER` to `IN_EVENTS` happens on the first line that successfully parses as an event line.

**Header line processing:**
Lines beginning with `#` during `IN_HEADER` are parsed for session metadata:
- Lines matching `# start: <timestamp_ns>` → record session start timestamp
- Lines matching `# end: <timestamp_ns>` → record session end timestamp
- Lines matching `# cpus: <n>` → record CPU count
- Lines matching `# version: <version>` → record tracelogger version

If the header does not contain explicit start/end timestamps, the session start is inferred as the timestamp of the first event line and the session end as the timestamp of the last event line.

**Event line processing:**
Each event line is split on whitespace into fields. The parser extracts:
- `timestamp_ns` (u64): parsed as a decimal integer
- `cpu_id` (u8): parsed as a small integer
- `event_class` (enum): matched against known class names; unrecognized class names are categorized as `UNKNOWN`
- `event_type` (enum within class): matched against known type names; unrecognized types within a known class are categorized as `UNKNOWN_IN_<CLASS>`
- `payload_raw` (string): the remainder of the line after the first four fields, stored as-is for specific event types that need payload analysis (interrupt handler exit events, which contain handler duration in the payload)

**Parse error handling:**
Lines that cannot be parsed as events (fewer than 4 fields, non-numeric timestamp) are counted as `malformed_lines`. If more than 5% of non-header lines are malformed, a `ParseWarning` is emitted: "traceprinter output contains <N>% malformed lines — results may be incomplete."

### Parsed Event Record

Each successfully parsed line produces a `TraceEvent` struct:

- `timestamp_ns` (u64)
- `cpu_id` (u8)
- `event_class` (TraceEventClass enum)
- `event_type` (TraceEventType enum)
- `payload_raw` (String)

The complete sequence of `TraceEvent` records, the session metadata, and the parse statistics together form the `ParsedTrace` struct, which is the input to both the summary builder and the anomaly checker.

---

## Sub-Phase 9.4 — `foundry trace summary` — Statistical Summary Builder

The summary builder makes a single pass through the `ParsedTrace`'s event sequence and builds four structures in parallel.

### Structure 1: Global Event Counts

A flat count table mapping `(event_class, event_type)` pairs to their total occurrence count across all CPUs and all timestamps. This is a `HashMap<(TraceEventClass, TraceEventType), u64>` populated by incrementing the count for each event in the sequence.

After the full pass, the top-N entries by count are extracted. "Top-N" is determined by sorting the map's entries by count descending and taking the first `--top-n` entries (default 10).

### Structure 2: Per-CPU Event Counts

A secondary count table mapping `cpu_id` to `(event_class, event_type, count)`. This shows whether one CPU core is unusually busier than others — an imbalance that can indicate CPU affinity misconfiguration or a non-parallelized high-frequency interrupt.

### Structure 3: Timeline Buckets

The full trace session is divided into 10 equal-duration time buckets. For each bucket, the total event count is recorded. This produces a coarse timeline showing whether event density is uniform across the session or concentrated in a particular time window.

Bucket width is computed as: `ceil((session_end_ns - session_start_ns) / 10)` nanoseconds.

Events are assigned to buckets by: `bucket_index = (event.timestamp_ns - session_start_ns) / bucket_width`, clamped to `[0, 9]`.

The timeline is rendered as a simple ASCII sparkline in terminal mode: each bucket's count is normalized to a height between 1 and 8, then rendered as one of `▁▂▃▄▅▆▇█`.

### Structure 4: Session Metadata Summary

Computed from the session metadata and the full event sequence:

- `session_duration_ns`: session end timestamp minus session start timestamp
- `session_duration_human`: human-readable form (e.g., "10.234 seconds")
- `total_event_count`: total events parsed
- `events_per_second`: total_event_count / (session_duration_ns / 1_000_000_000.0)
- `cpu_count`: number of distinct CPU IDs seen
- `malformed_line_count` and `malformed_line_pct`
- `classes_seen`: set of distinct event classes present in the file

### Summary Report Rendering

**Terminal output:**

```
━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
QNX Kernel Trace Summary
━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
File:        trace-default-20261216-091423.kev
Duration:    10.234 seconds
Events:      184,291 total (18,007 events/sec)
CPUs:        4 (IDs 0–3)
Classes:     SCHEDULER, INTERRUPT, KER

Event Type Breakdown (top 10):
  #   Class        Type              Count    Pct    Bar
  1   SCHEDULER    RUNNING           71,342  38.7%  ████████████████████████████████████████
  2   SCHEDULER    WAIT              70,891  38.5%  ███████████████████████████████████████
  3   SCHEDULER    DEAD              20,114  10.9%  ███████████
  4   INTERRUPT    HANDLER_ENTER      8,422   4.6%  █████
  5   INTERRUPT    HANDLER_EXIT       8,421   4.6%  █████
  6   SCHEDULER    IDLE               3,201   1.7%  ██
  7   KER          CALL_ENTRY           512   0.3%  
  8   KER          CALL_EXIT            511   0.3%  
  9   KER          ERROR                  4  <0.1%  
  10  INTERRUPT    ENTRY                  1  <0.1%  

Timeline (10 equal buckets, 1.023s each):
  [▃▄▄▅▆▇███▆]  peak: bucket 7-8 (7.16–8.19s)

Per-CPU Distribution:
  CPU 0:  47,221 events (25.6%)
  CPU 1:  48,103 events (26.1%)
  CPU 2:  45,881 events (24.9%)
  CPU 3:  43,086 events (23.4%)

━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
```

**JSON output:**

```json
{
  "file": "trace-default-20261216-091423.kev",
  "duration_ns": 10234000000,
  "duration_s": 10.234,
  "total_events": 184291,
  "events_per_second": 18007,
  "cpu_count": 4,
  "classes_seen": ["SCHEDULER", "INTERRUPT", "KER"],
  "malformed_lines": 0,
  "top_event_types": [
    {"class": "SCHEDULER", "type": "RUNNING",        "count": 71342, "pct": 38.7},
    {"class": "SCHEDULER", "type": "WAIT",           "count": 70891, "pct": 38.5},
    {"class": "SCHEDULER", "type": "DEAD",           "count": 20114, "pct": 10.9},
    {"class": "INTERRUPT", "type": "HANDLER_ENTER",  "count":  8422, "pct":  4.6},
    {"class": "INTERRUPT", "type": "HANDLER_EXIT",   "count":  8421, "pct":  4.6},
    {"class": "SCHEDULER", "type": "IDLE",           "count":  3201, "pct":  1.7},
    {"class": "KER",       "type": "CALL_ENTRY",     "count":   512, "pct":  0.3},
    {"class": "KER",       "type": "CALL_EXIT",      "count":   511, "pct":  0.3},
    {"class": "KER",       "type": "ERROR",          "count":     4, "pct":  0.0},
    {"class": "INTERRUPT", "type": "ENTRY",          "count":     1, "pct":  0.0}
  ],
  "timeline_buckets": [3, 4, 4, 5, 6, 7, 8, 8, 8, 6],
  "per_cpu": [
    {"cpu_id": 0, "count": 47221, "pct": 25.6},
    {"cpu_id": 1, "count": 48103, "pct": 26.1},
    {"cpu_id": 2, "count": 45881, "pct": 24.9},
    {"cpu_id": 3, "count": 43086, "pct": 23.4}
  ]
}
```

---

## Sub-Phase 9.5 — `foundry trace check` — Anomaly Detection Algorithm

The anomaly checker runs a fixed set of checks against the `ParsedTrace`. Each check is independent and produces a finding or no finding. The final verdict is the highest severity among all check findings.

The design principle for these checks is intentional conservatism: **they catch only patterns that are unambiguously problematic in any QNX 8.0 system under any workload**. They do not attempt to infer application-specific performance problems, detect scheduling latency above a user-defined bound, or analyze interrupt response times against a configured deadline. That is what a full trace analyzer does — and that is the saturated lane. These checks catch the class of problems that would cause any embedded system to malfunction: kernel errors, missing interrupt completions, heavily unbalanced CPU utilization, and event rates so extreme they indicate capture infrastructure problems rather than real workload.

### Check 1: Kernel Error Events

**What it checks:** Whether any events of type `KER ERROR` (or any event type whose class is `KER` and whose type indicates an error condition) appear in the trace.

**Algorithm:** Count all events where `event_class == KER` and `event_type` is in the set {`ERROR`, `FAULT`, `VIOLATION`, `CAPABILITY_VIOLATION`}. Any count ≥ 1 triggers this check.

**Finding:** If count ≥ 1:
- Verdict contribution: **ANOMALY**
- Description: "Kernel error events detected"
- Detail: "N kernel error event(s) found. Kernel errors indicate permission violations, capability failures, or memory protection faults. These are always significant in a QNX Neutrino system."
- Payload extraction: For each `KER ERROR` event, extract the payload_raw field and include it in the finding's detail. The payload contains the error code and the PID/TID of the offending thread — the most valuable debugging information in the entire check output.

### Check 2: Unmatched Interrupt Handler Events

**What it checks:** Whether every `INTERRUPT HANDLER_ENTER` event has a corresponding `INTERRUPT HANDLER_EXIT` event.

**Algorithm:**
Make a single pass through all events in timestamp order, maintaining a per-CPU counter of outstanding (entered but not exited) interrupt handlers:

- When `INTERRUPT HANDLER_ENTER` is seen on CPU `c`: increment `outstanding[c]`
- When `INTERRUPT HANDLER_EXIT` is seen on CPU `c`: if `outstanding[c] > 0`, decrement it; if `outstanding[c] == 0`, increment `extra_exits[c]` (an exit without a matching entry — indicates truncated trace at the start)
- After full pass: `total_unmatched_entries = sum(outstanding)`, `total_extra_exits = sum(extra_exits)`

**Finding:**
- If `total_unmatched_entries > 0` **and** the trace was not truncated (session end timestamp is present in the header): verdict contribution **ANOMALY**. Description: "N interrupt handler(s) entered without a corresponding exit — indicates a handler that never returned."
- If `total_unmatched_entries > 0` **and** the trace was truncated (no session end timestamp — tracelogger was killed before it flushed): verdict contribution **WARNING**. Description: "N unmatched interrupt handler entries, but the trace appears truncated — this may be an artifact of capture termination rather than a real anomaly."
- If `total_extra_exits > 0` only: **WARNING**. "Extra interrupt exits without matching entries — trace may have started mid-session."

### Check 3: CPU Utilization Imbalance

**What it checks:** Whether one CPU core is significantly more loaded than others, as measured by its share of SCHEDULER RUNNING events.

**Algorithm:**
Collect per-CPU counts of `SCHEDULER RUNNING` events (not all events — only RUNNING, which indicates a thread was scheduled on that CPU). Compute the total RUNNING events across all CPUs and the per-CPU share as a percentage.

If only 1 CPU is present in the trace (single-core system), skip this check entirely.

For multi-CPU systems, compute:
- `max_cpu_pct`: the percentage of RUNNING events on the busiest CPU
- `min_cpu_pct`: the percentage of RUNNING events on the least busy CPU
- `imbalance_ratio`: `max_cpu_pct / max(min_cpu_pct, 1.0)` — ratio of busiest to least busy

**Thresholds:**
- `imbalance_ratio` ≥ 5.0 (the busiest CPU has 5× more RUNNING events than the least busy): verdict contribution **WARNING**
- `imbalance_ratio` ≥ 10.0: verdict contribution **ANOMALY**

**Finding (if triggered):** "CPU utilization imbalance detected. CPU <id> has <max_pct>% of scheduler RUNNING events vs CPU <id> at <min_pct>%. This may indicate CPU affinity pinning causing uneven load distribution, or all interrupt-driven work being processed on a single core."

**Why this threshold:** A perfectly balanced 4-CPU system would show 25% per CPU. Some imbalance is normal (the kernel itself runs on CPU 0, for example). A 5:1 imbalance (one CPU at 50%, another at 10% in a 4-CPU system) is unusual enough to warrant investigation. A 10:1 imbalance (one CPU at 90%, another at 9%) almost always indicates a configuration problem.

### Check 4: Scheduler Event Rate Anomaly

**What it checks:** Whether the SCHEDULER event rate is so high that it indicates either runaway context switching (typically caused by priority inversion or over-yielding) or so low that the scheduler appears inactive (typically caused by all threads being blocked on external resources or the system being nearly idle).

**Algorithm:**
Compute:
- `sched_running_rate`: count of `SCHEDULER RUNNING` events / session duration in seconds
- `sched_wait_rate`: count of `SCHEDULER WAIT` events / session duration in seconds

**High-rate threshold:**
If `sched_running_rate + sched_wait_rate > 50,000` per second: verdict contribution **WARNING**. This threshold (50,000 context switches/second) is calibrated to be above what any realistic real-time QNX application should produce. A well-designed real-time system typically operates at under 10,000 context switches/second; 50,000+ indicates either a busy-wait loop masquerading as threads (yielding and immediately re-entering), a priority inversion storm, or a runaway high-frequency timer.

If `sched_running_rate + sched_wait_rate > 200,000` per second: verdict contribution **ANOMALY**. At this rate the system is spending more time scheduling than doing useful work.

**Low-rate threshold:**
If total `SCHEDULER RUNNING` count is 0 and session duration is > 2 seconds: verdict contribution **WARNING**. The kernel appears to have been entirely idle or no threads ran during the capture window — unusual for a live system under any real workload.

**Finding (high rate):** "Extremely high context switch rate: <rate> switches/second. Normal real-time QNX systems operate below 10,000/second. Investigate for busy-wait loops, over-yielding patterns, or unintended high-frequency timers."

**Finding (low rate):** "No SCHEDULER RUNNING events in a <duration>-second trace. The system may have been idle or scheduler tracing was not captured correctly."

### Check 5: Interrupt Rate Anomaly

**What it checks:** Whether the interrupt rate is so high that it indicates an interrupt storm or so low that it indicates the system received no interrupts (which may indicate a networking or I/O subsystem problem for a connected system).

**Algorithm:**
Compute: `intr_rate` = count of `INTERRUPT HANDLER_ENTER` events / session duration in seconds.

**High-rate threshold:**
If `intr_rate > 100,000` per second: verdict contribution **WARNING**. 100,000 interrupts/second is the boundary for interrupt storms on most embedded hardware — legitimate high-frequency interrupts (e.g., a 10GbE NIC at line rate) can reach this level, but it warrants noting.

If `intr_rate > 1,000,000` per second: verdict contribution **ANOMALY**. One million interrupts/second is virtually always pathological — either a misconfigured interrupt source is firing continuously, a hardware fault is triggering spurious interrupts, or the interrupt handler is re-arming itself in a loop.

**Zero-interrupt advisory:**
If `intr_rate == 0` and INTERRUPT class was enabled in the capture: verdict contribution: none (this is INFO level, below the minimum verdict threshold). Noted in the check output as: "No interrupts observed. Expected for a purely computational workload; unexpected for a networked or I/O-active system."

### Check 6: Handler Duration Anomaly (Interrupt-Specific)

**What it checks:** Whether any single interrupt handler ran for an unusually long time, indicating a handler performing work that should be deferred to a thread.

**Algorithm:**
This check requires extracting the handler duration from the payload of `INTERRUPT HANDLER_EXIT` events. The traceprinter payload for handler exit events includes the duration in nanoseconds in a field labeled `duration=<ns>` or at a known field position (this field position is verified against SDP 8.0 traceprinter output format).

If the payload format is not parseable (traceprinter version differences), skip this check and note it as "Handler duration data unavailable — traceprinter payload format unrecognized."

For each parseable `INTERRUPT HANDLER_EXIT` event, extract the duration. Compute:
- `max_handler_ns`: the longest handler duration seen
- `p99_handler_ns`: the 99th percentile handler duration (computed by collecting all durations into a sorted Vec and reading the value at index `ceil(0.99 × len)`)
- `long_handler_count`: count of handlers with duration > 1,000,000 ns (1 millisecond)

**Thresholds:**
- `long_handler_count > 0` and `max_handler_ns > 1,000,000` (1ms): verdict contribution **WARNING**. A 1ms interrupt handler is extremely long for a real-time system — most handlers should complete in microseconds.
- `max_handler_ns > 10,000,000` (10ms): verdict contribution **ANOMALY**. A 10ms interrupt handler will cause visible latency jitter on any thread waiting for that interrupt to service an event.

**Finding:** "Long interrupt handler duration detected. Max: <max_ms>ms, P99: <p99_ms>ms. <count> handler(s) exceeded 1ms. Long interrupt handlers cause scheduling latency for all threads with priority below the handler's effective priority."

---

## Sub-Phase 9.6 — Verdict Aggregation

After all six checks complete, the final verdict is determined by the highest severity among all check findings:

| Highest check finding | Final verdict |
|---|---|
| Any ANOMALY finding | 🔴 ANOMALY |
| Any WARNING finding (no ANOMALY) | 🟡 WARNING |
| All checks produced no findings | ✅ NORMAL |

The verdict is displayed prominently at the top of the check output, followed by all check findings (or a "No anomalies detected" message for NORMAL), followed by a summary of which checks were run and which produced no findings.

---

## Sub-Phase 9.7 — `foundry trace check` Report Structure

### Terminal Output

```
━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
QNX Kernel Trace Anomaly Check
━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
File:        trace-default-20261216-091423.kev
Duration:    10.234 seconds
Events:      184,291
Checks run:  6

Verdict:  🟡 WARNING

━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
Findings
━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━

🟡 WARNING  [TC-004]  High context switch rate
   Rate:    62,441 context switches/second
   Threshold: > 50,000/second
   
   Impact:  The system is switching contexts 6× more frequently than
            typical real-time workloads. This may indicate a busy-wait
            loop, an over-yielding thread, or an unintended high-
            frequency timer.

━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
Passed Checks (no findings)
━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━
✅ [TC-001]  Kernel error events      — None detected
✅ [TC-002]  Interrupt handler match  — All 8,421 entries matched
✅ [TC-003]  CPU utilization balance  — Max 26.1%, min 23.4% (ratio 1.1×)
✅ [TC-005]  Interrupt rate           — 842/second (within normal range)
✅ [TC-006]  Handler duration         — Max 42µs, P99 18µs (within normal range)
```

### ANOMALY output example

```
Verdict:  🔴 ANOMALY

🔴 ANOMALY  [TC-001]  Kernel error events detected
   Count:   4 events
   
   Impact:  Kernel errors indicate permission violations, capability
            failures, or memory faults. These are always significant.
   
   Events:
     09:14:14.221  CPU 0  KER ERROR  pid=1234 tid=2  code=EPERM
     09:14:14.221  CPU 0  KER ERROR  pid=1234 tid=2  code=EPERM
     09:14:16.003  CPU 0  KER ERROR  pid=1234 tid=2  code=EPERM
     09:14:19.887  CPU 0  KER ERROR  pid=1234 tid=2  code=EPERM
   
   Likely cause:  Process 1234 is attempting an operation it lacks
                  the ability for. Check its ability declarations in
                  the buildfile (run: foundry analyze buildfile).
```

The cross-reference to `foundry analyze buildfile` in the ANOMALY output is a deliberate integration touch — it connects the trace anomaly to the buildfile linter, demonstrating that the platform components are aware of each other.

### JSON Output

```json
{
  "file": "trace-default-20261216-091423.kev",
  "duration_s": 10.234,
  "total_events": 184291,
  "checks_run": 6,
  "verdict": "WARNING",
  "findings": [
    {
      "check_id": "TC-004",
      "severity": "WARNING",
      "title": "High context switch rate",
      "detail": "62,441 context switches/second exceeds threshold of 50,000",
      "threshold_value": 50000,
      "observed_value": 62441,
      "unit": "switches/second"
    }
  ],
  "passed_checks": [
    {"check_id": "TC-001", "title": "Kernel error events", "detail": "None detected"},
    {"check_id": "TC-002", "title": "Interrupt handler match", "detail": "8421 matched"},
    {"check_id": "TC-003", "title": "CPU utilization balance", "detail": "ratio 1.1x"},
    {"check_id": "TC-005", "title": "Interrupt rate", "detail": "842/second"},
    {"check_id": "TC-006", "title": "Handler duration", "detail": "max 42µs, P99 18µs"}
  ]
}
```

---

## Sub-Phase 9.8 — Integration With Other Foundry Modules

### Integration With `foundry qemu`

`foundry trace capture` reads the QEMU instance state file (Phase 8, Sub-Phase 8.1) to obtain the SSH connection parameters. It does not call any `foundry qemu` sub-command — it reads the state file directly and uses the same SCP invocation pattern defined in Phase 8. This avoids subprocess layering (trace calling qemu calling SSH) while still using the state model correctly.

The SSH flags used by `foundry trace capture` are identical to those in Phase 8: `StrictHostKeyChecking=no`, `UserKnownHostsFile=/dev/null`, `LogLevel=ERROR`, port from state file. This consistency is intentional — a developer reading the foundry source sees one SSH pattern throughout the codebase.

### Integration With `foundry analyze logs`

The integration is directional: `foundry trace` does **not** call `foundry analyze logs`. That would be `foundry analyze logs` calling trace data, which is architecturally inverted. Instead:

`foundry trace capture --also-collect-logs` (an optional flag not in the core scope but noted for stretch goals) could retrieve slog2 output alongside the `.kev` file and invoke `foundry analyze logs` on the collected log — a combined capture+analysis in one command. This is listed in Phase 17 (Stretch Goals) but noted here for completeness.

The documented integration path in Phase 7 (Sub-Phase 7.4) is that `foundry trace summary` passes its parsed data to `foundry analyze logs`'s analysis logic when log data is available. In the implemented form, this means `foundry trace summary` for a `.kev` file that was captured alongside a slog2 log dump produces a combined report. This is optional and triggered only when `--log-file <path>` is passed to `foundry trace summary`.

### Integration With `foundry dashboard` (Phase 10)

The dashboard does not call `foundry trace` automatically — trace captures are explicitly developer-triggered and cannot run on a schedule without consuming QEMU target resources. Instead, the dashboard's Build Results panel shows the most recent `foundry trace check` verdict (if one has been run in the current session), read from a session-scoped cache file written by the check command on completion.

---

## Sub-Phase 9.9 — Performance and Scale Considerations

### traceprinter Output Volume

A 10-second capture with SCHEDULER + INTERRUPT + KER enabled on a moderately active QNX 8.0 system produces approximately 150,000–250,000 events. At roughly 80 bytes per traceprinter output line, this is 12–20 MB of text. Processing this volume line-by-line in a streaming fashion (not buffering all lines before processing) keeps peak memory usage bounded — only the current event plus the per-CPU state for the interrupt match check and the duration Vec for the handler duration check are held in memory simultaneously.

The entire `foundry trace summary` and `foundry trace check` pipeline — traceprinter subprocess + line-by-line parsing + all analysis structures — completes in under 5 seconds for a 10-second capture on a modern development host.

### Traceprinter as a Bottleneck

`traceprinter` itself may be slower than the foundry parsing pipeline on large files. For a 10-second capture this is not a concern — traceprinter processes at approximately 500,000 events/second on modern hardware, so 200,000 events take under 500ms. For longer captures (60-second, 100,000+ events/second system), traceprinter may take 10–30 seconds, during which foundry shows a progress indicator (derived from the byte count of traceprinter's stdout stream vs. the known `.kev` file size, used as a throughput proxy).

### File Size Advisory

The `foundry trace summary` and `foundry trace check` commands emit an advisory when the `.kev` file exceeds 50MB: "Large trace file detected (<size> MB). Analysis may take 30+ seconds. For faster checks, use shorter capture durations (--duration 10)." This sets developer expectations without blocking the operation.

---

## Definition of Done — Phase 9

Phase 9 is complete when every condition below is verified:

**SSH connectivity check functional:**
`foundry trace capture` correctly resolves SSH parameters from a Phase 8 QEMU state file. When the state file does not exist or the instance is not `READY`, the command fails with the correct error message before attempting any SSH connection.

**Remote capability check functional:**
When a mock SSH target returns a successful `ls /proc/boot/tracelogger` response, the capability check passes and Stage 3 proceeds. When the mock returns an error, the command fails with the buildfile suggestion included in the error message.

**tracelogger command construction verified:**
For a 10-second capture with default event classes on x86_64, the constructed SSH command contains: `-f /tmp/foundry-trace.kev`, a buffer size argument, `-E sched`, `-E intr`, `-E ker`, and `-S 10000`. Verified via a dry-run mode or test argument capture.

**Capture progress display:**
During a simulated 10-second capture (SSH subprocess that sleeps 10 seconds), the terminal shows a live countdown that updates at minimum every 500ms and reaches 10.0s at subprocess exit.

**`.kev` file retrieval and verification:**
After a successful mock SSH subprocess exit, the SCP command is constructed with the correct flags and the correct source path. The retrieved file is verified against magic bytes — a file with wrong magic bytes produces the correct error message.

**Local filename format:**
The auto-generated local filename matches `trace-<instance>-<YYYYMMDD-HHMMSS>.kev` with the timestamp representing the capture start time in UTC.

**traceprinter binary resolution:**
When `QNX_HOST=/opt/qnx800/host/linux/x86_64` and `traceprinter` exists at `$QNX_HOST/usr/bin/traceprinter`, it is found and used. When `--traceprinter-path /custom/traceprinter` is specified, that path is used. When neither location has the binary, the error message includes the QNX SDP installation path and the `foundry doctor` reference.

**Parser — all event classes:**
A synthetic traceprinter output file containing events from all five classes (SCHEDULER, INTERRUPT, KER, SYSTEM, PROCESS) with 20 events each is parsed producing 100 `TraceEvent` records with correct class and type assignments.

**Parser — continuation and header lines:**
Header lines beginning with `#` are parsed for session metadata. Non-event lines (blank, separator) are silently skipped. Malformed event lines (too few fields, non-numeric timestamp) increment `malformed_lines` and are not included in `TraceEvent` records.

**Parser — 5% malformed threshold:**
A synthetic traceprinter output file where 6% of non-header lines are malformed produces a `ParseWarning` in the summary output. A file with 4% malformed lines does not.

**Summary — event counts:**
A synthetic trace with known counts (100 SCHEDULER RUNNING, 50 SCHEDULER WAIT, 10 INTERRUPT HANDLER_ENTER, 10 INTERRUPT HANDLER_EXIT, 1 KER ERROR) produces a top-10 table with exactly these counts in rank order.

**Summary — timeline buckets:**
A synthetic trace with 100 events uniformly distributed over 10 seconds produces 10 timeline buckets each containing 10 events (±1 for rounding). The sparkline renders bucket heights proportional to event counts.

**Summary — per-CPU distribution:**
A synthetic trace with 60 events on CPU 0 and 40 events on CPU 1 produces per-CPU counts of 60 (60%) and 40 (40%).

**Summary — JSON output:**
`foundry trace summary --format json` produces valid JSON with all required fields (file, duration_ns, duration_s, total_events, events_per_second, cpu_count, classes_seen, top_event_types, timeline_buckets, per_cpu).

**Check TC-001 — kernel errors:**
A synthetic trace with 1 `KER ERROR` event produces verdict ANOMALY and a finding with the payload content included. A synthetic trace with 0 `KER ERROR` events produces a TC-001 passed entry.

**Check TC-002 — unmatched handlers:**
A synthetic trace with 5 INTERRUPT HANDLER_ENTER and 5 INTERRUPT HANDLER_EXIT events (perfectly matched) produces TC-002 passed. A synthetic trace with 5 ENTER and 4 EXIT events (non-truncated, end timestamp present) produces a TC-002 ANOMALY finding noting 1 unmatched entry.

**Check TC-003 — CPU balance:**
A synthetic trace with CPU 0 having 90 SCHEDULER RUNNING events and CPU 1 having 10 (imbalance ratio 9.0) produces a TC-003 WARNING. A trace with CPU 0 at 60 and CPU 1 at 40 (ratio 1.5) produces TC-003 passed.

**Check TC-004 — high context switch rate:**
A synthetic trace with 600,000 SCHEDULER events (RUNNING + WAIT combined) in 10 seconds (60,000/sec) produces a TC-004 WARNING. A synthetic trace with 100,000 events in 10 seconds (10,000/sec) produces TC-004 passed.

**Check TC-005 — interrupt rate:**
A synthetic trace with 1,100,000 INTERRUPT HANDLER_ENTER events in 10 seconds (110,000/sec, exceeding 100,000 threshold) produces a TC-005 WARNING. A trace with 8,420 in 10 seconds (842/sec) produces TC-005 passed.

**Check TC-006 — handler duration:**
A synthetic trace with one INTERRUPT HANDLER_EXIT event whose payload contains `duration=1500000` (1.5ms, exceeding 1ms threshold) produces a TC-006 WARNING. A trace where all handler durations are below 1ms produces TC-006 passed.

**Verdict aggregation:**
A trace with both a TC-001 ANOMALY finding and a TC-004 WARNING finding produces final verdict ANOMALY (not WARNING). A trace with only TC-004 WARNING produces final verdict WARNING. A trace with no findings produces NORMAL.

**CI exit codes:**
`foundry trace check --ci` returns exit code 0 for a NORMAL verdict, 1 for WARNING, 2 for ANOMALY, 3 when the input file cannot be parsed. All four verified with synthetic inputs.

**GitHub Actions annotations:**
When `CI=true` is in the environment, `foundry trace check --ci` emits `::warning` annotation lines for WARNING findings and `::error` lines for ANOMALY findings on stderr. The annotation format matches GitHub's annotation protocol.

**Integration — QEMU state file reading:**
`foundry trace capture default` reads the state file at the correct path for instance name `default` and extracts `ssh_port`. When a synthetic state file with `ssh_port: 10022` is present, the constructed SCP and SSH commands use port 10022.

**Integration — `foundry analyze` cross-reference:**
When `foundry trace check` produces a TC-001 ANOMALY (kernel error events), the finding text includes a note: "run: foundry analyze buildfile" — verified in the terminal output.

**Demo-ready:**
`foundry trace capture --duration 10 --detach` (or against a demo QEMU instance) completes in under 15 seconds (10s capture + SCP retrieval). `foundry trace summary <file>` completes in under 5 seconds and produces a visually clean table with at least the event breakdown and timeline. `foundry trace check <file>` produces either NORMAL (clean demo system) or WARNING (deliberately planted high context switch rate in the demo workload) in under 5 seconds. All three commands produce terminal output suitable for the 2:45–2:55 demo script segment, which shows all three in rapid succession.