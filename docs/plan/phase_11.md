# Phase 11 — QNX Demo Workloads

---

## Purpose & Strategic Position

The demo workloads are the living proof that every other module in QNX Foundry actually works. They are not toy programs — they are purposefully designed C programs that exercise real QNX 8.0 APIs, produce meaningful observable output, and are specifically architected to make each other module's output interesting and self-explanatory during a demo or judging session.

Without real workloads, the platform is a collection of tools with nothing to demonstrate them on. With real workloads, every module produces meaningful output: `foundry doctor` checks whether the environment can compile and run them, `foundry scaffold` shows the templates that generated their structure, `foundry qemu boot` boots the system they run on, `foundry qemu deploy` deploys them, `foundry qemu test` validates them, `foundry trace capture` captures their kernel event signatures, `foundry analyze logs` reads their slog2 output, and `foundry dashboard` shows their build results live.

Strategically, the demo workloads are also the primary evidence for the **Best QNX-specific Tech bonus**. Each workload uses a QNX-native API that has no equivalent on Linux: slogger2 buffer registration, QNX resource manager dispatch loops, QNX pulse-based IPC, and the tracelogger kernel instrumentation API. A judge who reads these programs sees immediately that the author understands QNX Neutrino RTOS at the API level — not just the tooling level.

Three workloads serve three distinct purposes:

**Workload 1 — Hello QNX 8.0:** The simplest possible QNX 8.0 program that uses the real slogger2 API correctly. Used in `foundry qemu test` smoke tests, in the `foundry scaffold app` codelab, and as the entry-level confidence check that the QNX environment works end-to-end.

**Workload 2 — Resource Manager Demo:** A complete, working QNX resource manager that exposes a character device in the QNX filesystem namespace. Used to prove the `foundry scaffold resmgr` template generates a working program and to demonstrate QNX-native message-passing IPC during the demo video.

**Workload 3 — Tracelogger Workload:** A program that generates a specific, known, recognizable pattern of kernel events when it runs. Used by `foundry trace capture` to produce a `.kev` file with predictable content that makes the trace summary and anomaly check output interesting and informative during demos.

---

## Sub-Phase 11.0 — Shared Build Infrastructure for Demo Workloads

### Build System Design

All three demo workloads are built using the same build infrastructure. Each is a standalone C project compiled with `qcc` (the QNX compiler driver) targeting QNX SDP 8.0 on both `x86_64` and `aarch64`. The build system is `make`-based, using a hand-written Makefile that is itself a demonstration artifact — it shows the correct `qcc` invocation for QNX 8.0, the correct link flags, and the correct target specification, serving as a reference for developers who are setting up their first QNX build system.

Each workload has a separate Makefile that is functionally identical in structure, differing only in the source files, library flags, and output binary name. The structure follows QNX's recommended cross-compilation pattern: the host compiler is `$QNX_HOST/usr/bin/qcc`, the target is specified via the `-V` flag (for x86_64: `-V gcc_ntox86_64`, for aarch64: `-V gcc_ntoaarch64le`), and the target sysroot is `$QNX_TARGET`.

A top-level `demo/Makefile` builds all three workloads in sequence and reports a combined pass/fail verdict. This is the single command used in `foundry doctor`'s compile test (Phase 2, check category "QNX SDP 8.0 — compile test"): `make -C demo/ all` succeeds if and only if the QNX SDP is correctly installed and configured.

### Architecture Selection

Each Makefile accepts an `ARCH` variable: `make ARCH=x86_64` or `make ARCH=aarch64`. When `ARCH` is omitted, it defaults to `x86_64`. The architecture variable controls:

- The `-V` compiler flag value: `gcc_ntox86_64` for x86_64, `gcc_ntoaarch64le` for aarch64
- The output binary directory: `bin/x86_64/` or `bin/aarch64/`
- Any architecture-specific compiler flags (AArch64 may need `-mfpu=neon` or similar depending on the BSP)

The binary output paths are designed so that both architecture builds can coexist simultaneously without overwriting each other.

### Common Compiler Flags

All three workloads are compiled with this common set of `qcc` flags, applied consistently:

**`-Wall -Wextra`**: Enable all standard warnings. The demo workloads produce zero warnings — warning-free compilation is both a correctness signal and a demonstration that the generated scaffold code is clean.

**`-g`**: Include debug symbols. Even demo workloads include debug symbols because `foundry trace` and GDB debugging scenarios benefit from symbol information. The binary size increase is not a concern for a development demo context.

**`-O0`**: No optimization. Demo workloads are compiled without optimization so that the execution flow visible in `foundry trace` output corresponds directly to the source code structure. With optimization, inlined functions and reordered instructions would make trace analysis harder to explain.

**`-D_QNX_SOURCE`**: Define the QNX source control macro, enabling QNX-specific extensions in system headers. This is required for any program using QNX-native APIs (`dispatch_create`, `resmgr_attach`, `MsgSend`, etc.) and is a common source of QNX porting errors when it is missing.

**`-I$QNX_TARGET/usr/include`**: Explicit include path for QNX target headers. Required when the host system also has Linux headers that could shadow QNX headers.

**`-L$QNX_TARGET/<arch>/lib -L$QNX_TARGET/<arch>/usr/lib`**: Explicit library search paths for QNX target libraries. The specific architecture subdirectory is selected based on the `ARCH` variable.

### Link Flags Per Workload

Each workload links against a specific set of libraries appropriate to its API usage. The correct set of link flags for QNX 8.0 is itself a demonstration of QNX knowledge — it differs meaningfully from Linux (no `-lpthread`, no `-lrt`, `-lsocket` instead of bare socket calls):

