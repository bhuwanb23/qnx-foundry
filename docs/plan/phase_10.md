# Phase 10 — `foundry dashboard` (Live TUI Dashboard)

---

## Purpose & Strategic Position

`foundry dashboard` is the unified live view of everything QNX Foundry is doing and has done. It is a full-screen terminal UI that shows the developer — at a single glance, without switching terminal windows — the health of their QNX development environment, the state of every running QEMU instance, the progress of any active porting job, and the results of the last build cycle. It is updated in real time, responds to keyboard commands, and can launch any other foundry operation without leaving the dashboard.

The strategic purpose of this module is threefold. First, it is the most visually compelling component of the platform — the demo video's 2:30–2:45 segment shows `foundry dashboard` running with all four panels populated, and that image communicates "this is a complete, production-quality developer platform" in a way no amount of CLI output can match. Second, it is the technical proof that everything else in QNX Foundry is modular and composable: the dashboard reads live data from `foundry doctor`, `foundry qemu`, `foundry port`, and the build system without reimplementing any of their logic, demonstrating that the platform's shared state model (state files, JSON outputs, session caches) works as designed. Third, Ratatui at sub-millisecond rendering latency with async data polling is a non-trivial technical demonstration in Rust — it shows the judges that the tech stack choice was genuine and not cosmetic.

There is no equivalent in any competing hackathon submission in the multi-tool/platform lane. Existing tools are narrow utilities. `foundry dashboard` is the capstone that turns a collection of CLI commands into something that looks and feels like an IDE for QNX embedded development.

---

## Sub-Phase 10.0 — Command Interface

### Invocation

```
foundry dashboard [flags]
```

No positional arguments. The dashboard always shows all panels with all data sources active. There are no sub-commands.

### Flags

**`--refresh-ms <ms>`**
Global minimum refresh interval in milliseconds. Default 500. The dashboard re-renders whenever new data arrives from any background poller or whenever a keyboard event is received — this flag sets the minimum time between re-renders to prevent the display from flickering on very fast systems. Minimum accepted value is 100ms. Maximum is 5000ms (5 seconds — below this, the display appears unresponsive).

**`--instance <name>`**
Focus the QEMU Instances panel on a specific named instance by default. When omitted, all known instances are shown. When specified, the named instance appears first in the list and is highlighted.

**`--port-job <id>`**
Focus the Port Job panel on a specific active porting job by job ID (a UUID assigned when `foundry port` starts). When omitted, the most recently started porting job is shown. When no porting job is active, the panel shows the last completed job's final state.

**`--no-doctor`**
Disables the automatic `foundry doctor` refresh that runs every 30 seconds in the background. Useful when the developer knows their environment is healthy and does not want the periodic background check consuming CPU. The Environment Health panel shows the last-known doctor result with a "auto-refresh disabled" note.

**`--theme [dark|light|mono]`**
Color theme. `dark` is default and assumes a dark terminal background. `light` adjusts colors for a white or light-gray background. `mono` disables all color output for terminals that do not support ANSI color. The dashboard detects terminal color support via the `COLORTERM` and `NO_COLOR` environment variables and falls back to `mono` automatically when color is unsupported.

**`--log <path>`**
Write dashboard activity and all background poller output to a log file for debugging. When omitted, nothing is logged to disk. The log file uses the same `tracing-subscriber` JSON format used throughout QNX Foundry.

---

## Sub-Phase 10.1 — Layout Engine

### Terminal Size Detection and Layout Strategy

The dashboard detects the terminal dimensions at startup via crossterm's `terminal::size()` and responds to `Event::Resize(w, h)` to re-layout dynamically when the terminal is resized. All layout computations use the current terminal dimensions as their input — there are no hardcoded pixel values. Minimum supported terminal size is 80 columns × 24 rows. Below this minimum, the dashboard renders a single centered message: "Terminal too small. Resize to at least 80×24 to use the dashboard." and waits for a resize event.

### Panel Grid

The four panels are arranged in a 2×2 grid occupying the full terminal width and all rows except the bottom 3 rows, which are reserved for the action bar. The 2×2 grid is divided as follows:

```
┌─────────────────────────┬─────────────────────────┐
│                         │                         │
│  Panel 1:               │  Panel 2:               │
│  Environment Health     │  QEMU Instances         │
│  (top-left)             │  (top-right)            │
│                         │                         │
├─────────────────────────┼─────────────────────────┤
│                         │                         │
│  Panel 3:               │  Panel 4:               │
│  Port Job Progress      │  Build Results          │
│  (bottom-left)          │  (bottom-right)         │
│                         │                         │
├─────────────────────────┴─────────────────────────┤
│  Action Bar (3 rows)                              │
└───────────────────────────────────────────────────┘
```

**Horizontal split:** The terminal width is divided 50/50 between the left column (Panels 1 and 3) and the right column (Panels 2 and 4). The split is not configurable — a fixed 50/50 split is visually clean and predictable. At terminal widths below 100 columns, the panels are narrow but still functional; below 80 columns, the minimum size warning triggers.

**Vertical split:** The available height (terminal height minus 3 action bar rows) is divided 50/50 between the top row (Panels 1 and 2) and the bottom row (Panels 3 and 4). At very short terminal heights (24–30 rows), the panels are compact but content is condensed rather than hidden — each panel has a minimum content height of 8 rows.

**Border style:** Each panel is enclosed in a rounded Ratatui block with a title. The title bar of each panel shows the panel name and a live data freshness indicator (described in Sub-Phase 10.3). The focused panel (the one most recently interacted with or selected via Tab) has a brighter border color than the unfocused panels.

### Responsive Content Condensation

Each panel implements a responsive content model: it knows how many rows it has available and chooses the most informative content that fits. The panels do not clip content silently — they prioritize the most important information and show a "… and N more" note when content is truncated. The specific condensation rules for each panel are defined in their respective sub-phases.

---

## Sub-Phase 10.2 — Async Architecture and Event Loop

### Core Design: Single Render Loop with Multiple Background Pollers

The dashboard uses a single-threaded Ratatui render loop driven by a Tokio async runtime. All data collection happens in background Tokio tasks that write updates into shared state via async channels. The render loop consumes both crossterm keyboard/resize events and data-update messages from the channels, processes them into the shared state, and re-renders only when state has changed or when the minimum refresh interval has elapsed.

This architecture is chosen over periodic polling in the render loop because it means data updates arrive as soon as they are available (not on a fixed clock), keyboard events are processed with zero delay (no waiting for the next poll interval to expire), and the render loop never blocks on I/O.