- Workload 1 uses: `-lslog2` for the slogger2 API
- Workload 2 uses: `-lresmgr -ldispatch -lio` for the resource manager framework
- Workload 3 uses: no special libraries beyond the QNX libc (tracelogger is controlled via `TraceEvent()` which is part of libc on QNX)

### Clean Targets and Installation

`make clean` for each workload removes the compiled binary and any intermediate object files. `make install DESTDIR=<path>` copies the compiled binary into a specified directory, used by `foundry qemu deploy` integration tests to install the demo binary to a known path for automated testing.

---

## Sub-Phase 11.1 — Workload 1: Hello QNX 8.0 (slogger2 Demo)

### Purpose and Scope

Workload 1 is the simplest possible program that correctly uses the QNX SDP 8.0 slogger2 API. It is not a "hello world" that just prints to stdout — it logs to the QNX system logger using the full slogger2 registration and buffer handle API, which requires several QNX-specific steps that have no direct Linux equivalent. Getting slogger2 working correctly is one of the first things any QNX 8.0 developer must do, and it is a common stumbling block because the API is significantly different from POSIX syslog and from the slogger1 API that QNX 7.x developers are familiar with.

This workload is the target of `foundry qemu test` in its simplest form: deploy it, run it, verify exit code 0. It is also the program that `foundry analyze logs` demonstrates with — when it runs on the QEMU instance with slogger2 started, its log output is captured and analyzed by the log analyzer.

### What the Program Does

The program performs the following sequence of operations, in order, using real QNX SDP 8.0 APIs:

**slogger2 Registration:**
Calls `slog2_register()` to register a named buffer set with the slogger2 daemon. This is the first mandatory step for any program that uses slogger2 — unlike slogger1's global `slogf()`, slogger2 requires the program to allocate a named buffer set before logging. The registration call takes a `slog2_buffer_set_config_t` structure specifying the buffer set name ("hello-qnx"), the number of buffers (2 — one for normal messages, one for verbose debug messages), and the size of each buffer in pages (1 page = 4096 bytes). On success, `slog2_register()` fills a `slog2_buffer_set_t` with handles for each buffer.

The choice of 2 buffers is deliberate and demonstrates the slogger2 multi-buffer design: operational messages go to buffer index 0 with verbosity level NOTICE, debug messages go to buffer index 1 with verbosity level DEBUG1. This is the QNX-recommended pattern for production software.

**slog2 Buffer Handle Extraction:**
After `slog2_register()` succeeds, the program extracts the individual buffer handles via array indexing into the `slog2_buffer_set_t`. These handles are what every subsequent logging call uses. The program stores them in named variables (`log_buf` and `debug_buf`) with names that make the code self-explanatory.

**Logging at Multiple Severity Levels:**
The program logs several messages demonstrating all commonly-used slogger2 severity levels:

- One SLOG2_NOTICE message: "Hello from QNX 8.0 — slogger2 registration successful"
- One SLOG2_INFO message: reporting the program's PID (via `getpid()`) to show that runtime values are logged correctly
- One SLOG2_WARNING message: a synthetic "example warning message" to populate the WARNING severity bucket in `foundry analyze logs`'s histogram
- One SLOG2_DEBUG1 message (to the debug buffer): "Debug message — only visible when slog2info verbosity is set to DEBUG"
- One SLOG2_ERROR message: a synthetic "example error message" that deliberately populates the error count in `foundry analyze logs`

The mix of severity levels is intentional: when `foundry analyze logs` processes the slog2 output from this program, it produces a histogram that shows all major severity buckets populated, making the histogram visualization interesting and informative. A program that only logs at INFO would produce a boring histogram.

**QNX-Specific System Information Logging:**
After the initial messages, the program queries and logs several pieces of QNX-specific system information using QNX native APIs:

- The number of CPUs via `sysconf(_SC_NPROCESSORS_ONLN)` — demonstrates a standard API
- The system uptime via `ClockCycles()` / `SYSPAGE_ENTRY(qtime)->cycles_per_sec` — demonstrates the correct QNX way to measure elapsed time (explicitly using the syspage entry for scaling, as flagged by `foundry migrate`'s MISC-002 check)
- Whether the kernel is an instrumented build by checking for `procnto-smp-instr` (via `pidin info` or equivalent) — demonstrates QNX self-inspection

These queries produce additional log messages that make the `foundry analyze logs` output richer and more representative of a real application.

**slogger2 Resource Cleanup:**
Calls `slog2_reset()` to deregister the buffer set before exit. This is the correct cleanup procedure, mirroring the registration step.

**Exit Code Contract:**
The program exits with code 0 on success. Any failure — `slog2_register()` returning non-zero, any system call returning an unexpected error — causes the program to log the failure (using `perror()` to stderr as a fallback, since the slog2 buffers may not be available), and exit with code 1. This exit code contract is what `foundry qemu test` relies on: exit code 0 means PASS, any other code means FAIL.

### Error Handling Design

Each QNX API call that can fail has its return value checked. Failures produce a diagnostic message on stderr (not slog2, since slog2 may be the thing that failed) and terminate with exit code 1. This design makes the failure mode completely transparent when `foundry qemu test` captures stderr and reports it in its test result.

The specific errors the program handles:

- `slog2_register()` returns -1: slogger2 daemon is not running (not in the buildfile). Error message: "slog2_register failed — is slogger2 running? Check your buildfile."
- `slog2_register()` returns -1 with `errno == ENOMEM`: the system does not have enough memory for the buffer allocation. Error message includes the buffer size that was requested.

These specific error messages are designed to be immediately actionable — a developer seeing them knows exactly what to fix.

### Demonstration Value

When `foundry qemu test` runs this workload, the test output shows:

```
✅ PASS  exit code 0  (0.34s)
   [stdout] (empty — all output goes to slog2)
   [stderr] (empty — no errors)
```

Then when the developer runs `foundry analyze logs` on the slog2 output collected from the QEMU instance:

```
Severity Histogram:
  NOTICE:  1 message
  INFO:    4 messages
  WARNING: 1 message
  ERROR:   1 message
  DEBUG1:  1 message
  
Verdict:  🟡 DEGRADED
Trigger:  Total ERROR message count ≥ 1
```

The DEGRADED verdict is intentional — the deliberately-logged synthetic ERROR message triggers it, demonstrating that the log analyzer correctly detects and reports errors. This is more instructive than a HEALTHY verdict on a program with no error messages.

---

## Sub-Phase 11.2 — Workload 2: Resource Manager Demo

### Purpose and Scope

Workload 2 is a complete, working QNX resource manager (resmgr) that exposes a custom character device in the QNX filesystem namespace at `/dev/foundry-demo`. It demonstrates the most QNX-specific programming concept in the entire platform: the QNX resource manager framework, which is how all device drivers, filesystems, and I/O services are implemented on QNX Neutrino.

A QNX resource manager is a process that registers a pathname (like `/dev/foundry-demo`) with the QNX process manager, then services POSIX I/O calls (open, read, write, close, stat, lseek, devctl) from other processes by receiving QNX messages in an event loop and replying with appropriate data or error codes. From the perspective of a client process, `/dev/foundry-demo` looks and behaves exactly like a real device — it can be opened with `open()`, read with `read()`, written with `write()`, and closed with `close()`. The resource manager process provides the implementations of all these operations via QNX's IPC message-passing mechanism.

This workload is the primary target of `foundry scaffold resmgr`'s end-to-end validation (Phase 3, Sub-Phase 3.6's post-generation build test). It is also the most compelling demo of QNX-specific technology in the entire platform — no Linux equivalent exists, and no hackathon submission from the crowded tooling lane includes a working resmgr.

### Architecture of the Resource Manager

The resource manager has two logical components: the server (the resource manager process itself) and a client program that connects to `/dev/foundry-demo` and exercises its operations. Both are built from the same Makefile, producing two binaries.

#### Server Component Architecture

The server implements the following architectural layers, which correspond directly to the layers in the `foundry scaffold resmgr` template:

**Layer 1 — slogger2 Initialization:**
Before any resource manager initialization, the server registers its slog2 buffer set with the name "foundry-resmgr". All subsequent logging uses this buffer. This is intentional: logging must be initialized before anything that might need to report an error.

**Layer 2 — Dispatch Object Creation:**
Creates a dispatch object via `dispatch_create()`. The dispatch object is the central coordinator of the resource manager framework — it manages the message-passing channel, routes incoming messages to the correct handler functions, and provides the event loop. Without a dispatch object, nothing else in the framework can be initialized.

**Layer 3 — IOFUNC Attribute Initialization:**
Initializes a `iofunc_attr_t` structure via `iofunc_attr_init()`. This structure describes the device's attributes: its mode (permissions: `S_IFCHR | 0666` — a character device readable and writable by all users), its owner (UID 0, GID 0), its size (reported as 0 to `stat()` callers — a character device has no size in the traditional sense), and its timestamps (initialized to the current time). The `iofunc_attr_t` is what `stat()` calls on the device path will return.

**Layer 4 — RESMGR Connect and I/O Function Tables:**
Declares two function tables:
- A `resmgr_connect_funcs_t` for connection-time operations (open, unlink, rename, mknod) — most of these use the iofunc default implementations via `iofunc_func_init()`
- A `resmgr_io_funcs_t` for I/O operations on open file descriptors (read, write, close, stat, lseek, devctl) — most use defaults, but read and write are overridden with custom implementations

The function table design is the core of QNX's resmgr flexibility: handlers that the resource manager does not need to customize are inherited from the POSIX-compatible default implementations, while the ones that implement device-specific behavior are overridden.

**Layer 5 — Custom Handler Registration:**
Two custom handler functions are registered:

- **Custom read handler:** When a client calls `read()` on the device, the handler returns a device status string in the format: "foundry-demo: status=OK, reads=N, writes=M, uptime=Xs\n". The N and M values are counters maintained by the resource manager process, incremented on every read and write operation respectively. The uptime is computed from the resource manager's start time. This design makes every `read()` call produce unique, meaningful, real-time output — demonstrating that the resource manager is a live process, not a static file.

- **Custom write handler:** When a client calls `write()` on the device, the handler accepts the written data, parses it for a specific command string "RESET\n", and if matched, resets the read and write counters to zero. Any other written data increments the write counter and is acknowledged. The write handler responds with the byte count written (standard POSIX write semantics). This command protocol demonstrates bidirectional communication over the device.

**Layer 6 — resmgr_attach:**
Calls `resmgr_attach()` to register the pathname `/dev/foundry-demo` with the QNX process manager. This is the step that makes the device visible in the filesystem. After this call, any process that opens `/dev/foundry-demo` will have its messages routed to this resource manager. The attach uses `RESMGR_FLAG_SELF` to allow the resource manager process itself to open its own device — needed for self-test purposes.

**Layer 7 — dispatch_context_alloc:**
Allocates a dispatch context via `dispatch_context_alloc()`. The dispatch context is the per-thread workspace for the message-receiving loop — it holds the receive buffer, the message header, and the routing information for the current message.

**Layer 8 — Event Loop:**
Enters the dispatch event loop using `dispatch_block()` and `dispatch_handler()`. `dispatch_block()` blocks the calling thread until a message arrives on the dispatch channel. `dispatch_handler()` routes the received message to the appropriate handler function in the I/O or connect function table, calls the handler, and sends the reply. This two-function sequence repeats indefinitely in a `while(1)` loop.