### Shared Application State

A single `AppState` struct holds the current data for all four panels plus UI state (focused panel, active modal, action bar state). It is not wrapped in a mutex — it lives exclusively on the render loop's async task and is only mutated by the render loop when it processes messages from the background pollers. This eliminates lock contention entirely: the render loop is the single writer, background pollers are producers that send messages into channels.

```
AppState:
  health_data:      HealthPanelData
  qemu_data:        QemuPanelData
  port_data:        PortPanelData
  build_data:       BuildPanelData
  ui_state:         UiState
  last_render_time: Instant
```

### Event Channel Architecture

Five Tokio channels feed into the render loop via a `tokio::select!` macro that waits on all channels simultaneously:

**Channel 1 — Crossterm events:** Keyboard events and terminal resize events from crossterm's `EventStream` (crossterm's async event reader, which wraps the blocking crossterm event reader in a Tokio task). Every keypress and every terminal resize arrives on this channel.

**Channel 2 — Health data updates:** Produced by the Health Poller task (described in Sub-Phase 10.4). Sends a complete `HealthPanelData` struct whenever the doctor check completes.

**Channel 3 — QEMU data updates:** Produced by the QEMU Poller task. Sends a complete `QemuPanelData` struct on every polling cycle.

**Channel 4 — Port data updates:** Produced by the Port Watcher task. Sends a complete `PortPanelData` struct whenever the port job state changes.

**Channel 5 — Build data updates:** Produced by the Build Watcher task. Sends a complete `BuildPanelData` struct whenever a build result changes.

All five channels are `tokio::sync::mpsc` channels with a buffer of 10 messages. If a producer falls behind (e.g., a doctor check takes longer than expected), the buffer absorbs the backlog. If the buffer fills, the oldest message is dropped — the render loop always wants the most recent state, not a backlog of stale intermediate states.

### Render Loop Flow

The render loop is a `loop` block containing a single `tokio::select!` that waits on all five channels plus a 100ms timeout (the minimum repaint timer). On each iteration:

1. **Wait** on the select — block until any channel has a message or the timeout fires
2. **Process** the received message(s) — update the corresponding field of `AppState`
3. **Check dirty flag** — if any state changed, or if the minimum refresh interval has elapsed since the last render, proceed to step 4; otherwise loop back to step 1
4. **Render** — call the Ratatui draw function with the current `AppState`, producing the full terminal frame
5. **Reset** the dirty flag and update `last_render_time`

The dirty flag prevents unnecessary renders when multiple messages arrive in rapid succession (e.g., the port watcher sends 20 rapid-fire updates during a fast build iteration): only one render occurs after the burst, not 20.

### Background Poller Tasks

Four background Tokio tasks run concurrently with the render loop, each responsible for one panel's data. They are spawned at dashboard startup and run until the dashboard exits. When the dashboard exits (Ctrl+C, `q` key, or `Q` action), all background tasks receive a cancellation signal via a `CancellationToken` (from the `tokio-util` crate) and shut down within their next polling cycle.

---

## Sub-Phase 10.3 — Data Freshness Indicator System

Every panel's title bar shows a data freshness indicator: a colored timestamp showing when the displayed data was last successfully updated, plus a visual staleness signal when data has not refreshed within its expected interval.

### Freshness States

**FRESH (green dot ●):** Data was updated within the last 2× of its expected polling interval. Everything is working as expected.

**STALE (yellow dot ●):** Data has not updated within 2–5× of its expected polling interval. The poller may be slow or the data source may be temporarily unavailable. The last-known data is still shown — it is noted as potentially outdated.

**DEAD (red dot ●):** Data has not updated within 5× of its expected polling interval. The poller has likely failed or the data source is completely unavailable. The last-known data is shown with a warning overlay.

**PENDING (animated spinner ◌):** Data has never been received yet — the panel is waiting for the first result from its poller. Shown at dashboard startup while pollers complete their first cycle.

### Freshness Display in Panel Title

```
╭─ Environment Health ●  14s ago ─────────────────────╮
```