The event loop runs single-threaded for simplicity. The resmgr framework supports multi-threaded dispatch (via `thread_pool_create()` and `thread_pool_start()`), but single-threaded dispatch is simpler, correct, and sufficient for a demo workload. The `foundry scaffold resmgr` template's upgrade path from single-threaded to multi-threaded dispatch is noted in the generated project's comments.

**Layer 9 — Signal Handling for Clean Shutdown:**
A `sigaction()` handler for `SIGINT` and `SIGTERM` sets a global `should_exit` flag. The event loop checks this flag after each `dispatch_handler()` call and breaks out of the loop when it is set. Before exiting, the server calls `resmgr_detach()` to unregister `/dev/foundry-demo`, calls `dispatch_destroy()` to release the dispatch object, and calls `slog2_reset()` to deregister its slog2 buffers. This clean shutdown sequence is the correct way to terminate a resource manager — leaving the pathname registered but the process dead would cause clients to receive `ENOENT` or hang, depending on QNX's handling of dead resmgr processes.

#### Client Component Architecture

The client program is a separate binary that connects to the running resource manager server and exercises all its operations. Its design is test-driven: it performs a specific sequence of operations and verifies the results, reporting PASS or FAIL to stdout and exiting with the appropriate exit code.

**Client Test Sequence:**

**Test 1 — Device exists in filesystem:**
Calls `stat("/dev/foundry-demo", &sb)`. Verifies that `errno` is not `ENOENT` (the device must exist). Verifies that `S_ISCHR(sb.st_mode)` is true (the device must be a character device, not a regular file). Verifies that the mode matches the expected `0666` permissions. If any check fails: FAIL.

**Test 2 — Open succeeds:**
Calls `open("/dev/foundry-demo", O_RDWR)` and verifies the returned file descriptor is ≥ 0. If open fails: FAIL with the errno value and a note about whether slogger2 is running and the resource manager server is started.

**Test 3 — Initial read returns expected format:**
Calls `read(fd, buf, sizeof(buf))`. Verifies that bytes were read (return value > 0). Verifies that the returned string matches the expected format "foundry-demo: status=OK, reads=1, writes=0, uptime=Xs\n" (using a prefix match for the uptime value which varies). If the format does not match: FAIL with the actual vs. expected strings.

**Test 4 — Write and counter increment:**
Writes the string "hello from client\n" to the device. Verifies the return value equals the write length (all bytes accepted). Reads from the device again and verifies the reads counter is now 2 and the writes counter is now 1. If counters do not match expected values: FAIL.

**Test 5 — RESET command:**
Writes the string "RESET\n" to the device. Reads again and verifies both counters are back to 0 (after the read, reads=1 and writes=0 since the RESET write reset them and then the read incremented reads). The exact expected state after RESET-then-read is `reads=1, writes=0`. If this does not match: FAIL.

**Test 6 — Close succeeds:**
Calls `close(fd)` and verifies the return value is 0. Opens a second file descriptor to the same device (verifying that the resource manager accepts multiple sequential opens), reads from it, and closes it. If either call fails: FAIL.

**Test 7 — devctl query (optional, best-effort):**
Calls `devctl(fd2, DCMD_CHR_GETOFLAGS, &flags, sizeof(flags), NULL)` on the second file descriptor before closing it. This exercises the `devctl` handler (which uses the iofunc default implementation, returning the standard flags). If `devctl` fails with ENOTTY (the device does not support this devctl), the test passes with a note rather than failing — not all character devices are required to implement all devctl commands.

After all tests complete, the client prints:

```
foundry-demo client: 7/7 tests passed
EXIT:0
```

or:

```
foundry-demo client: 4/7 tests passed
FAIL: Test 5 — RESET command: expected reads=1,writes=0 got reads=3,writes=1
EXIT:1
```

The exit code is 0 if all tests passed, 1 if any test failed. This makes the client the natural target for `foundry qemu test`: `foundry qemu test <instance> <client-binary>` with a PASS verdict means the entire resource manager stack — build, deploy, start, IPC, clean shutdown — is working end-to-end.

### Demo Script Integration

The resource manager demo requires two steps in sequence: start the server, then run the client. `foundry qemu` handles both:

```
foundry qemu deploy default ./bin/x86_64/foundry-resmgr-server
foundry qemu test   default ./bin/x86_64/foundry-resmgr-server \
                             --no-deploy --args --daemonize
foundry qemu test   default ./bin/x86_64/foundry-resmgr-client
```

The `--daemonize` argument to the server causes it to fork into the background (via a double-fork with `setsid()`) after registering `/dev/foundry-demo`, allowing `foundry qemu test` to return immediately after the server is running. The `waitfor` command on QNX (`waitfor /dev/foundry-demo 5`) is used inside the server to signal readiness before daemonizing.

---

## Sub-Phase 11.3 — Workload 3: Tracelogger Workload

### Purpose and Scope

Workload 3 is a program designed to generate a specific, recognizable, and interesting pattern of QNX kernel events when it runs. Its purpose is to make `foundry trace capture` produce a `.kev` file with meaningful content that makes `foundry trace summary` and `foundry trace check` output informative and demonstrative during a demo.

The challenge with demonstrating `foundry trace` on a minimal workload is that a trivial program (like Workload 1) produces very few kernel events — a handful of SCHEDULER events when the process starts and exits, and not much else. The trace summary would be nearly empty and the anomaly check would produce a NORMAL verdict with nothing interesting to show. Workload 3 is specifically engineered to produce:

- A high, steady volume of SCHEDULER events (context switches) demonstrating that the trace capture and histogram are working
- Several distinct INTERRUPT events if running on hardware with interrupts, or at minimum timer events
- A high-enough context switch rate to trigger the TC-004 WARNING check (> 50,000 switches/second) for demonstration purposes — specifically the high-rate threshold is crossed intentionally
- A clean bill of health on all other checks (no kernel errors, no unmatched interrupt handlers, no CPU imbalance) so the demo verdict is WARNING rather than ANOMALY

Generating a TC-004 WARNING is the right demo outcome: it shows that the anomaly check detects real patterns, it shows the difference between NORMAL and WARNING verdicts, and it explains to the judge why that threshold exists and what it means — without being alarming (ANOMALY would suggest the demo system is broken).

### Architecture: Multi-Threaded Load Generator

Workload 3 is a multi-threaded C program that creates four worker threads, each performing a different kind of work, plus a controller thread that coordinates them and manages the program's lifetime.

**Program Lifetime:**
The program runs for a configurable duration (default 15 seconds, overridable via a command-line argument). After the duration elapses, the controller thread signals all worker threads to stop, joins them, logs a summary to slog2, and exits with code 0. The 15-second default is chosen to be longer than the default `foundry trace capture --duration 10` capture window, ensuring the program is running throughout the entire capture.

**slogger2 Integration:**
The program registers a slog2 buffer set named "foundry-trace-wl" at startup. It logs the start time, the number of worker threads, and the configured run duration. Each worker thread logs a brief message when it starts. The controller logs a final summary at exit. This slog2 output is what `foundry analyze logs` sees when analyzing a combined log session that includes Workload 3.

#### Worker Thread 1: Yielding Spinner

Thread 1 runs in a tight loop that repeatedly yields its CPU time slice using `sched_yield()`. `sched_yield()` causes the QNX scheduler to run the next thread at the same or higher priority, triggering a context switch. The yielding spinner is the primary generator of SCHEDULER events — each `sched_yield()` call generates a SCHEDULER WAIT event (the thread gives up the CPU) and a SCHEDULER RUNNING event (the thread is scheduled back in). With 4 such threads all calling `sched_yield()` in tight loops, the aggregate context switch rate easily exceeds 50,000 per second on any QNX 8.0 system.

The number of `sched_yield()` calls per second from Thread 1 alone is bounded by the QNX scheduler's switching overhead, which on `procnto-smp-instr` running in QEMU is typically in the range of 10,000–100,000 switches/second. Combined with the other three threads, the total SCHEDULER event rate reliably exceeds the TC-004 WARNING threshold without requiring any real-time scheduling priority manipulation.

Thread 1 also counts its yield iterations and logs the count every 2 seconds to slog2 at DEBUG1 level, producing a periodic log entry that shows the program is active.

#### Worker Thread 2: Memory Allocator

Thread 2 repeatedly allocates and frees small blocks of memory in a tight loop. The allocation pattern is: allocate 128 blocks of 1024 bytes each, verify each block by writing a known pattern, then free all blocks. This loop repeats for the program's lifetime.

This thread's purpose is to generate system call activity (SYSTEM events in the trace, specifically `mmap` and `munmap` calls for large allocations that go through the kernel, and heap management calls for small ones) and to demonstrate that the trace captures activity from multiple distinct threads. The memory pattern also generates L1 cache pressure that makes the CPU utilization pattern more realistic and representative of an embedded application under load.

Thread 2 uses `slog2f()` to log the number of allocation cycles completed every 5 seconds, producing additional log entries at INFO level.

#### Worker Thread 3: Pulse Sender

Thread 3 uses QNX's native message-passing IPC to send pulses between threads. It creates a QNX channel via `ChannelCreate()`, then spawns a sub-thread (Thread 3b — a child of Thread 3) that calls `MsgReceivePulse()` on that channel in a loop, waiting for pulses. Thread 3 itself calls `MsgSendPulse()` in a tight loop, sending pulses to the channel. Thread 3b receives each pulse and immediately loops back to wait for the next one.

This architecture generates SYSTEM events for the kernel calls (`MsgSendPulse` and `MsgReceivePulse` are kernel calls that appear in the trace when SYSTEM class is captured), and also SCHEDULER events as the two threads (Thread 3 and Thread 3b) alternately block and unblock based on pulse availability. The pulse IPC pattern is a core QNX primitive — using it in the workload demonstrates that the trace capture correctly records QNX-native IPC operations.

After 5 seconds of pulse-sending, Thread 3 intentionally pauses for 2 seconds (using `nanosleep()`) before resuming pulse-sending. This deliberate pause creates a visible gap in the SYSTEM event rate timeline, making the timeline buckets in `foundry trace summary`'s output non-uniform and interesting — there is a visible dip in the timeline chart during the pause window.

Thread 3 uses `slog2f()` to log the pulse count every 5 seconds at NOTICE level, and logs the pause start and end at INFO level.

#### Worker Thread 4: Timer Callback

Thread 4 creates a QNX timer using `timer_create()` configured for pulse delivery (a `SIGEV_PULSE` sigevent delivering pulses to a channel). The timer is set to fire at 1000Hz (every 1 millisecond), generating a pulse every millisecond. Thread 4 blocks on `MsgReceivePulse()` waiting for timer pulses and processes each one by incrementing a counter and performing a small amount of arithmetic (computing the sum of squares from 1 to 100).

The 1000Hz timer generates INTERRUPT events in the trace (timer interrupts are captured as interrupt events by tracelogger) and also generates a steady stream of SCHEDULER events as Thread 4 alternates between BLOCKED (waiting for the next timer pulse) and RUNNING (processing the pulse). The regularity of these events at exactly 1ms intervals creates a visually recognizable pattern in the trace timeline.

Thread 4's 1000Hz timer is also the source that pushes the total SCHEDULER event rate past the TC-004 WARNING threshold when combined with Thread 1's yielding. The aggregate rate from all four threads reliably exceeds 50,000 SCHEDULER events per second.