The colored dot uses the `owo-colors` crate for ANSI color. The "N ago" text shows human-readable time since last update: "2s ago", "14s ago", "2m ago". When the panel is DEAD, the title bar additionally pulses (alternates between bright and dim rendering on the render loop's 500ms cycle) to draw attention.

---

## Sub-Phase 10.4 — Panel 1: Environment Health

### Data Source: Health Poller Task

The Health Poller task runs `foundry doctor --format json` as a subprocess every 30 seconds (configurable, default 30). It spawns the subprocess using `tokio::process::Command`, captures stdout, parses the JSON output into a `HealthPanelData` struct, and sends it on Channel 2.

The 30-second interval is chosen because environment health changes infrequently — the QNX SDP installation does not appear or disappear every few seconds. Running doctor more frequently would waste CPU on a check that rarely changes. The developer can trigger an immediate re-check by pressing `d` in the dashboard (described in Sub-Phase 10.8).

If `foundry doctor --format json` exits non-zero (indicating a parse failure or an internal error), the Health Poller records the failure and sends a `HealthPanelData` with status `POLLER_ERROR` and the subprocess stderr as the error detail. The panel displays: "Doctor check failed: <error>. Press d to retry."

### `HealthPanelData` Structure

```
overall_verdict:    READY | PARTIAL | NOT_READY | POLLER_ERROR
check_groups:       Vec<CheckGroup>
last_updated:       Instant
doctor_duration_ms: u64
```

Where `CheckGroup` is:

```
group_name:    String  (e.g., "QNX SDP", "QEMU", "Rust Targets")
checks:        Vec<CheckResult>
```

And `CheckResult` is:

```
name:          String
status:        PASS | FAIL | WARN | SKIP
detail:        Option<String>
```

This structure is populated directly from the JSON schema that `foundry doctor --format json` produces (defined in Phase 2).

### Panel 1 Rendering

The panel renders in three sections stacked vertically within its allocated rows.

**Section A — Verdict line (1 row):**
```
Overall: ✅ READY   (39/39 checks passed)   checked 14s ago
```
The verdict uses color: green for READY, yellow for PARTIAL, red for NOT_READY. The check count shows passing/total. The "checked N ago" value is the freshness timestamp.

**Section B — Check group summary table (variable rows, up to available height minus 2):**
Each row of the table represents one check group. Columns: group name, pass count / total count, and a mini status bar using block characters proportional to pass rate.

```
Group                   Checks    Status
QNX SDP 8.0             8/8      ████████ ✅
QEMU (x86_64)           5/5      █████    ✅
QEMU (aarch64)          4/5      ████░    ⚠️
Rust QNX Targets        4/4      ████     ✅
Host Tools              6/6      ██████   ✅
Environment Variables   7/7      ███████  ✅
Disk Space              2/2      ██       ✅
Network                 3/3      ███      ✅
```

The status bar uses filled block `█` for passing checks and dim block `░` for failing checks. Each character represents one check within the group.

**Section C — Failure details (remaining rows, only shown when PARTIAL or NOT_READY):**
If the overall verdict is PARTIAL or NOT_READY, the panel uses its remaining rows to show the specific failing checks:

```
Failing:
  ⚠️  QEMU aarch64  │  qemu-system-aarch64 not found on PATH
  ❌  Disk space    │  QNX_TARGET dir: 1.2 GB free (need 2 GB)
```

When there are more failures than available rows, the last visible row shows "… and N more. Press d for full report."

### Condensation at Small Heights

At very small panel heights (8–12 rows), Section B collapses to a single-line group summary: "8 groups: 7 OK, 1 warn." Section C shows at most 2 failure lines.

---

## Sub-Phase 10.5 — Panel 2: QEMU Instances

### Data Source: QEMU Poller Task

The QEMU Poller task reads all instance state files from the foundry instances directory every 2 seconds. It does not invoke `foundry qemu status` as a subprocess — it reads the state files directly and performs the PID liveness check and optional TCP SSH probe itself. This is intentional: calling a subprocess every 2 seconds would spawn a new process 30 times per minute, adding measurable overhead. Direct state file reading and a lightweight PID check are fast O(N) operations where N is the number of instances.

**PID liveness check:** `kill(pid, 0)` on Unix. If ENOENT or ESRCH is returned, the process is dead. If EPERM is returned, the process is alive but not owned by the current user (unusual for a QEMU the developer launched, but handle it correctly). On Windows, `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`.

**TCP SSH probe:** Performed once every 10 seconds per instance (not every 2 seconds) to avoid flooding the loopback interface with connection attempts. The probe result is cached between cycles. A failed probe sets the instance's `ssh_verified` flag to false without changing the state file — it is a display-level annotation only.

### `QemuPanelData` Structure

```
instances:     Vec<QemuInstanceDisplay>
last_updated:  Instant
```

Where `QemuInstanceDisplay` is:

```
name:              String
status:            STARTING | READY | STOPPING | STOPPED | ERROR | UNKNOWN
arch:              x86_64 | aarch64
ssh_port:          Option<u16>
pid:               Option<u32>
kvm_enabled:       bool
memory_mb:         u32
uptime_seconds:    Option<u64>   (None if not READY or no boot_time_utc)
ssh_verified:      bool
last_active_ago:   Option<u64>   (seconds since last_active_utc)
```

Uptime is computed by the poller as `now_utc - boot_time_utc` in seconds, not stored in the state file, so it updates on every polling cycle without any file writes.

### Panel 2 Rendering

**When no instances exist (all state files absent or all STOPPED):**

```
╭─ QEMU Instances ●  2s ago ──────────────────────────╮
│                                                      │
│   No instances running.                              │
│                                                      │
│   Press b to boot a new instance.                    │
│                                                      │
╰──────────────────────────────────────────────────────╯
```

**When instances exist:**

The panel renders a table, one row per instance:

```
╭─ QEMU Instances ●  2s ago ──────────────────────────╮
│ Name         Arch     Status    SSH    Uptime  KVM  │
│ ──────────────────────────────────────────────────  │
│ default      x86_64   ✅ READY  10022  42m     ✅   │
│ arm-test     aarch64  ⏳ START  10023  —       ❌   │
│ ci-runner    x86_64   ✅ READY  10024  7m      ✅   │
│ old-build    x86_64   ⬛ STOP   —      —       —    │
╰──────────────────────────────────────────────────────╯
```

Column definitions and widths:

- **Name:** Up to 12 characters, truncated with `…` if longer
- **Arch:** Fixed 7 characters (`x86_64` or `aarch64`)
- **Status:** Emoji + 5-char status code. ✅ READY, ⏳ START, 🛑 STOP, 🔴 ERROR, ❓ UNKNW
- **SSH:** Port number (5 chars) or `—` when not available. When `ssh_verified` is false (probe failed), shown in yellow instead of white
- **Uptime:** Human-readable: `42m`, `2h`, `3d`. `—` when not READY
- **KVM:** ✅ when kvm_enabled, ❌ when not, `—` when STOPPED

**Status color coding:**
- READY row: white text on default background
- STARTING row: yellow text (transitioning)
- STOPPING row: yellow text (transitioning)
- STOPPED row: dim text (inactive)
- ERROR row: red text, row background slightly highlighted

**Selected row highlighting:**
The QEMU panel supports row selection via arrow keys when the panel has focus (Tab to focus panels, described in Sub-Phase 10.8). The selected row is highlighted with a reversed-video background. Pressing Enter on a selected READY instance opens the shell action (triggers `foundry qemu shell <name>` in a new terminal or in the action bar).

**Condensation at small heights:**
When fewer than 6 rows are available, the table header is omitted and each instance is shown on one line: `default  ✅  10022  42m`. The column-aligned table format is replaced by a compressed single-line format.

**Uptime animation:**
The uptime column counts up in real time because the poller runs every 2 seconds and recomputes uptime on each cycle. The developer sees the uptime number increment as they watch — a small but satisfying live detail.

---

## Sub-Phase 10.6 — Panel 3: Port Job Progress

### Data Source: Port Watcher Task

The Port Watcher task monitors active porting jobs by watching a session-scoped job state file written by `foundry port`. When `foundry port` starts a porting job, it writes a job state file at: `~/.local/share/qnx-foundry/jobs/<job-id>.json`. This file is updated after every iteration of the 12-stage port pipeline (Phase 5).

The Port Watcher polls all `*.json` files in the jobs directory every 1 second. It detects:
- New files appearing (new porting jobs started)
- Existing files changing (a running job updated its progress)
- Existing files with `status: COMPLETE` or `status: FAILED` (completed jobs)

For the dashboard panel, the most recent active job (or the most recently completed job if none is active) is displayed. When `--port-job <id>` was specified at dashboard startup, that specific job is always shown regardless of recency.

### Job State File Schema

`foundry port` writes the following fields to the job state file throughout its execution:

```
job_id:              UUID string
status:              RUNNING | COMPLETE | FAILED | ABORTED
repo_url:            String
repo_name:           String  (basename of repo URL)
start_time_utc:      ISO 8601 string
last_update_utc:     ISO 8601 string
current_stage:       integer (1–12)
current_stage_name:  String
iteration_count:     integer (how many fix-and-rebuild cycles have run)
max_iterations:      integer (the configured limit, default 15)
total_errors_at_start:  integer
current_error_count: integer
errors_fixed:        integer
files_patched:       integer
rules_applied:       Vec<String>  (rule IDs applied this iteration)
last_error_summary:  String  (a one-line summary of the current error being fixed)
smoke_test_verdict:  null | PASS | FAIL | TIMEOUT | CONNECT_ERROR
elapsed_seconds:     integer
build_log_tail:      Vec<String>  (last 5 lines of the most recent build output)
```

This file is written atomically (temp file + rename, the same pattern as the QEMU state files) after every significant state change in the port pipeline.

### `PortPanelData` Structure

```
active_job:    Option<PortJobDisplay>
last_job:      Option<PortJobDisplay>
job_count:     u32  (total jobs seen in this session)
last_updated:  Instant
```

Where `PortJobDisplay` mirrors the job state file schema fields plus computed fields:
- `elapsed_human`: human-readable elapsed time ("2m 14s")
- `progress_pct`: errors_fixed / total_errors_at_start, as a percentage (0.0–100.0)
- `iteration_pct`: iteration_count / max_iterations, as a percentage
- `stage_pct`: current_stage / 12, as a percentage

### Panel 3 Rendering

**When no job has ever run (jobs directory empty):**

```
╭─ Port Job Progress ●  1s ago ───────────────────────╮
│                                                      │
│   No porting jobs.                                   │
│                                                      │
│   Press p to start a new port job.                   │
│                                                      │
╰──────────────────────────────────────────────────────╯
```

**When a job is RUNNING:**

```
╭─ Port Job Progress ●  1s ago ───────────────────────╮
│ spdlog  ⏳ RUNNING  Stage 7/12: AST Patcher  2m14s  │
│                                                      │
│ Errors:  [████████████░░░░░░░░░░░░░] 48 → 23 (52%)  │
│ Iters:   [████████░░░░░░░░░░░░░░░░░] iter 6/15       │
│ Stage:   [████████████████░░░░░░░░░] 7/12            │
│                                                      │
│ Fixed:   25 errors  │  Patched: 8 files              │
│ Rules:   MIGRATE-NET-001, RULE-005, RULE-023         │
│                                                      │
│ Build:  "undefined reference to 'epoll_create'"      │
╰──────────────────────────────────────────────────────╯
```

**Three progress bars:**

Each bar uses Ratatui's built-in `Gauge` widget with custom styling. The bars are:

- **Errors bar:** Shows progress from `total_errors_at_start` toward 0. Fill is proportional to `errors_fixed / total_errors_at_start`. Label shows start count → current count with percentage. Bar color: green when progress > 50%, yellow when 20–50%, red when < 20%.

- **Iterations bar:** Shows `iteration_count / max_iterations`. Fill color: green when low (< 50% of max), yellow when 50–80%, red when > 80% (approaching the iteration limit, which means the job may fail to converge). This color coding is intentional — the developer watching the dashboard knows when a port job is at risk of hitting its limit.

- **Stage bar:** Shows current pipeline stage out of 12. Each filled segment represents one completed stage. Color: a steady blue-green (not error-coded — this bar is purely informational).

**Rules applied line:**
Shows the rule IDs applied in the most recent iteration, space-separated. If more than 3 rules were applied, the first 3 are shown with "…+N more". This gives the developer a live view of what the patcher is doing.

**Build tail line:**
The last error summary from `last_error_summary` is shown on the bottom row of the panel, prefixed with "Build: ". This is the single most diagnostic line — it tells the developer what error the patcher is currently trying to fix.

**When a job COMPLETED successfully:**

```
╭─ Port Job Progress ●  1s ago ───────────────────────╮
│ spdlog  ✅ COMPLETE  Stage 12/12  3m41s              │
│                                                      │
│ [████████████████████████████████] 100%  all clear   │
│                                                      │
│ Fixed:   47 errors  │  Patched: 12 files             │
│ Smoke:   ✅ PASS    │  Iters: 9/15                   │
│                                                      │
│ Report: ./ports/spdlog/PORTING_REPORT.md             │
╰──────────────────────────────────────────────────────╯
```

**When a job FAILED:**

```
╭─ Port Job Progress ●  1s ago ───────────────────────╮
│ spdlog  ❌ FAILED   Stage 8/12   5m02s               │
│                                                      │
│ [████████████████░░░░░░░░░░░░░░] 59%  stalled        │
│                                                      │
│ Fixed:   28 errors  │  Remaining: 19 unresolved      │
│ Reason:  Convergence failure (stall at iter 15)      │
│                                                      │
│ Log: ./ports/spdlog/foundry-port.log                 │
╰──────────────────────────────────────────────────────╯
```

**Condensation at small heights:**
Below 8 rows, the three bars collapse to one combined line: `48→23 (52%) | iter 6/15 | stage 7/12`. The rules and build tail lines are dropped.

---

## Sub-Phase 10.7 — Panel 4: Build Results

### Data Source: Build Watcher Task

The Build Watcher task monitors build result files written by `foundry port`'s build stage and by any build commands launched via the action bar. Build results are written to `~/.local/share/qnx-foundry/builds/<timestamp>-<name>.json` after each build completes. The watcher polls this directory every 2 seconds.

Additionally, the Build Watcher watches a configured build output directory (the working directory of any active port job, or the directory specified via `--watch-dir` if applicable) for Makefile or CMake build output files. This allows the dashboard to show build results even from builds triggered outside of foundry, as long as the build writes a parseable result file.

### `BuildPanelData` Structure

```
recent_builds:     Vec<BuildResultDisplay>  (most recent 10)
last_updated:      Instant
```

Where `BuildResultDisplay` is:

```
name:              String  (project name or job repo name)
verdict:           PASS | FAIL | IN_PROGRESS
start_time_utc:    ISO 8601
duration_ms:       u64
error_count:       u32
warning_count:     u32
files_compiled:    u32
trigger:           String  ("foundry port", "action bar", "external")
error_summary:     Vec<String>  (up to 3 top errors)
```

### Panel 4 Rendering

**When no builds have run:**

```
╭─ Build Results ●  2s ago ───────────────────────────╮
│                                                      │
│   No build results yet.                              │
│                                                      │
│   Results appear here when foundry port runs a       │
│   build, or press B to trigger a build manually.     │
│                                                      │
╰──────────────────────────────────────────────────────╯
```

**When builds exist:**

The panel shows a header with the most recent build result, followed by a compact history of previous builds.

```
╭─ Build Results ●  2s ago ───────────────────────────╮
│ Latest:  spdlog  ❌ FAIL  0m23s  47 errors  8 warns  │
│                                                      │
│ Top errors:                                          │
│  · undefined reference to 'epoll_create'             │
│  · sys/epoll.h: No such file or directory            │
│  · implicit declaration of 'eventfd'                 │
│                                                      │
│ History:                                             │
│  ❌ spdlog    47 err   0m23s  just now               │
│  ❌ spdlog    61 err   0m19s  3m ago                 │
│  ❌ spdlog    68 err   0m21s  6m ago                 │
│  ✅ myapp      0 err   0m31s  12m ago                │
╰──────────────────────────────────────────────────────╯
```

**Latest build section:**
Shows the most recent build result with verdict emoji, project name, duration, error count, and warning count on a single header line. If the build is IN_PROGRESS, an animated spinner replaces the verdict emoji and "⏳ building…" is shown.

**Top errors section:**
The top 3 error messages from the most recent failed build, each truncated to fit the panel width with `…`. These are the same error messages that `foundry port`'s error parser extracted, so they are clean and deduplicated — not raw compiler output. Each error is prefixed with `·` (middle dot) for compact display.

**History section:**
A compact list of previous builds in reverse chronological order (newest first). Each row: verdict emoji, project name (truncated to 8 chars), error count, duration, and relative time ("just now", "3m ago", "2h ago"). Up to 5 history rows are shown (more if rows are available after the latest + top errors sections).

**Color coding of history rows:**
- PASS rows: dim green text (success, not needing emphasis)
- FAIL rows: white text with error count in red
- IN_PROGRESS: yellow text with animated spinner

**Trend indicator:**
If the last 3 builds are all FAIL with decreasing error counts (e.g., 68 → 61 → 47), a trend indicator appears next to the history header: "History: 📉 error count decreasing". If error count is increasing: "📈 error count increasing". If mixed: no indicator. The trend is computed from the `error_count` field of the 3 most recent builds with the same project name.

This trend indicator is a small but powerful diagnostic: it shows the developer at a glance whether the automatic port job is making progress (error count decreasing) or stuck (flat or increasing).

**When a build is IN_PROGRESS:**
The latest build line shows a spinner and partial stats:

```
│ Latest:  spdlog  ⏳ building…  0m12s  (last: 47 err)  │
```

The "(last: 47 err)" note shows the previous build's error count for context while the current build runs.

---

## Sub-Phase 10.8 — Action Bar and Keyboard Bindings

### Action Bar Layout

The action bar occupies the bottom 3 rows of the terminal:

```
┌──────────────────────────────────────────────────────────────────────────┐
│  [d] Doctor   [b] Boot QEMU   [p] Port repo   [s] Scaffold   [q] Quit   │
│  [Tab] Focus panel   [↑↓] Select   [Enter] Action   [?] Help             │
│  foundry dashboard — QNX Foundry v0.1.0 — instance: default — 09:14:23  │
└──────────────────────────────────────────────────────────────────────────┘
```

**Row 1 — Primary actions:** The 5 most common actions displayed as `[key] Label` pairs, separated by spaces. These are always visible regardless of which panel has focus.

**Row 2 — Navigation hints:** Context-sensitive help showing the currently applicable navigation keys. Changes based on focused panel (when QEMU panel is focused: `[Enter] Shell into instance`; when Port panel is focused: `[Enter] View full report`).

**Row 3 — Status bar:** The foundry version, the name of the currently focused/default QEMU instance, and the current local time (updated every second from the render loop's tick).

### Keyboard Binding Map

The complete keyboard binding map, processed by the render loop from crossterm key events:

**Global bindings (active regardless of focus):**

| Key | Action |
|---|---|
| `q` or `Q` | Quit the dashboard gracefully |
| `Ctrl+C` | Quit the dashboard (crossterm SIGINT handling) |
| `?` | Open the help modal |
| `Tab` | Cycle focus to the next panel (order: 1→2→3→4→1) |
| `Shift+Tab` | Cycle focus to the previous panel |
| `1` | Focus Panel 1 (Environment Health) directly |
| `2` | Focus Panel 2 (QEMU Instances) directly |
| `3` | Focus Panel 3 (Port Job Progress) directly |
| `4` | Focus Panel 4 (Build Results) directly |
| `r` | Force a full data refresh (triggers all pollers immediately) |

**Action bindings (open action modal or run directly):**

| Key | Action |
|---|---|
| `d` | Trigger an immediate doctor re-check (runs `foundry doctor` now, without waiting for the 30s cycle) |
| `b` | Open the Boot QEMU modal (described in Sub-Phase 10.9) |
| `p` | Open the Port Repo modal |
| `s` | Open the Scaffold modal |
| `x` | Stop the focused/default QEMU instance (`foundry qemu stop`) |
| `S` (Shift+S) | Open an SSH shell into the focused/default QEMU instance |

**Panel-specific bindings (active when that panel has focus):**

*Panel 2 (QEMU Instances) focused:*

| Key | Action |
|---|---|
| `↑` / `↓` | Move selection up/down through the instance list |
| `Enter` | Open SSH shell into the selected READY instance |
| `s` | Stop the selected instance |
| `l` | View the serial console log for the selected instance |

*Panel 3 (Port Job Progress) focused:*

| Key | Action |
|---|---|
| `Enter` | Open the full porting report for the displayed job in `less` |
| `a` | Abort the currently running port job |

*Panel 4 (Build Results) focused:*

| Key | Action |
|---|---|
| `↑` / `↓` | Move selection up/down through the build history |
| `Enter` | View the full build log for the selected build in `less` |

### Focus Indication

The focused panel is visually distinguished from unfocused panels in two ways:
- Its border is rendered in bright cyan instead of the default dim gray
- Its title bar uses bold text instead of normal weight

The currently focused panel name is also shown in the action bar's status row (Row 3): `Focused: QEMU Instances`.

### Opening External Processes

When an action requires opening a terminal program (SSH shell, `less` for log viewing), the dashboard temporarily suspends the Ratatui rendering, restores the terminal to its normal state using crossterm's `LeaveAlternateScreen` and `disable_raw_mode`, runs the external process in the foreground, then re-enters `EnterAlternateScreen` and `enable_raw_mode` and resumes the dashboard. This suspend-and-resume pattern is standard for TUI applications that need to hand the terminal to a full-screen child process and is essential for the SSH shell action to work correctly — an SSH session cannot share a terminal with a live TUI renderer.

The suspend-and-resume sequence:
1. Flush the Ratatui backend
2. `crossterm::terminal::disable_raw_mode()`
3. `crossterm::execute!(stdout, LeaveAlternateScreen)`
4. Print a "Launching <program>…" line
5. Wait for the child process to exit (blocking wait)
6. `crossterm::terminal::enable_raw_mode()`
7. `crossterm::execute!(stdout, EnterAlternateScreen)`
8. Force a full re-render of the dashboard (redraw all panels)

---

## Sub-Phase 10.9 — Action Modals

Action modals are small overlay windows that appear centered over the dashboard when an action key is pressed. They collect the information needed to run a foundry command, then launch the command and return to the dashboard. The dashboard continues rendering live data behind the modal while it is open — the modal is drawn on top using Ratatui's layer rendering model.

### Modal Design

All modals use a consistent visual design:
- A bordered box with rounded corners, 60% of terminal width, centered horizontally and vertically
- A title in the border ("Boot QEMU", "Port Repository", etc.)
- Input fields rendered as Ratatui `Paragraph` widgets with an input cursor
- A help line at the bottom showing `[Enter] Confirm  [Esc] Cancel`
- When the user presses Enter, the modal validates its inputs and either shows a validation error (red text below the failing field) or proceeds to launch the command

### Boot QEMU Modal (`b` key)

```
╭────────────── Boot QEMU ──────────────╮
│                                        │
│  Instance name:  [default          ]  │
│  Architecture:   [x86_64  ▼        ]  │
│  Image path:     [                  ]  │
│  Memory (MB):    [512               ]  │
│                                        │
│  [Enter] Boot  [Esc] Cancel           │
╰────────────────────────────────────────╯
```

Fields:
- **Instance name:** Text input, default "default". Validated to contain only alphanumeric, hyphen, underscore.
- **Architecture:** Dropdown (Tab/Shift+Tab to cycle values): x86_64, aarch64. Default from config.
- **Image path:** Text input, pre-filled from `qemu.default_image` config if set. Validated to be a non-empty string — the path existence check is deferred to the boot command.
- **Memory:** Numeric text input, default 512. Validated to be a number ≥ 256.

On confirmation, the dashboard suspends, runs `foundry qemu boot <name> --arch <arch> --image <path> --memory <mb> --detach`, and resumes. The `--detach` flag is always used when launching from the dashboard — the developer does not want to lose their dashboard view.

### Port Repository Modal (`p` key)

```
╭────────────────── Port Repository ──────────────────╮
│                                                       │
│  Repository URL or path:                              │
│  [https://github.com/gabime/spdlog              ]    │
│                                                       │
│  QEMU instance:   [default          ]                │
│  Max iterations:  [15               ]                │
│                                                       │
│  [Enter] Start port  [Esc] Cancel                    │
╰───────────────────────────────────────────────────────╯
```

On confirmation, the dashboard does **not** suspend. Instead, it launches `foundry port <url> --instance <name> --max-iter <n> --format json` as a background subprocess. The Port Watcher task detects the new job state file and begins showing progress in Panel 3 immediately. The developer watches the port job's progress live from the dashboard without leaving it.

### Scaffold Modal (`s` key)

```
╭──────────────── Scaffold Project ────────────────────╮
│                                                        │
│  Template:  [ app ▼ ]  (app / resmgr / service / port)│
│  Name:      [myapp                               ]    │
│  Directory: [./                                   ]    │
│                                                        │
│  [Enter] Generate  [Esc] Cancel                       │
╰────────────────────────────────────────────────────────╯
```

On confirmation, the dashboard suspends, runs `foundry scaffold <template> <name> --output <dir>`, shows the scaffold output, waits for a keypress ("Press any key to return to dashboard"), then resumes.

### Help Modal (`?` key)

A full-screen modal overlay listing all keyboard bindings organized by category. No input fields — just a scrollable text display navigated with `↑`/`↓` and dismissed with `Esc` or `?`.

---

## Sub-Phase 10.10 — Color Theme System

### Theme Architecture

Colors are not hardcoded into panel rendering functions — they are always looked up from a `Theme` struct passed through every rendering call. This makes the `--theme` flag a one-line change: swap the `Theme` instance and re-render. The `Theme` struct contains named color slots, not RGB values:

```
background:         Color
foreground:         Color
border_unfocused:   Color
border_focused:     Color
title_text:         Color
verdict_pass:       Color
verdict_warn:       Color
verdict_fail:       Color
progress_low:       Color   (< 25% complete)
progress_mid:       Color   (25–75%)
progress_high:      Color   (> 75%)
table_header:       Color
table_row_even:     Color
table_row_odd:      Color
table_selected:     Color
freshness_fresh:    Color
freshness_stale:    Color
freshness_dead:     Color
status_running:     Color
status_stopped:     Color
status_error:       Color
dim_text:           Color
```

### Dark Theme (default)

The dark theme uses colors calibrated for dark terminal backgrounds (black, dark gray). Verdict pass uses bright green (`Color::Green`). Verdict fail uses bright red (`Color::Red`). Warning uses bright yellow (`Color::Yellow`). Borders use `Color::DarkGray` unfocused and `Color::Cyan` focused. Table selected rows use `Color::Blue` background with white text.

### Light Theme

The light theme inverts luminance-sensitive colors for readability on light backgrounds. Borders use `Color::Gray` unfocused and `Color::Blue` focused. Text is `Color::Black`. Verdict colors are the same hues but darker saturation to remain readable against white.

### Mono Theme

All `Color` values are set to `Color::Reset` (terminal default). The only visual differentiation uses text formatting: bold for headers and verdicts, dim for secondary information, reversed video for selected rows and focused borders.

### NO_COLOR Detection

At startup, before constructing the `Theme`, the dashboard checks the `NO_COLOR` environment variable. If `NO_COLOR` is set (to any value), `--theme mono` is applied regardless of the `--theme` flag. This complies with the `no-color.org` standard and ensures the dashboard is usable in environments where ANSI color output is undesirable.

---

## Sub-Phase 10.11 — Terminal Compatibility and Crossterm Integration

### Alternate Screen

The dashboard uses crossterm's `EnterAlternateScreen` on startup and `LeaveAlternateScreen` on exit. The alternate screen is a second terminal buffer that leaves the developer's pre-dashboard shell history untouched — when the dashboard exits, the terminal is exactly as it was before `foundry dashboard` was run, with no dashboard output in the scrollback.

### Raw Mode

`crossterm::terminal::enable_raw_mode()` is called at startup to receive individual keystrokes without line buffering or echo. `disable_raw_mode()` is called in a Rust `Drop` implementation on a `TerminalGuard` struct that is created at dashboard startup and dropped on exit (normal or panic). This ensures raw mode is disabled even if the dashboard crashes — a dangling raw-mode terminal is a severe usability problem that would leave the developer's shell unusable.

### Panic Hook

A custom panic hook is installed at startup that:
1. Disables raw mode
2. Leaves the alternate screen
3. Prints the panic message and backtrace to stderr
4. Exits with code 1

Without this hook, a Rust panic in the dashboard would leave the terminal in raw mode with the alternate screen active, making the developer's terminal completely unusable until they close and reopen it.

### Signal Handling

On Unix systems, `SIGTERM` and `SIGWINCH` are handled:
- `SIGTERM`: triggers a graceful shutdown (same as pressing `q`)
- `SIGWINCH`: crossterm handles this internally via its `EventStream` — it emits a `Resize` event that the dashboard processes to re-layout

On Windows, `CTRL_CLOSE_EVENT` and `CTRL_C_EVENT` console signals are handled via the `ctrlc` crate to trigger the same graceful shutdown.

---

## Sub-Phase 10.12 — Rendering Performance Architecture

### Ratatui Backend Choice

The dashboard uses the `CrosstermBackend` from Ratatui, which writes ANSI escape sequences to stdout. This is the correct choice for a cross-platform TUI — it works on Linux, macOS, and Windows (with Windows Terminal or any ANSI-capable console). The `TermionBackend` is Unix-only and not used.

### Differential Rendering

Ratatui's core rendering model is inherently differential: it maintains a previous-frame buffer and a current-frame buffer, and writes only the terminal cells that differ between them (using ANSI cursor positioning to jump to changed cells). This means a re-render where only one panel's data changed produces a minimal number of escape sequences — typically under 200 bytes for a single panel update — rather than repainting the entire screen.

The practical implication: even at 500ms refresh intervals with four active pollers all updating simultaneously, the dashboard never produces visible flicker, because Ratatui's diffing prevents full-screen repaints.

### Widget Construction Cost

All Ratatui widgets (blocks, tables, gauges, paragraphs) are constructed from references to data in `AppState` on every render call. No widget state is cached between renders — widgets are cheap Rust structs that borrow their data, so construction is O(N) in content size and completes in microseconds. The rendering bottleneck is ANSI escape sequence generation and I/O, not widget construction.

### Render Timing Budget

Target render latency: under 5ms for a full re-render of all four panels on a modern development host. At 80×24 terminal size, the total cell count is 1,920 cells. Ratatui's diffing typically results in 50–300 changed cells per render cycle (depending on how much changed). At 300 changed cells × ~15 bytes of ANSI per cell = 4,500 bytes of output per render, which a modern terminal can process in under 1ms.

The 5ms budget is never at risk from rendering — it is only at risk from the background pollers' subprocess invocations arriving on the channels, which are I/O-bound. The render loop itself does no I/O.

---

## Sub-Phase 10.13 — Integration With All Other Foundry Modules

The dashboard's integration model is explicit and consistent: it reads structured output from other modules, it does not share code with them. Every integration point uses one of two mechanisms:

**State file reading** (for QEMU): Direct JSON file reads from the instances directory. No subprocess. Zero latency beyond filesystem I/O.

**Subprocess with `--format json`** (for doctor, port watcher, build results): The dashboard spawns the foundry command as a subprocess with `--format json` and parses its stdout. This keeps the dashboard's data model in sync with the CLI commands' output format automatically — when a module's JSON schema changes, the dashboard's data model is updated at the same time.

The discipline of never importing another module's Rust code directly into the dashboard (only consuming its JSON output) has a specific benefit: it means the dashboard always tests the actual end-to-end behavior of each module, including its CLI argument parsing, output format serialization, and exit code handling — not just an internal Rust function. The dashboard is an integration test for the platform's JSON interface contract.

### Module-Specific Integration Details

**`foundry doctor`:** Polled every 30 seconds via subprocess. The Health Poller uses `foundry doctor --format json --no-color` to get the full 39-check result as structured JSON.

**`foundry qemu status`:** Not used — the QEMU Poller reads state files directly for performance reasons (sub-100ms polling loop, no subprocess overhead).

**`foundry port`:** The Port Watcher reads job state files directly. The dashboard does not invoke `foundry port` for status queries — it reads what `foundry port` writes. The action bar's Port modal does invoke `foundry port` to start a new job.

**`foundry analyze`:** Not polled automatically. When the user presses `A` (not in the default action bar, but discoverable via `?` help), the dashboard suspends and runs `foundry analyze buildfile` on the most recently detected buildfile, then resumes and shows the result in a brief overlay.

**`foundry trace`:** Not polled automatically — trace captures are explicitly triggered. The last `foundry trace check` verdict is shown in Panel 4's Build Results section if a session-scoped result cache file exists.

**`foundry migrate`:** Not integrated into the dashboard (migration is a one-shot operation, not a live-updating status). Its results can be viewed via the action bar's help modal, which shows the last migration report path.

---

## Definition of Done — Phase 10

Phase 10 is complete when every condition below is verified:

**Terminal size detection:**
Starting the dashboard in a terminal smaller than 80×24 columns renders only the minimum-size warning message and no panels. Resizing the terminal to 80×24 or larger immediately renders the full 2×2 panel layout. Verified by simulating resize events.

**Layout correctness:**
At terminal size 120×40, Panel 1 occupies columns 0–59, rows 0–17. Panel 2 occupies columns 60–119, rows 0–17. Panels 3 and 4 occupy the equivalent lower rows. The action bar occupies the last 3 rows. All verified by measuring the Ratatui frame buffer after render.

**Async architecture:**
Five Tokio tasks (1 render loop + 4 pollers) run concurrently. The render loop does not block on any I/O. Each background poller runs independently and sends updates on its channel. When all four pollers are sending updates simultaneously, the dashboard renders a single frame incorporating all four updates (not one frame per update), verified by counting renders per second during a simulated update burst.

**Differential rendering:**
When only Panel 2 data changes (a QEMU instance status update), the number of escape sequences written to the crossterm backend for that render cycle is less than 10% of the escape sequences for a full-screen repaint. Verified by counting bytes written to a mock backend.

**Panic safety:**
Triggering a panic from within the render loop (via a test-only flag `--test-panic`) correctly disables raw mode and leaves the alternate screen before printing the panic message. The terminal is functional after the panic. Verified manually.

**Health panel — full data display:**
With a mock `foundry doctor --format json` output containing 8 check groups (5 PASS, 2 WARN, 1 FAIL), Panel 1 displays: the correct overall verdict (NOT READY), all 8 group rows in the summary table with correct pass/total counts and bar fill, and all failing check details in Section C. Verified by comparing rendered frame content against expected strings.

**Health panel — condensation:**
At panel height 10, the check group table is shown with condensed layout (no group detail) and the failure section shows at most 2 lines. Verified with a forced small-height render.

**QEMU panel — all status types:**
With mock state files for 4 instances (one READY, one STARTING, one STOPPED, one ERROR), Panel 2 displays all 4 rows with correct status emojis, correct color coding (white/yellow/dim/red), correct SSH port (number or `—`), correct uptime (computed value or `—`). Verified against expected frame content.

**QEMU panel — dead process detection:**
A state file claiming READY with a PID that does not exist (a PID well above the system's maximum to ensure it is never a real process) causes the QEMU Poller to report the instance as STOPPED and update the state file. The panel shows the STOPPED status within 2 polling cycles (4 seconds). Verified with a synthetic state file.

**QEMU panel — selection and navigation:**
Pressing Tab to focus Panel 2, then `↓` three times, moves the selection from row 1 to row 4. The selected row has reversed-video background. Pressing `↓` on the last row wraps to the first row. Verified by inspecting the Ratatui frame buffer for the highlighted row.

**Port panel — running job display:**
With a mock job state file showing `status: RUNNING, iteration_count: 6, max_iterations: 15, total_errors_at_start: 48, current_error_count: 23, current_stage: 7`, Panel 3 displays three progress bars with correct fill ratios (errors: 52%, iterations: 40%, stage: 58%), the fixed count (25), the files patched, and the last error summary. Verified against expected frame content.

**Port panel — progress bar color transitions:**
The errors bar renders green at 70% complete, yellow at 40% complete, and red at 15% complete. Verified with three synthetic job state files at each progress level.

**Port panel — COMPLETE state display:**
A job state file with `status: COMPLETE, smoke_test_verdict: PASS` renders the COMPLETE display format with a full green bar, smoke test PASS indicator, and report path. Verified.

**Port panel — FAILED state display:**
A job state file with `status: FAILED` renders the FAILED display format with the stall reason. Verified.

**Build panel — trending indicator:**
With three synthetic build results for the same project name with error counts [68, 61, 47] (decreasing), Panel 4 shows the "📉 error count decreasing" trend indicator. With error counts [47, 61, 68] (increasing), it shows "📈 error count increasing". With [47, 68, 61] (mixed), no indicator appears. All three verified.

**Keyboard bindings — quit:**
Pressing `q` triggers graceful shutdown: all background poller tasks receive their cancellation signal, the terminal returns to normal mode, and the process exits with code 0. Pressing Ctrl+C produces the same result. Verified.

**Keyboard bindings — panel focus:**
Pressing Tab cycles focus through panels 1→2→3→4→1. Pressing `1`, `2`, `3`, `4` directly focuses the corresponding panel. The focused panel has a cyan border; unfocused panels have gray borders. Verified.

**Keyboard bindings — force refresh:**
Pressing `r` triggers an immediate data refresh for all pollers — each poller runs its subprocess or file read immediately rather than waiting for its next scheduled cycle. The panel freshness indicators show "just now" within 2 seconds of pressing `r`. Verified.

**Boot QEMU modal:**
Pressing `b` opens the Boot QEMU modal. Entering invalid characters in the instance name field shows a red validation error "Name must be alphanumeric, hyphens, underscores only." Entering a valid name and pressing Enter suspends the dashboard, runs `foundry qemu boot <name> --detach`, and resumes. Pressing Esc closes the modal without action. Verified.

**Port modal — background launch:**
Pressing `p`, entering a valid URL, and pressing Enter launches `foundry port <url> --format json` as a background subprocess without suspending the dashboard. Within 2 seconds, the Port Watcher detects the new job state file and Panel 3 begins showing the job. Verified with a mock `foundry port` that immediately writes a job state file and waits 30 seconds.

**SSH shell action:**
With a READY instance in Panel 2, pressing Enter while that instance is selected suspends the dashboard (leaves alternate screen, disables raw mode), runs `ssh -p <port> root@127.0.0.1`, and after the SSH process exits, resumes the dashboard (re-enters alternate screen, enables raw mode, full redraw). Verified with a mock SSH target that exits immediately.

**Theme — dark/light/mono:**
`--theme light` changes border colors from gray to blue-tinted and text from white to black. `--theme mono` removes all ANSI color sequences from the output — the frame buffer contains only text and formatting characters, no color codes. Verified by inspecting the backend byte output.

**NO_COLOR compliance:**
When `NO_COLOR=1` is in the environment, the dashboard behaves identically to `--theme mono` regardless of `--theme dark` or `--theme light` being specified. Verified.

**Freshness indicators:**
A panel whose data was last updated 65 seconds ago (with a 30-second expected interval) shows a yellow STALE dot. A panel updated 180 seconds ago shows a red DEAD dot with a pulsing title. A panel waiting for its first update shows the PENDING spinner animation. Verified with synthetic timing by overriding `last_updated` timestamps in test state.

**Action bar — context sensitivity:**
When Panel 2 (QEMU Instances) has focus, action bar Row 2 shows `[Enter] Shell into instance  [s] Stop instance  [l] View logs`. When Panel 3 (Port Job Progress) has focus, Row 2 shows `[Enter] View full report  [a] Abort job`. Verified.

**Performance — render latency:**
A full re-render of all four panels with realistic mock data at 120×40 terminal size completes in under 5ms wall time. Measured by timing 1,000 consecutive render calls and taking the 99th percentile. Verified on the demo machine.

**Demo-ready:**
`foundry dashboard` starts and shows all four panels within 3 seconds on the demo machine (all pollers complete their first cycle). Panel 1 shows ✅ READY with the full check group table. Panel 2 shows the running demo QEMU instance with correct status and uptime. Panel 3 shows either a running port job (if `foundry port` was launched before the dashboard) or the most recent completed job result. Panel 4 shows the last 4 build results with correct trend indicator. The TUI is visually polished and self-explanatory for the demo video's 2:30–2:45 segment.