After 10 seconds of 1000Hz operation, Thread 4 changes its timer interval to 100Hz (every 10 milliseconds) and logs the change at NOTICE level. This creates a second visible inflection point in the trace timeline — the SCHEDULER and INTERRUPT event rates drop measurably when the timer frequency decreases — demonstrating that the timeline visualization is capturing real workload dynamics.

Thread 4 also uses `timer_delete()` during cleanup (when the controller signals shutdown) to properly cancel the timer before the channel is destroyed. Canceling timers in the correct order (timer before channel) is a correctness requirement for QNX programs and is demonstrated explicitly.

#### Controller Thread

The main thread (which becomes the controller after creating the four worker threads) performs the following:

**Startup sequence:**
Creates all four worker threads using `pthread_create()`, then calls `waitfor /dev/foundry-resmgr` for 2 seconds (if the resource manager from Workload 2 is running in the same session) to demonstrate inter-workload awareness. If the resource manager is not found, the controller logs a NOTICE message noting its absence but continues normally.

**Duration timing:**
Uses `clock_gettime(CLOCK_MONOTONIC, ...)` to measure the elapsed time since startup. Every second, it logs a brief NOTICE message showing elapsed time and a summary of activity from each worker thread's counter values.

**Shutdown coordination:**
When the duration elapses, sets a `volatile sig_atomic_t should_stop` flag that all four worker thread loops check on each iteration. Waits for all four threads to exit via `pthread_join()`. Logs a final summary to slog2 at NOTICE level showing total events generated by each thread type.

**Exit:**
Calls `slog2_reset()` and exits with code 0.

### Trace Output Characteristics

A 10-second `foundry trace capture` against a QNX system running Workload 3 (with SCHEDULER + INTERRUPT + KER event classes enabled) produces:

**Event volume:** 150,000–300,000 total events, depending on the QEMU host machine's speed. This is enough to make the histogram visual and the timeline chart non-trivial.

**Event type distribution:** Dominated by SCHEDULER RUNNING and SCHEDULER WAIT events (from the yielding spinner and timer thread), with a secondary contribution from INTERRUPT HANDLER_ENTER and HANDLER_EXIT events (from the timer interrupt). The pulse IPC generates a minor but visible contribution to the SYSTEM event count if SYSTEM class is added.

**TC-004 trigger:** The aggregate SCHEDULER event rate reliably exceeds 50,000 events/second when all four threads are running at full rate, triggering the TC-004 WARNING finding in `foundry trace check`.

**Timeline non-uniformity:** The 2-second pause in Thread 3 and the timer frequency change in Thread 4 create visible inflection points in the timeline chart, demonstrating that the chart represents real dynamics and not noise.

**Clean anomaly check on other dimensions:** No KER ERROR events (all operations are correct). All INTERRUPT HANDLER_ENTER events are matched by HANDLER_EXIT events. Handler durations are well under 1ms (QEMU timer handlers complete in microseconds). CPU utilization is roughly balanced across the 4 worker threads if QEMU is configured with 4 vCPUs (which the demo QEMU boot uses by default).

### Expected `foundry trace check` Output

```
Verdict:  🟡 WARNING

🟡 WARNING  [TC-004]  High context switch rate
   Rate:    67,441 context switches/second
   Threshold: > 50,000/second
   
   Impact:  Generated by foundry-trace-wl workload's yielding spinner
            and 1000Hz timer thread. Expected behavior for this demo
            workload.

Passed Checks:
✅ [TC-001]  Kernel error events      — None detected
✅ [TC-002]  Interrupt handler match  — All 10,003 entries matched
✅ [TC-003]  CPU utilization balance  — Max 27.1%, min 22.8% (ratio 1.2×)
✅ [TC-005]  Interrupt rate           — 1,002/second (within normal range)
✅ [TC-006]  Handler duration         — Max 51µs, P99 22µs (normal)
```

The specific "Expected behavior for this demo workload" note in the TC-004 finding is not generated by the check algorithm — the check algorithm does not know about the workload's design. This note appears in the demo script narration, not in the actual `foundry trace check` output.

---

## Sub-Phase 11.4 — QNX Image Buildfile for Demo Workloads

### Purpose

The three workloads require a correctly configured QNX boot image to run. The demo buildfile assembles a minimal but functional QNX 8.0 image containing exactly the services needed to run all three workloads plus the foundry tooling (SSH daemon, slogger2, io-sock for networking). It is both a functional artifact (the actual file used to boot the demo QEMU instance) and a demonstration artifact (a concrete example of a correctly-written QNX 8.0 buildfile that passes `foundry analyze buildfile` with zero errors).

### Image Contents

The buildfile assembles an image containing:

**Process manager:**
`procnto-smp-instr` — the instrumented SMP process manager required for `foundry trace` to capture kernel events. The use of the instrumented variant (not plain `procnto`) is explicit in the buildfile, satisfying BF-DEP-004 (the linter rule that flags non-instrumented process managers).

**Core services (in startup order):**
1. `slogger2` — started first, before anything that logs. Configured with explicit buffer size arguments to satisfy BF-BP-002 (the best practice check for explicit buffer sizing). The ability declaration `[+abilities=slog2_write]` is present, satisfying BF-SEC-001.
2. `random` — started second, before any service that uses random numbers. Required for io-sock's initialization.
3. `pipe` — started third. Required for shell pipelines and `popen()`.
4. `io-sock` with the appropriate virtual NIC driver for QEMU (`virtio-net` or equivalent). Started after `random` (satisfying BF-SVC-005). The `waitfor /dev/socket` command follows to synchronize subsequent services.
5. `sshd` configured to listen on port 22. The `devc-pty` pseudo-terminal device must be present for SSH sessions to work. All required ability declarations are present (`[+abilities=net_config,setuid,slog2_write]`).
6. `devc-pty` — started before `sshd` (satisfying BF-SVC-007).
7. `tracelogger` — included as a file entry (not started automatically). Started manually by `foundry trace capture` via SSH when a trace is needed.

**Binary entries:**
- The three demo workload binaries (hello-qnx, foundry-resmgr-server, foundry-resmgr-client, foundry-trace-wl) are included as file entries in the image. This means they are available in `/proc/boot/` on the booted system without requiring `foundry qemu deploy` for initial testing.
- Standard QNX utilities needed for the demo: `ksh`, `ls`, `cat`, `pidin`, `slog2info`, `ifconfig`, `waitfor`.

**Networking configuration:**
The image uses DHCP for network configuration (via an `if_up` script or equivalent in the `+script_postload` section) so that the io-sock NIC acquires an IP address automatically on the QEMU virtual network. The SSH daemon listens on the acquired address. `foundry qemu boot`'s SSH polling connects to `127.0.0.1:<forwarded-port>`, which NATs through QEMU's user networking to the guest's port 22.

### `foundry analyze buildfile` on the Demo Buildfile

Running `foundry analyze buildfile` on the demo buildfile produces:

```
Verdict: ✅ CLEAN

Summary:
  Parse errors: 0
  Findings:     0 (ERROR: 0, WARNING: 0, INFO: 0)

Capability Summary:
  slogger2       ✅  slog2_write declared
  io-sock        ✅  net_config, net_control, io_net declared
  sshd           ✅  net_config, setuid, slog2_write declared
  tracelogger    ✅  (no special abilities required)
  pipe           ✅  (no special abilities required)
  random         ✅  (no special abilities required)
  devc-pty       ✅  (no special abilities required)

Service Startup Order:
  1. procnto-smp-instr
  2. slogger2 -b 2048
  3. random
  4. pipe
  5. io-sock -d virtio-net
  6. waitfor /dev/socket
  7. devc-pty
  8. sshd
```

The CLEAN verdict is intentional and important. The demo buildfile is the reference example of a correctly-written QNX 8.0 buildfile. Its CLEAN verdict in `foundry analyze buildfile` demonstrates that the linter correctly identifies good buildfiles as clean — it is not an over-sensitive linter that flags everything. This creates a compelling before/after story when combined with the Phase 7 demo: the demo shows the linter running on a broken buildfile (with errors), then on the demo buildfile (with CLEAN verdict), demonstrating both detection and correct validation.

---

## Sub-Phase 11.5 — Integration Testing Role of Demo Workloads

The three demo workloads serve as the concrete targets for the Phase 12 integration test suite. Every integration test that requires a live QNX environment uses these workloads. Their specific roles:

**Workload 1 (Hello QNX 8.0):**
- `foundry qemu test` integration test: deploy and test, verify PASS verdict and exit code 0
- `foundry analyze logs` integration test: collect slog2 output after running Workload 1, verify that the DEGRADED verdict is produced and that the error message count matches the known planted error count (1)
- `foundry doctor` compile test: compile Workload 1 with qcc, verify zero errors and zero warnings

**Workload 2 (Resource Manager):**
- `foundry scaffold resmgr` integration test: scaffold a resmgr project, compare the generated structure to Workload 2's reference structure, verify that the generated project compiles with qcc
- `foundry qemu test` end-to-end test: start the resmgr server, run the client, verify all 7 client tests pass
- `foundry analyze buildfile` integration test: run the linter on the demo buildfile, verify CLEAN verdict

**Workload 3 (Tracelogger Workload):**
- `foundry trace capture` integration test: start the workload, capture a 10-second trace, verify the retrieved `.kev` file is non-empty and passes magic byte validation
- `foundry trace summary` integration test: run summary on the captured file, verify that SCHEDULER and INTERRUPT events appear in the top event types
- `foundry trace check` integration test: run check on the captured file, verify that TC-004 WARNING is triggered (context switch rate > 50,000/second) and that all other checks pass

---

## Sub-Phase 11.6 — Codelab Role of Demo Workloads

The codelab ("Port spdlog to QNX 8.0 in 5 minutes") uses the demo workloads as checkpoint targets at two points:

**Checkpoint 1 (after `foundry qemu boot`):**
The codelab instructs the developer to run `foundry qemu test default <hello-qnx-binary>` after booting the QEMU instance. A PASS verdict on Workload 1 confirms that the QNX environment is working end-to-end: compiled, deployed, executed, and returned exit code 0. This checkpoint eliminates a common confusion point where developers boot a QEMU instance but are not sure if it is actually running QNX correctly.

**Checkpoint 2 (after `foundry port` completes):**
The codelab instructs the developer to run `foundry analyze logs` on the slog2 output from their QNX session. The output from Workload 1 (which was run as part of Checkpoint 1) is still in the slogger2 ring buffer when the codelab reaches Checkpoint 2, so the developer sees a populated log analysis result rather than an empty one. The DEGRADED verdict (from the planted error message) is noted in the codelab as "expected — this is the demo workload's intentional ERROR message."

---

## Definition of Done — Phase 11

Phase 11 is complete when every condition below is verified:

**Build system correctness:**
`make all ARCH=x86_64` in the demo directory compiles all three workloads successfully with zero errors and zero warnings. `make all ARCH=aarch64` does the same for the AArch64 target. Both architecture builds produce binaries in separate output directories. `make clean` removes all binaries and object files. All verified on a machine with QNX SDP 8.0 installed.

**Workload 1 — slogger2 registration:**
When `slogger2` is running on the QEMU instance and Workload 1 is deployed and executed, `slog2info` on the QNX instance shows messages from the "hello-qnx" buffer set at the following severity levels: NOTICE (1 message), INFO (4+ messages), WARNING (1 message), ERROR (1 message), DEBUG1 (1 message). All messages are present. Verified by SSH into the QEMU instance and running `slog2info`.

**Workload 1 — exit code contract:**
On a correctly configured QNX instance with slogger2 running, Workload 1 exits with code 0. When slogger2 is not running (stopped manually), Workload 1 exits with code 1 and prints a diagnostic message to stderr. Both verified via `foundry qemu test`.

**Workload 1 — `foundry qemu test` PASS:**
`foundry qemu test default <hello-qnx>` produces a PASS verdict and a JSON result with `exit_code: 0`. Verified on the demo QEMU instance.

**Workload 1 — `foundry analyze logs` integration:**
`foundry analyze logs` on the slog2 output from a session that ran Workload 1 produces a DEGRADED verdict triggered by "Total ERROR message count ≥ 1" and a severity histogram showing all 5 populated severity buckets (NOTICE, INFO, WARNING, ERROR, DEBUG1). Verified.

**Workload 2 — resource manager compilation:**
The server and client binaries compile with zero errors and zero warnings for both architectures. Verified.

**Workload 2 — resource manager functional on QNX:**
When the server is started on the QEMU instance, `stat /dev/foundry-demo` returns a character device with mode 0666 within 2 seconds of server start. Verified via SSH.

**Workload 2 — client all 7 tests pass:**
Running the client binary after the server is started produces "7/7 tests passed" and exit code 0. Each test is individually identified in the output. Verified via `foundry qemu test`.

**Workload 2 — read returns correct format:**
The first `read()` from `/dev/foundry-demo` returns a string matching "foundry-demo: status=OK, reads=1, writes=0, uptime=<N>s\n". Verified by running the client and checking its output.

**Workload 2 — counter increment verified:**
After writing "hello from client\n" and reading again, the response shows reads=2, writes=1. Verified.

**Workload 2 — RESET command verified:**
After writing "RESET\n" and reading, the response shows reads=1, writes=0. Verified.

**Workload 2 — clean shutdown:**
After sending SIGTERM to the server, `/dev/foundry-demo` is removed from the filesystem namespace within 2 seconds (stat returns ENOENT). Verified via SSH.

**Workload 2 — `foundry scaffold resmgr` alignment:**
The structure of Workload 2's server source matches the structure generated by `foundry scaffold resmgr` — same layer ordering (dispatch_create → iofunc_attr_init → function tables → resmgr_attach → dispatch_context_alloc → event loop), same cleanup sequence, same signal handling pattern. Differences are limited to the custom read/write handler implementations and the specific pathname. Verified by manual comparison.

**Workload 3 — compilation:**
The tracelogger workload compiles with zero errors and zero warnings for both architectures. Verified.

**Workload 3 — runtime correctness:**
The workload starts all four worker threads and runs for the configured duration (default 15 seconds) without crashing, hanging, or producing any SIGABRT or SIGSEGV signals. Exit code is 0. Verified via `foundry qemu test`.

**Workload 3 — slog2 output:**
When run on the QEMU instance with slogger2 active, `slog2info` shows messages from the "foundry-trace-wl" buffer set including start message, per-thread startup messages, periodic activity messages (at least 2 per thread for a 15-second run), and final summary. Verified.

**Workload 3 — trace capture produces TC-004 WARNING:**
`foundry trace capture --duration 10` while Workload 3 is running, followed by `foundry trace check` on the resulting `.kev` file, produces a WARNING verdict with TC-004 (high context switch rate) as the triggered check and all other checks passing. Verified on the demo QEMU instance.

**Workload 3 — timeline non-uniformity:**
`foundry trace summary` on the captured `.kev` file shows a non-uniform timeline sparkline (not all bars equal height). The timeline shows a visible dip in one or more buckets corresponding to Thread 3's deliberate 2-second pause. Verified visually on the demo machine.

**Workload 3 — timer frequency change visible:**
In a 15-second capture that spans Thread 4's timer frequency change from 1000Hz to 100Hz (at the 10-second mark), the timeline buckets for the last 5 seconds show lower event counts than the first 10 seconds. Verified.

**Demo buildfile — `foundry analyze buildfile` CLEAN:**
Running `foundry analyze buildfile` on the demo buildfile produces a CLEAN verdict with zero errors, zero warnings, and zero INFO findings. The Capability Summary Table shows all required abilities declared for all services. Verified.

**Demo buildfile — image boots successfully:**
Building the demo image with `mkifs` using the demo buildfile produces a valid IFS image. Booting this image in `foundry qemu boot --image <demo.ifs> --detach` reaches READY status (SSH polling succeeds) within the 60-second timeout. Verified.

**All three workloads accessible from `/proc/boot/`:**
After booting the demo image, all three workload binaries are accessible via their `/proc/boot/` paths on the QNX instance. `pidin` shows them available. Verified via SSH.

**Demo-ready:**
The complete demo sequence executes in under 5 minutes total on the demo machine:
1. `foundry qemu boot --image demo.ifs --detach` → reaches READY in under 90 seconds
2. `foundry qemu test default hello-qnx` → PASS in under 10 seconds
3. Start resmgr server + run resmgr client → "7/7 tests passed" in under 15 seconds
4. Start Workload 3, `foundry trace capture --duration 10`, `foundry trace check` → WARNING verdict in under 20 seconds total
5. `foundry analyze logs` on slog2 output → DEGRADED verdict in under 5 seconds

All five steps produce clean, visually polished terminal output with no error messages, no hang-and-timeout behaviors, and no manual intervention required beyond running the foundry commands.